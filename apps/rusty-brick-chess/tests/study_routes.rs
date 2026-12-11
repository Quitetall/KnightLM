//! Board and study routes: a stale or missing board is a conflict or a 404
//! rather than a bad request, and a study body of the wrong shape is refused
//! instead of being read as empty.

mod common;

use axum::http::StatusCode;
use common::{call, state};
use serde_json::json;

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

    let (status, body) = call(&state, "PUT", &path, Some(write(board.revision))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&state, "PUT", &path, Some(write(board.revision))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("revision conflict")
    );
    let (status, _) = call(&state, "PUT", "/api/boards/no-such-board", Some(write(1))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_study_body_of_the_wrong_shape_is_refused() {
    let state = state();
    let study = state.db.create_study("Openings", "").unwrap();
    let path = format!("/api/studies/{}", study.id);

    let (status, _) = call(&state, "PUT", &path, Some(json!({"title": 5}))).await;
    assert!(status.is_client_error(), "{status}");
    let reorder = format!("{path}/chapters/reorder");
    let (status, _) = call(&state, "POST", &reorder, Some(json!({}))).await;
    assert!(status.is_client_error(), "{status}");

    let (status, body) = call(&state, "PUT", &path, Some(json!({"title": "Endgames"}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        state.db.study(&study.id).unwrap().unwrap().title,
        "Endgames"
    );
}
