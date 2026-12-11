//! A game's review: what `GET /api/games/{id}/report` answers.
//!
//! brick-chess-analysis makes the report and the server sends it as it is;
//! these are the parts the frontend reads, and the server's tests read a real
//! report into them. A label this version does not know reads as `Unknown`,
//! so a review stored by another version still opens.

use serde::{Deserialize, Serialize};

/// How many moves the review gave each label.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LabelCounts {
    pub best: usize,
    pub excellent: usize,
    pub good: usize,
    pub inaccuracy: usize,
    pub mistake: usize,
    pub blunder: usize,
}

/// The review's verdict on a move (Lichess's labels; it never says
/// "excellent", which the report's counts still carry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveLabel {
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
    /// No label yet, or one this version does not know. Shows as nothing.
    #[default]
    #[serde(other)]
    Unknown,
}

impl MoveLabel {
    pub fn is_error(self) -> bool {
        self == Self::Inaccuracy || self.is_serious()
    }

    pub fn is_serious(self) -> bool {
        matches!(self, Self::Mistake | Self::Blunder)
    }
}

/// The label as the stylesheet, exported reports and saved comments name it.
impl std::fmt::Display for MoveLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Best => "best",
            Self::Excellent => "excellent",
            Self::Good => "good",
            Self::Inaccuracy => "inaccuracy",
            Self::Mistake => "mistake",
            Self::Blunder => "blunder",
            Self::Unknown => "",
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AnalyzedMove {
    pub ply: usize,
    pub san: String,
    pub uci: String,
    pub lichess: MoveLabel,
    pub win_before: f64,
    pub win_after: f64,
    pub accuracy: f64,
    pub best_move: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameReport {
    pub moves: Vec<AnalyzedMove>,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub lichess_counts: LabelCounts,
    pub expected_points_counts: LabelCounts,
    /// Lichess labels of each side's moves (reviews stored before these were
    /// counted have none).
    #[serde(default)]
    pub white_counts: LabelCounts,
    #[serde(default)]
    pub black_counts: LabelCounts,
}

/// `GET /api/games/{id}/report` and `GET /api/games/{id}/evals`: the engine
/// depth; the evaluations without one are the latest stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    pub depth: Option<u32>,
}

/// `GET /api/games/{id}/report`.
#[derive(Debug, Clone, Deserialize)]
pub struct ReportReply {
    pub report: GameReport,
}
