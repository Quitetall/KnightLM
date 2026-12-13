//! Comparing two studies: the scope the assistant sees, the structural diff
//! `GET /api/compare` answers, and the same diff as Markdown.
//!
//! rbc_ai::diff builds the diff; the Compare page renders it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// `GET /api/compare`: the two studies, whose progress to show beside each
/// chapter, and the answer's format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareQuery {
    pub left: String,
    pub right: String,
    pub user: Option<String>,
    /// [`CompareQuery::MARKDOWN`] is what a person pastes into a review; the
    /// default is the structured document a UI reads.
    pub format: Option<String>,
}

impl CompareQuery {
    /// The `format` that asks for [`CompareMarkdown`].
    pub const MARKDOWN: &str = "markdown";
}

/// What happened to a thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Removed,
    Changed,
    Unchanged,
}

impl Change {
    /// Whether this entry is worth showing.
    pub fn is_a_change(self) -> bool {
        !matches!(self, Change::Unchanged)
    }

    /// The word the JSON uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
            Change::Unchanged => "unchanged",
        }
    }
}

/// One field that differs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub left: String,
    pub right: String,
}

/// A chapter and what became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterDiff {
    pub change: Change,
    pub left_id: Option<String>,
    pub right_id: Option<String>,
    pub title: String,
    /// Boards that only one side has. Full diffs, not just titles, so a UI can
    /// show an added board's position instead of a name.
    pub boards_removed: Vec<BoardDiff>,
    pub boards_added: Vec<BoardDiff>,
    pub boards_changed: Vec<BoardDiff>,
    pub fields: Vec<FieldChange>,
    pub notes: Option<TextDiff>,
    /// Completion on each side, when a user was given.
    pub progress: Option<ProgressDiff>,
}

/// A board inside a chapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardDiff {
    pub change: Change,
    pub title: String,
    pub left_id: Option<String>,
    pub right_id: Option<String>,
    /// The ply at which the move trees first differ, if they do.
    pub first_divergence: Option<usize>,
    /// Moves present only on the left, at `first_divergence`.
    pub moves_removed: Vec<String>,
    pub moves_added: Vec<String>,
    /// Arrows and circles that are not on both sides: "arrow e2-e4" for one
    /// kept for the whole board, "arrow e2-e4 at ply 3" for one drawn at a
    /// position.
    pub shapes_left_only: Vec<String>,
    pub shapes_right_only: Vec<String>,
    /// Annotations that differ, as `ply: comment` lines.
    pub annotations_left_only: Vec<String>,
    pub annotations_right_only: Vec<String>,
    pub fields: Vec<FieldChange>,
    pub notes: Option<TextDiff>,
    /// How many moves each side has, so a UI can step both boards to the end.
    pub left_plies: usize,
    pub right_plies: usize,
    /// The two sides as PGN, so a UI can show the positions without a second
    /// round trip. Empty when that side has no board.
    pub left_pgn: String,
    pub right_pgn: String,
}

/// A markdown or text difference, as lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextDiff {
    pub removed: Vec<String>,
    pub added: Vec<String>,
}

impl TextDiff {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty()
    }
}

/// One chapter's completion, on each side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressDiff {
    pub user: String,
    pub left_completed: bool,
    pub right_completed: bool,
    pub left_score: Option<f64>,
    pub right_score: Option<f64>,
}

/// The whole report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffReport {
    pub left: StudySummary,
    pub right: StudySummary,
    pub chapters: Vec<ChapterDiff>,
    pub fields: Vec<FieldChange>,
    /// Reserved for R2: the Lua lesson engine. Present and null so a consumer can
    /// read the field today and a later version can fill it without changing the
    /// document's shape.
    pub lua: Option<LuaDiff>,
    /// True when the two sides have nothing worth reporting.
    pub identical: bool,
}

/// Reserved: source, hooks and actions, compared when the Lua runtime lands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LuaDiff {
    pub left: Option<Value>,
    pub right: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudySummary {
    pub id: String,
    pub title: String,
    pub lifecycle: String,
    pub version: i64,
    pub chapters: usize,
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
    fn the_diff_keeps_its_json_shape() {
        let summary = |id: &str| StudySummary {
            id: id.into(),
            title: id.to_uppercase(),
            lifecycle: "draft".into(),
            version: 2,
            chapters: 1,
        };
        let board = BoardDiff {
            change: Change::Added,
            title: "Main".into(),
            left_id: None,
            right_id: Some("b".into()),
            first_divergence: Some(3),
            moves_removed: vec![],
            moves_added: vec!["Nf3".into()],
            shapes_left_only: vec![],
            shapes_right_only: vec!["circle e4".into()],
            annotations_left_only: vec![],
            annotations_right_only: vec!["1: good".into()],
            fields: vec![],
            notes: None,
            left_plies: 0,
            right_plies: 1,
            left_pgn: String::new(),
            right_pgn: "1. e4".into(),
        };
        let report = DiffReport {
            left: summary("l"),
            right: summary("r"),
            chapters: vec![ChapterDiff {
                change: Change::Changed,
                left_id: Some("c1".into()),
                right_id: Some("c2".into()),
                title: "Openings".into(),
                boards_removed: vec![],
                boards_added: vec![board],
                boards_changed: vec![],
                fields: vec![FieldChange {
                    field: "title".into(),
                    left: "A".into(),
                    right: "B".into(),
                }],
                notes: Some(TextDiff {
                    removed: vec!["old".into()],
                    added: vec![],
                }),
                progress: Some(ProgressDiff {
                    user: "you".into(),
                    left_completed: false,
                    right_completed: true,
                    left_score: None,
                    right_score: Some(0.5),
                }),
            }],
            fields: vec![],
            lua: None,
            identical: false,
        };
        let json = json!({
            "left": {"id": "l", "title": "L", "lifecycle": "draft", "version": 2, "chapters": 1},
            "right": {"id": "r", "title": "R", "lifecycle": "draft", "version": 2, "chapters": 1},
            "chapters": [{
                "change": "changed", "left_id": "c1", "right_id": "c2", "title": "Openings",
                "boards_removed": [],
                "boards_added": [{
                    "change": "added", "title": "Main", "left_id": null, "right_id": "b",
                    "first_divergence": 3, "moves_removed": [], "moves_added": ["Nf3"],
                    "shapes_left_only": [], "shapes_right_only": ["circle e4"],
                    "annotations_left_only": [], "annotations_right_only": ["1: good"],
                    "fields": [], "notes": null, "left_plies": 0, "right_plies": 1,
                    "left_pgn": "", "right_pgn": "1. e4"
                }],
                "boards_changed": [],
                "fields": [{"field": "title", "left": "A", "right": "B"}],
                "notes": {"removed": ["old"], "added": []},
                "progress": {"user": "you", "left_completed": false, "right_completed": true,
                    "left_score": null, "right_score": 0.5}
            }],
            "fields": [],
            "lua": null,
            "identical": false
        });
        assert_eq!(serde_json::to_value(&report).unwrap(), json);
        assert_eq!(serde_json::from_value::<DiffReport>(json).unwrap(), report);
        for change in [
            Change::Added,
            Change::Removed,
            Change::Changed,
            Change::Unchanged,
        ] {
            assert_eq!(serde_json::to_value(change).unwrap(), change.as_str());
        }
    }
}
