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

/// The reader progress is kept under when a request names nobody.
pub const DEFAULT_READER: &str = "local";

fn default_reader() -> String {
    DEFAULT_READER.into()
}

/// `PUT /api/studies/{id}/progress`: one reader's progress on one board.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetProgress {
    pub chapter_id: String,
    pub board_id: String,
    #[serde(default = "default_reader")]
    pub user: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub attempts: i64,
    pub score: Option<f64>,
    #[serde(default)]
    pub hints: i64,
    pub mastery: Option<f64>,
}

/// Two studies to compare, as stored and as a client sends them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareScope {
    pub left: String,
    pub right: String,
}

/// What `/api/compare/scope` answers: the two studies, while a scope is set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScopeState {
    pub active: bool,
    #[serde(flatten)]
    pub scope: Option<CompareScope>,
}

/// `GET /api/compare?format=markdown`: the comparison as Markdown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompareMarkdown {
    pub markdown: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_compare_scope_answer_keeps_its_json_shape() {
        let off = ScopeState {
            active: false,
            scope: None,
        };
        assert_eq!(
            serde_json::to_value(&off).unwrap(),
            json!({"active": false})
        );
        let on = ScopeState {
            active: true,
            scope: Some(CompareScope {
                left: "a".into(),
                right: "b".into(),
            }),
        };
        assert_eq!(
            serde_json::to_value(&on).unwrap(),
            json!({"active": true, "left": "a", "right": "b"})
        );
        let read: ScopeState = serde_json::from_value(json!({"active": false})).unwrap();
        assert_eq!(read.scope, None);
    }

    #[test]
    fn progress_that_names_no_reader_is_kept_under_the_default_one() {
        let body: SetProgress =
            serde_json::from_value(json!({"chapter_id": "c", "board_id": "b"})).unwrap();
        assert_eq!(body.user, DEFAULT_READER);
        assert!(!body.completed);
    }
}
