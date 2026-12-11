//! How the API answers a request it cannot serve: a 4xx with a readable
//! `{"error"}` for the caller's mistakes, never a 500 that carries internal
//! text. None of these reach the network or an engine.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn state() -> rusty_brick_chess::api::AppState {
    rusty_brick_chess::api::AppState {
        tournament_actions: Default::default(),
        db: rbc_db::Db::open_memory().expect("memory database"),
        db_dir: std::env::temp_dir(),
        data_dir: std::env::temp_dir(),
        engine_path: None,
        model_url: None,
        default_depth: 12,
        console: Default::default(),
        turn_cancels: Default::default(),
        lamu_child: Default::default(),
    }
}

async fn call(
    state: &rusty_brick_chess::api::AppState,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder().method(method).uri(path);
    let request = match body {
        Some(json) => request
            .header("content-type", "application/json")
            .body(Body::from(json.to_string())),
        None => request.body(Body::empty()),
    };
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request.unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

#[tokio::test]
async fn a_database_name_that_leaves_the_folder_is_refused() {
    let state = state();
    for (path, name) in [
        ("/api/databases", "../x"),
        ("/api/databases/switch", "games.db"),
    ] {
        let (status, body) = call(&state, "POST", path, Some(json!({ "name": name }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {name}: {body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("database names may use"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn an_unknown_provider_or_username_is_the_callers_mistake() {
    let state = state();
    for (path, body) in [
        (
            "/api/accounts/link",
            json!({"provider": "fide", "username": "someone"}),
        ),
        ("/api/accounts/import", json!({"provider": "fide"})),
        ("/api/import/lichess", json!({"username": "bad user!"})),
        ("/api/import/chesscom", json!({"username": "../x"})),
    ] {
        let (status, reply) = call(&state, "POST", path, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {reply}");
    }
}

#[tokio::test]
async fn a_refused_setting_saves_nothing() {
    let state = state();
    for body in [
        json!({"depth": 9, "engine_path": "/a", "ui_look": "nope"}),
        json!({"depth": 9, "engine_path": "/a", "keybinds": "not json"}),
    ] {
        let (status, reply) = call(&state, "PUT", "/api/settings", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    }
    let (_, settings) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(settings["depth"], 12, "{settings}");
    assert_eq!(settings["engine_path"], Value::Null, "{settings}");

    let (status, saved) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"depth": 9, "ui_look": " hall ", "sound_volume": 400})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["depth"], 9);
    assert_eq!(saved["ui_look"], "hall");
    assert_eq!(saved["sound_volume"], 100);
}

#[tokio::test]
async fn a_settings_read_that_fails_is_an_error_not_the_defaults() {
    let state = state();
    state
        .db
        .connection_for_test()
        .execute_batch("DROP TABLE settings")
        .unwrap();
    let (status, reply) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{reply}");
}

#[tokio::test]
async fn an_annotation_goes_on_the_game_in_the_path() {
    let state = state();
    let ids = state
        .db
        .import_pgn("[White \"A\"]\n[Black \"B\"]\n\n1. e4 e5 *\n", None)
        .unwrap();
    let path = format!("/api/games/{}/annotations", ids[0]);
    let note = json!({"ply": 1, "path": "0", "comment": "fine", "nag": 1});
    let (status, reply) = call(&state, "POST", &path, Some(note.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let (_, rows) = call(&state, "GET", &path, None).await;
    assert_eq!(rows[0]["comment"], "fine", "{rows}");

    let missing = format!("/api/games/{}/annotations", ids[0] + 1);
    let (status, _) = call(&state, "POST", &missing, Some(note)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn recognition_without_the_model_is_unavailable() {
    let mut state = state();
    state.data_dir = std::path::PathBuf::from("/nonexistent/rbc-vision-test");
    let (status, body) = call(
        &state,
        "POST",
        "/api/vision/recognize",
        Some(json!({ "image": "data:image/png;base64,AAEC" })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}
