//! Studies, their chapters, published versions and each reader's progress.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Study {
    pub id: String,
    pub title: String,
    pub description_md: String,
    pub lifecycle: String,
    pub current_version: i64,
    pub tags_json: String,
    pub metadata_json: String,
    pub created: i64,
    pub updated: i64,
    /// A manual lock, independent of whether the study has been published.
    #[serde(default)]
    pub locked: bool,
}

impl Study {
    /// The study's tags; `tags_json` holds them as a JSON list.
    pub fn tags(&self) -> Vec<String> {
        serde_json::from_str(&self.tags_json).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub study_id: String,
    pub ordinal: i64,
    pub title: String,
    pub primary_board_id: String,
    pub board_ids_json: String,
    pub notes_md: String,
    pub metadata_json: String,
}

impl Chapter {
    /// The boards this chapter shows, in order. A duplicated chapter shows
    /// boards that belong to the original one.
    pub fn board_ids(&self) -> Vec<String> {
        serde_json::from_str(&self.board_ids_json).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyVersion {
    pub id: String,
    pub study_id: String,
    pub version: i64,
    pub bundle_json: String,
    pub created: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyProgress {
    pub study_id: String,
    pub chapter_id: String,
    pub board_id: String,
    pub user: String,
    pub completed: bool,
    pub attempts: i64,
    pub score: Option<f64>,
    pub hints: i64,
    pub mastery: Option<f64>,
    pub last_seen: i64,
}
