//! Workspace routes: renaming and closing a tab reach the server, a closed
//! workspace keeps its boards and can be reopened.

mod common;

use axum::http::StatusCode;
use common::{call, state};
use serde_json::json;

#[tokio::test]
async fn a_workspace_renames_closes_and_reopens_with_its_boards() {
    let state = state();
    let workspace = state.db.create_workspace("Prep", "analysis").unwrap();
    state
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
    let path = format!("/api/workspaces/{}", workspace.id);

    let (status, body) = call(
        &state,
        "POST",
        &format!("{path}/rename"),
        Some(json!({"title": "Najdorf"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = call(&state, "GET", &path, None).await;
    assert_eq!(body["title"], "Najdorf");
    let (status, _) = call(
        &state,
        "POST",
        &format!("{path}/rename"),
        Some(json!({"title": "  "})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = call(&state, "POST", &format!("{path}/archive"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, open) = call(&state, "GET", "/api/workspaces", None).await;
    assert_eq!(open, json!([]), "a closed workspace is not listed as open");
    let (_, closed) = call(&state, "GET", "/api/workspaces?archived=true", None).await;
    assert_eq!(closed[0]["id"], json!(workspace.id));
    let (_, boards) = call(&state, "GET", &format!("{path}/boards"), None).await;
    assert_eq!(boards.as_array().unwrap().len(), 1, "its boards stay");

    let (status, _) = call(&state, "POST", &format!("{path}/restore"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, open) = call(&state, "GET", "/api/workspaces", None).await;
    assert_eq!(open[0]["id"], json!(workspace.id));

    let (status, _) = call(&state, "POST", "/api/workspaces/nope/archive", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&state, "GET", "/api/workspaces/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_persons_write_is_in_the_boards_history_and_an_old_revision_copies() {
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
    let write = json!({"expected_revision": 1, "content_json": r#"{"moves":["e4"]}"#});
    let (status, body) = call(&state, "PUT", &path, Some(write)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, history) = call(&state, "GET", &format!("{path}/revisions"), None).await;
    assert_eq!(status, StatusCode::OK, "{history}");
    assert_eq!(history[0]["revision"], 2);
    assert_eq!(history[0]["actor"], "person");
    assert_eq!(history[1]["revision"], 1);

    let (status, copy) = call(
        &state,
        "POST",
        &format!("{path}/revisions/1/copy"),
        Some(json!({"title": "B r1"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{copy}");
    assert_eq!(copy["content_json"], "{}");
    assert_eq!(copy["parent_id"], json!(workspace.id));
    let (status, _) = call(
        &state,
        "POST",
        &format!("{path}/revisions/7/copy"),
        Some(json!({"title": "X"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&state, "GET", "/api/boards/nope/revisions", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
