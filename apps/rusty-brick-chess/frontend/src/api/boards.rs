//! Workspaces and boards.

use super::*;

pub use rbc_wire::Board;
use rbc_wire::{
    BoardRevision, CopyBoard, CopyRevision, CreateBoard, CreateWorkspace, RenameWorkspace,
    ReparentBoard, UpdateBoard, Workspace,
};

/// The open workspaces.
pub async fn list_workspaces() -> Result<Vec<Workspace>, String> {
    get("/api/workspaces").json().await
}

/// Closed workspaces that still hold boards, most recently closed first.
pub async fn archived_workspaces() -> Result<Vec<Workspace>, String> {
    get("/api/workspaces?archived=true").json().await
}

pub async fn get_workspace(id: &str) -> Result<Workspace, String> {
    get(&format!("/api/workspaces/{id}")).json().await
}

pub async fn rename_workspace(id: &str, title: &str) -> Result<Workspace, String> {
    let body = RenameWorkspace {
        title: title.into(),
    };
    post(&format!("/api/workspaces/{id}/rename"), &body)
        .json()
        .await
}

/// Close a workspace; its boards stay.
pub async fn archive_workspace(id: &str) -> Result<Workspace, String> {
    post_empty(&format!("/api/workspaces/{id}/archive"))
        .json()
        .await
}

pub async fn restore_workspace(id: &str) -> Result<Workspace, String> {
    post_empty(&format!("/api/workspaces/{id}/restore"))
        .json()
        .await
}

pub async fn create_workspace(title: &str, kind: &str) -> Result<Workspace, String> {
    let body = CreateWorkspace {
        title: title.into(),
        kind: kind.into(),
    };
    post("/api/workspaces", &body).json().await
}

/// One board, with its content and revision.
pub async fn get_board(id: &str) -> Result<Board, String> {
    get(&format!("/api/boards/{id}")).json().await
}

pub async fn list_boards(workspace_id: &str) -> Result<Vec<Board>, String> {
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
) -> Result<Board, String> {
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
) -> Result<Board, String> {
    let body = UpdateBoard {
        expected_revision,
        content_json: content_json.into(),
    };
    put(&format!("/api/boards/{id}"), &body).json().await
}

pub async fn copy_board(id: &str, title: Option<&str>) -> Result<Board, String> {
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
) -> Result<Board, String> {
    let body = ReparentBoard {
        parent_kind: parent_kind.into(),
        parent_id: parent_id.into(),
        expected_revision,
    };
    post(&format!("/api/boards/{id}/reparent"), &body)
        .json()
        .await
}

pub async fn lock_board(id: &str, locked: bool) -> Result<Board, String> {
    let path = if locked { "lock" } else { "unlock" };
    post_empty(&format!("/api/boards/{id}/{path}")).json().await
}

/// Who changed a board and when, newest first.
pub async fn board_revisions(id: &str) -> Result<Vec<BoardRevision>, String> {
    get(&format!("/api/boards/{id}/revisions")).json().await
}

/// A new board beside board `id` holding its revision `revision`.
pub async fn copy_board_revision(id: &str, revision: i64, title: &str) -> Result<Board, String> {
    let body = CopyRevision {
        title: title.into(),
    };
    post(
        &format!("/api/boards/{id}/revisions/{revision}/copy"),
        &body,
    )
    .json()
    .await
}
