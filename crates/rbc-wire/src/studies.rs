//! Studies, their chapters, published versions and each reader's progress.

use serde::{Deserialize, Serialize};

use crate::{Arrow, Circle};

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

/// The comment and mark on one move of a study board. A board's content keeps
/// them as `annotations`; `ply` is the move's index, 0 for the first move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlyAnnotation {
    pub ply: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// An arrow or circle drawn at one position of a study board. A board's
/// content keeps them as `ply_shapes`, a map from the position ("0" is the
/// start, "3" the position after three moves) to a list of these, in the
/// board widget's own JSON: `{"kind":"arrow","from":"e2","to":"e4","color":"green"}`.
/// A kind this build does not draw stays in the list as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlyShape {
    Arrow(Arrow),
    Circle(Circle),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyVersion {
    pub id: String,
    pub study_id: String,
    pub version: i64,
    pub bundle_json: String,
    pub created: i64,
}

/// `GET /api/studies/{id}/versions`: one published version, without the
/// content it froze.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyVersionSummary {
    pub id: String,
    pub version: i64,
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

/// `POST /api/studies`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateStudy {
    pub title: String,
    #[serde(default)]
    pub description_md: String,
}

/// `PUT /api/studies/{id}`: a study's own fields; an absent one is left as it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateStudy {
    pub title: Option<String>,
    pub description_md: Option<String>,
    pub tags: Option<Vec<String>>,
}

/// `POST /api/studies/{id}/publish`, if the study is still at this version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishStudy {
    pub expected_version: i64,
}

/// `POST /api/studies/{id}/lock`: a manual lock, independent of publishing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockStudy {
    /// Absent locks.
    #[serde(default)]
    pub locked: Option<bool>,
}

/// `POST /api/studies/{id}/branch`: a new draft from a published version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BranchStudy {
    /// Absent, or not a version number, branches from the latest version.
    #[serde(default)]
    pub version: Option<i64>,
}

/// `POST /api/studies/{id}/chapters`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateChapter {
    pub title: String,
    /// Defaults to the start position.
    #[serde(default)]
    pub start_fen: Option<String>,
    #[serde(default)]
    pub notes_md: String,
}

/// `PUT /api/studies/{id}/chapters/{chapter_id}`: an absent field is left as it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateChapter {
    pub title: Option<String>,
    pub notes_md: Option<String>,
}

/// `POST /api/studies/{id}/chapters/reorder`: the listed chapters first, the
/// rest after them in their order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReorderChapters {
    pub chapter_ids: Vec<String>,
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/boards`: a board in the strip.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewChapterBoard {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub content_json: Option<String>,
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/primary`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimaryBoard {
    pub board_id: String,
}

/// `POST /api/studies/import-pgn`: a Lichess study export, or any PGN with
/// one game per chapter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportStudyPgn {
    pub pgn: String,
    /// The new study's title; without one, the PGN's `StudyName` names it.
    #[serde(default)]
    pub title: Option<String>,
}

/// What `POST /api/studies/import` and `/api/studies/import-pgn` made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyImported {
    pub study_id: String,
    pub title: String,
    pub chapters: usize,
    pub boards: usize,
    /// Top-level bundle fields this build does not know; they were not imported.
    #[serde(default)]
    pub unknown_fields: Vec<String>,
}

/// The reader progress is kept under when a request names nobody.
pub const DEFAULT_READER: &str = "local";

fn default_reader() -> String {
    DEFAULT_READER.into()
}

/// `GET /api/studies/{id}/progress`: whose progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressQuery {
    #[serde(default = "default_reader")]
    pub user: String,
}

/// `PUT /api/studies/{id}/progress`: one reader's progress on one board. A
/// field left out keeps what is stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetProgress {
    pub chapter_id: String,
    pub board_id: String,
    #[serde(default = "default_reader")]
    pub user: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hints: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastery: Option<f64>,
}

/// `POST /api/studies/{id}/practice`: a practice run on one board, finished.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PracticeRun {
    pub chapter_id: String,
    pub board_id: String,
    #[serde(default = "default_reader")]
    pub user: String,
    /// The moves the reader had to find.
    pub moves: u32,
    /// Of those, the ones not found at the first try.
    pub missed: u32,
    /// The hints taken.
    #[serde(default)]
    pub hints: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn progress_that_names_no_reader_is_kept_under_the_default_one() {
        let body: SetProgress =
            serde_json::from_value(json!({"chapter_id": "c", "board_id": "b"})).unwrap();
        assert_eq!(body.user, DEFAULT_READER);
        assert!(!body.completed);
        assert_eq!((body.attempts, body.score), (None, None), "absent keeps");
    }
}
