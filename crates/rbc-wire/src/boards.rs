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
