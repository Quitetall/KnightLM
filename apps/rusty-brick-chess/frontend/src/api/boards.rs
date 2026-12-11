//! Workspaces and boards.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceInfo {
    pub id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BoardInfo {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub variant: String,
    pub start_fen: String,
    pub revision: i64,
    pub mutability: String,
    pub lifecycle: String,
    pub content_json: String,
}

pub async fn list_workspaces() -> Result<Vec<WorkspaceInfo>, String> {
    get("/api/workspaces").json().await
}

pub async fn create_workspace(title: &str, kind: &str) -> Result<WorkspaceInfo, String> {
    post("/api/workspaces", &json!({ "title": title, "kind": kind }))
        .json()
        .await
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
    let body = json!({
        "parent_kind": parent_kind,
        "parent_id": parent_id,
        "kind": kind,
        "title": title,
        "start_fen": start_fen,
        "content_json": content_json,
    });
    post("/api/boards", &body).json().await
}

pub async fn update_board(
    id: &str,
    expected_revision: i64,
    content_json: &str,
) -> Result<BoardInfo, String> {
    let body = json!({ "expected_revision": expected_revision, "content_json": content_json });
    put(&format!("/api/boards/{id}"), &body).json().await
}

pub async fn copy_board(id: &str, title: Option<&str>) -> Result<BoardInfo, String> {
    post(
        &format!("/api/boards/{id}/copy"),
        &json!({ "title": title }),
    )
    .json()
    .await
}

/// Move a board to another parent, as a revision-checked write.
pub async fn reparent_board(
    id: &str,
    parent_kind: &str,
    parent_id: &str,
    expected_revision: i64,
) -> Result<BoardInfo, String> {
    let body = json!({
        "parent_kind": parent_kind,
        "parent_id": parent_id,
        "expected_revision": expected_revision,
    });
    post(&format!("/api/boards/{id}/reparent"), &body)
        .json()
        .await
}

pub async fn lock_board(id: &str, locked: bool) -> Result<BoardInfo, String> {
    let path = if locked { "lock" } else { "unlock" };
    post_empty(&format!("/api/boards/{id}/{path}")).json().await
}
