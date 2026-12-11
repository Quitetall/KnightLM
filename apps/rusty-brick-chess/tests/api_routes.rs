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
