//! The provider registry's one non-negotiable invariant: a secret never lands in
//! the database, in a response, or in an audit row.
//!
//! These drive the real router in-process. An earlier version spawned the server
//! and spoke HTTP to it, which is closer to production but made the suite a
//! hostage to the machine: five children each opening SQLite ended up in
//! uninterruptible disk wait while another project's build saturated the volume,
//! and the tests timed out for reasons that had nothing to do with the code. The
//! router under `oneshot` exercises the same handlers, extractors and policies
//! without a socket.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::state;
use http_body_util::BodyExt;
use tower::ServiceExt;

const SECRET: &str = "sk-not-a-real-key-but-shaped-like-one";
const KEY_REF: &str = "RBC_TEST_PROVIDER_KEY";
const OTHER_KEY_REF: &str = "RBC_TEST_PROVIDER_KEY_FOR_DB";

async fn call(
    state: rusty_brick_chess::api::AppState,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> (StatusCode, String) {
    let mut request = Request::builder().method(method).uri(path);
    let request = match body {
        Some(json) => {
            request = request.header("content-type", "application/json");
            request.body(Body::from(json.to_string())).expect("request")
        }
        None => request.body(Body::empty()).expect("request"),
    };
    let response = rusty_brick_chess::router(state)
        .oneshot(request)
        .await
        .expect("response");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

async fn add(state: rusty_brick_chess::api::AppState, json: &str) -> (StatusCode, String) {
    call(state, "POST", "/api/providers", Some(json)).await
}

#[tokio::test]
async fn a_key_reference_is_stored_but_the_key_it_names_never_is() {
    // SAFETY: set and removed within one test, read only by the resolver.
    unsafe { std::env::set_var(KEY_REF, SECRET) };
    let state = state();
    let (status, _) = add(
        state.clone(),
        r#"{"label":"Local","base_url":"http://127.0.0.1:9/v1","key_ref":"RBC_TEST_PROVIDER_KEY"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = call(state, "GET", "/api/providers", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(KEY_REF), "the reference is returned: {body}");
    assert!(
        !body.contains(SECRET),
        "the response carries the secret: {body}"
    );
    assert!(
        body.contains("\"key_resolves\":true"),
        "and it reports that the reference resolves: {body}"
    );
    unsafe { std::env::remove_var(KEY_REF) };
}

#[tokio::test]
async fn an_unresolved_reference_is_reported_as_unresolved_not_as_an_error() {
    let state = state();
    let (status, _) = add(
        state.clone(),
        r#"{"label":"Cloud","base_url":"https://api.example.com/v1","key_ref":"RBC_NOT_SET_ANYWHERE"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(state, "GET", "/api/providers", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("\"key_resolves\":false"), "{body}");
    assert!(body.contains("unresolved"), "{body}");
}

#[tokio::test]
async fn the_secret_reaches_no_row_of_the_database() {
    unsafe { std::env::set_var(OTHER_KEY_REF, SECRET) };
    let state = state();
    add(
        state.clone(),
        r#"{"label":"Local","base_url":"http://127.0.0.1:9/v1","key_ref":"RBC_TEST_PROVIDER_KEY_FOR_DB"}"#,
    )
    .await;
    let rows = state.db.list_providers().expect("providers");
    let serialised = serde_json::to_string(&rows).expect("json");
    assert!(serialised.contains(OTHER_KEY_REF));
    assert!(
        !serialised.contains(SECRET),
        "a provider row holds the secret"
    );
    let audit = serde_json::to_string(&state.db.audit_log(100).expect("audit")).expect("json");
    assert!(!audit.contains(SECRET), "the audit log holds the secret");
    unsafe { std::env::remove_var(OTHER_KEY_REF) };
}

#[tokio::test]
async fn a_base_url_that_is_not_http_is_refused() {
    let (status, body) = add(
        state(),
        r#"{"label":"Bad","base_url":"file:///etc/passwd"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body.contains("http://"),
        "and it says what is allowed: {body}"
    );
}

#[tokio::test]
async fn a_label_is_required_and_a_duplicate_is_refused() {
    let state = state();
    let (status, _) = add(
        state.clone(),
        r#"{"label":"  ","base_url":"http://127.0.0.1:9/v1"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (first, _) = add(
        state.clone(),
        r#"{"label":"One","base_url":"http://127.0.0.1:9/v1"}"#,
    )
    .await;
    assert_eq!(first, StatusCode::OK);
    let (second, body) = add(
        state.clone(),
        r#"{"label":"One","base_url":"http://127.0.0.1:9/v2"}"#,
    )
    .await;
    assert_eq!(
        second,
        StatusCode::CONFLICT,
        "two providers cannot share a label"
    );
    assert!(!body.contains("UNIQUE"), "{body}");

    let (_, body) = add(
        state.clone(),
        r#"{"label":"Two","base_url":"http://127.0.0.1:9/v2"}"#,
    )
    .await;
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/api/providers/{id}");
    let (status, _) = call(state.clone(), "PUT", &path, Some(r#"{"label":"  "}"#)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a label cannot be blanked");
    let (status, _) = call(state.clone(), "PUT", &path, Some(r#"{"label":" One "}"#)).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a padded label is the same label"
    );
}

#[tokio::test]
async fn a_provider_that_is_not_there_is_a_404_not_a_panic() {
    let (status, _) = call(state(), "POST", "/api/providers/nope/test", Some("{}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_local_scan_answers_even_when_nothing_is_running() {
    let (status, body) = call(state(), "GET", "/api/providers/scan", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Every candidate is listed whether or not it answered, so a person sees what
    // was tried rather than an empty list when a server is merely asleep.
    assert!(body.contains("Ollama"), "{body}");
}

#[tokio::test]
async fn deleting_a_provider_removes_it_and_answers_once() {
    let state = state();
    let (status, body) = add(
        state.clone(),
        r#"{"label":"Gone","base_url":"http://127.0.0.1:9/v1"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = serde_json::from_str::<serde_json::Value>(&body)
        .expect("json")
        .get("id")
        .and_then(|id| id.as_str())
        .expect("id")
        .to_string();
    let (first, _) = call(
        state.clone(),
        "DELETE",
        &format!("/api/providers/{id}"),
        None,
    )
    .await;
    assert_eq!(first, StatusCode::OK);
    let (second, _) = call(state, "DELETE", &format!("/api/providers/{id}"), None).await;
    assert_eq!(
        second,
        StatusCode::NOT_FOUND,
        "the second delete has nothing to do"
    );
}

#[tokio::test]
async fn editing_a_provider_changes_its_url_and_clears_its_key_but_keeps_its_id() {
    let state = state();
    let (_, body) = add(
        state.clone(),
        &format!(
            r#"{{"label":"Typo","base_url":"http://127.0.0.1:9/v1","key_ref":"{OTHER_KEY_REF}"}}"#
        ),
    )
    .await;
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/api/providers/{id}");
    let (status, body) = call(
        state.clone(),
        "PUT",
        &path,
        Some(r#"{"base_url":"  http://127.0.0.1:11434/v1 ","key_ref":null}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let edited: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(edited["id"], id.as_str());
    assert_eq!(edited["label"], "Typo", "an absent field stays");
    assert_eq!(edited["base_url"], "http://127.0.0.1:11434/v1");
    assert_eq!(edited["key_ref"], serde_json::Value::Null);
    let (status, body) = call(state, "PUT", &path, Some(r#"{"base_url":"ftp://x"}"#)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("http://"), "the refusal says why: {body}");
}

/// A key goes only to the address it was saved for: an edit that moves the
/// address leaves it unsent until the person saves the reference again, and
/// a reference to one of the person's other secrets, or to one of the app's
/// own tokens, is refused.
#[tokio::test]
async fn a_key_does_not_follow_its_provider_to_another_address() {
    const MOVING_KEY_REF: &str = "RBC_TEST_PROVIDER_MOVING_KEY";
    unsafe { std::env::set_var(MOVING_KEY_REF, SECRET) };
    let state = state();
    let (status, body) = add(
        state.clone(),
        &format!(r#"{{"label":"Moving","base_url":"http://127.0.0.1:9/v1","key_ref":"{MOVING_KEY_REF}"}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let added: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(added["key_resolves"], true, "{body}");
    let path = format!("/api/providers/{}", added["id"].as_str().unwrap());
    let (_, body) = call(
        state.clone(),
        "PUT",
        &path,
        Some(r#"{"base_url":"http://203.0.113.9/v1"}"#),
    )
    .await;
    let moved: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(moved["key_resolves"], false, "{body}");
    let (_, body) = call(state.clone(), "POST", &format!("{path}/test"), None).await;
    assert!(body.contains("key_unconfirmed"), "{body}");
    let (_, body) = call(
        state.clone(),
        "PUT",
        &path,
        Some(&format!(r#"{{"key_ref":"{MOVING_KEY_REF}"}}"#)),
    )
    .await;
    let saved: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(saved["key_resolves"], true, "{body}");
    for other in [
        "GITHUB_TOKEN",
        "HOME",
        "keyring:other-app/me",
        "keyring:rusty-brick-chess/lichess-token",
        "RBC_DESKTOP_TOKEN",
    ] {
        let (status, body) = call(
            state.clone(),
            "PUT",
            &path,
            Some(&format!(r#"{{"key_ref":"{other}"}}"#)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{other}: {body}");
    }
    unsafe { std::env::remove_var(MOVING_KEY_REF) };
}

#[tokio::test]
async fn a_seat_may_name_the_default_model_but_not_another_bare_local_one() {
    let state = state();
    let (status, body) = call(
        state.clone(),
        "PUT",
        "/api/model-seats",
        Some(r#"{"white":{"provider":"local","model":"assistant"}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = call(state.clone(), "GET", "/api/model-seats", None).await;
    assert!(
        body.contains(r#""provider":"local","model":"assistant""#),
        "{body}"
    );
    let (status, _) = call(
        state,
        "PUT",
        "/api/model-seats",
        Some(r#"{"white":{"provider":"local","model":"other"}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
