//! Board and study routes: a stale or missing board is a conflict or a 404
//! rather than a bad request, and a study body of the wrong shape is refused
//! instead of being read as empty.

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
        default_depth: 8,
        console: Default::default(),
        turn_cancels: Default::default(),
        lamu_child: Default::default(),
    }
}

async fn call(
    state: &rusty_brick_chess::api::AppState,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request)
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
async fn a_stale_board_write_is_a_conflict_and_a_missing_board_is_not_found() {
    let state = state();
    let workspace = state.db.create_workspace("W", "analysis").unwrap();
    let board = state
        .db
        .create_board(
            "workspace",
            &workspace.id,
            "analysis",
            "B",
            knightlm_core::state::START_FEN,
            "{}",
        )
        .unwrap();
    let path = format!("/api/boards/{}", board.id);
    let write = |revision: i64| json!({"expected_revision": revision, "content_json": "{}"});

    let (status, body) = call(&state, "PUT", &path, write(board.revision)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&state, "PUT", &path, write(board.revision)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("revision conflict")
    );
    let (status, _) = call(&state, "PUT", "/api/boards/no-such-board", write(1)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_study_body_of_the_wrong_shape_is_refused() {
    let state = state();
    let study = state.db.create_study("Openings", "").unwrap();
    let path = format!("/api/studies/{}", study.id);

    let (status, _) = call(&state, "PUT", &path, json!({"title": 5})).await;
    assert!(status.is_client_error(), "{status}");
    let reorder = format!("{path}/chapters/reorder");
    let (status, _) = call(&state, "POST", &reorder, json!({})).await;
    assert!(status.is_client_error(), "{status}");

    let (status, body) = call(&state, "PUT", &path, json!({"title": "Endgames"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        state.db.study(&study.id).unwrap().unwrap().title,
        "Endgames"
    );
}
