//! Workspaces and boards.

use super::*;

// --- Schema v4 domain: workspaces, boards, studies -------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceInfo {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub position: i64,
    pub active_board_id: Option<String>,
    pub created: i64,
    pub updated: i64,
    pub archived: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BoardInfo {
    pub id: String,
    pub parent_kind: String,
    pub parent_id: String,
    pub kind: String,
    pub title: String,
    pub variant: String,
    pub start_fen: String,
    pub revision: i64,
    pub mutability: String,
    pub lifecycle: String,
    pub content_json: String,
    pub metadata_json: String,
    pub created: i64,
    pub updated: i64,
}

pub async fn list_workspaces() -> Result<Vec<WorkspaceInfo>, String> {
    json_or_error(
        Request::get("/api/workspaces")
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn create_workspace(title: &str, kind: &str) -> Result<WorkspaceInfo, String> {
    let resp = Request::post("/api/workspaces")
        .json(&serde_json::json!({"title": title, "kind": kind}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// One board, with its content and revision.
pub async fn get_board(id: &str) -> Result<BoardInfo, String> {
    json_or_error(
        Request::get(&format!("/api/boards/{id}"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn list_boards(workspace_id: &str) -> Result<Vec<BoardInfo>, String> {
    json_or_error(
        Request::get(&format!("/api/workspaces/{workspace_id}/boards"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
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
    let resp = Request::post("/api/boards")
        .json(&serde_json::json!({
            "parent_kind": parent_kind,
            "parent_id": parent_id,
            "kind": kind,
            "title": title,
            "start_fen": start_fen,
            "content_json": content_json,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn update_board(
    id: &str,
    expected_revision: i64,
    content_json: &str,
) -> Result<BoardInfo, String> {
    let resp = Request::put(&format!("/api/boards/{id}"))
        .json(&serde_json::json!({
            "expected_revision": expected_revision,
            "content_json": content_json,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn copy_board(id: &str, title: Option<&str>) -> Result<BoardInfo, String> {
    let resp = Request::post(&format!("/api/boards/{id}/copy"))
        .json(&serde_json::json!({"title": title}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Move a board to another parent, as a revision-checked write.
pub async fn reparent_board(
    id: &str,
    parent_kind: &str,
    parent_id: &str,
    expected_revision: i64,
) -> Result<BoardInfo, String> {
    let resp = Request::post(&format!("/api/boards/{id}/reparent"))
        .json(&serde_json::json!({
            "parent_kind": parent_kind,
            "parent_id": parent_id,
            "expected_revision": expected_revision,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn lock_board(id: &str, locked: bool) -> Result<BoardInfo, String> {
    let path = if locked { "lock" } else { "unlock" };
    let resp = Request::post(&format!("/api/boards/{id}/{path}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}
