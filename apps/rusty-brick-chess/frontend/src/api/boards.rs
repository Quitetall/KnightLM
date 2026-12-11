//! Workspaces and boards.

use super::*;

pub use rbc_wire::{Board as BoardInfo, Workspace as WorkspaceInfo};
use rbc_wire::{CopyBoard, CreateBoard, CreateWorkspace, ReparentBoard, UpdateBoard};

pub async fn list_workspaces() -> Result<Vec<WorkspaceInfo>, String> {
    get("/api/workspaces").json().await
}

pub async fn create_workspace(title: &str, kind: &str) -> Result<WorkspaceInfo, String> {
    let body = CreateWorkspace {
        title: title.into(),
        kind: kind.into(),
    };
    post("/api/workspaces", &body).json().await
}

/// One board, with its content and revision.
pub async fn get_board(id: &str) -> Result<BoardInfo, String> {
    get(&format!("/api/boards/{id}")).json().await
}

pub async fn list_boards(workspace_id: &str) -> Result<Vec<BoardInfo>, String> {
    get(&format!("/api/workspaces/{workspace_id}/boards"))
        .json()
        .await
}

pub async fn create_board(
    parent_kind: &str,
    parent_id: &str,
    kind: &str,
    title: &str,
    start_fen: &str,
    content_json: &str,
) -> Result<BoardInfo, String> {
    let body = CreateBoard {
        parent_kind: parent_kind.into(),
        parent_id: parent_id.into(),
        kind: kind.into(),
        title: title.into(),
        start_fen: start_fen.into(),
        content_json: content_json.into(),
    };
    post("/api/boards", &body).json().await
}

pub async fn update_board(
    id: &str,
    expected_revision: i64,
    content_json: &str,
) -> Result<BoardInfo, String> {
    let body = UpdateBoard {
        expected_revision,
        content_json: content_json.into(),
    };
    put(&format!("/api/boards/{id}"), &body).json().await
}

pub async fn copy_board(id: &str, title: Option<&str>) -> Result<BoardInfo, String> {
    let body = CopyBoard {
        title: title.map(str::to_owned),
        ..CopyBoard::default()
    };
    post(&format!("/api/boards/{id}/copy"), &body).json().await
}

/// Move a board to another parent, as a revision-checked write.
pub async fn reparent_board(
    id: &str,
    parent_kind: &str,
    parent_id: &str,
    expected_revision: i64,
) -> Result<BoardInfo, String> {
    let body = ReparentBoard {
        parent_kind: parent_kind.into(),
        parent_id: parent_id.into(),
        expected_revision,
    };
    post(&format!("/api/boards/{id}/reparent"), &body)
        .json()
        .await
}

pub async fn lock_board(id: &str, locked: bool) -> Result<BoardInfo, String> {
    let path = if locked { "lock" } else { "unlock" };
    post_empty(&format!("/api/boards/{id}/{path}")).json().await
}
