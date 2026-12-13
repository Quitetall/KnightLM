//! Workspaces and their boards.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub position: i64,
    pub active_board_id: Option<String>,
    pub created: i64,
    pub updated: i64,
    pub archived: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Board {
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

/// One kept revision of a board, as `GET /api/boards/{id}/revisions` lists
/// it: who made it ("assistant", "mcp", "person"; none for a person's write
/// from before writes named their actor) and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardRevision {
    pub revision: i64,
    pub actor: Option<String>,
    pub created: i64,
}

/// `POST /api/boards/{id}/revisions/{revision}/copy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyRevision {
    pub title: String,
}

/// `POST /api/workspaces`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateWorkspace {
    pub title: String,
    #[serde(default = "analysis")]
    pub kind: String,
}

/// `POST /api/workspaces/{id}/rename`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameWorkspace {
    pub title: String,
}

/// `GET /api/workspaces`: open workspaces, or with `archived=true` the closed
/// ones that still hold boards.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceListQuery {
    #[serde(default)]
    pub archived: bool,
}

/// `POST /api/boards`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateBoard {
    pub parent_kind: String,
    pub parent_id: String,
    #[serde(default = "analysis")]
    pub kind: String,
    pub title: String,
    pub start_fen: String,
    #[serde(default = "empty_object")]
    pub content_json: String,
}

fn analysis() -> String {
    "analysis".into()
}

fn empty_object() -> String {
    "{}".into()
}

/// `PUT /api/boards/{id}`: new content, if the board is still at the revision
/// the caller saw.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateBoard {
    pub expected_revision: i64,
    pub content_json: String,
}

/// `POST /api/boards/{id}/copy`: an absent parent copies beside the original.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CopyBoard {
    pub parent_kind: Option<String>,
    pub parent_id: Option<String>,
    pub title: Option<String>,
}

/// `POST /api/boards/{id}/reparent`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReparentBoard {
    pub parent_kind: String,
    pub parent_id: String,
    /// The revision the caller saw; a board that moved on is a conflict.
    pub expected_revision: i64,
}
