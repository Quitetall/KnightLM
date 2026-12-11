//! Your own chess, for Home: `GET /api/you`.

use serde::{Deserialize, Serialize};

use crate::LabelCounts;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YouQuery {
    /// The player chosen in the profile, before it is saved.
    #[serde(default)]
    pub player: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct You {
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    /// Newest first.
    pub recent: Vec<YourGame>,
    pub openings: Vec<YourOpening>,
    /// Newest game first.
    pub mistakes: Vec<YourMistake>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YourGame {
    pub id: i64,
    pub white: String,
    pub black: String,
    /// Whether you had White.
    pub as_white: bool,
    pub date: Option<String>,
    /// `won`, `drawn`, `lost` or `unfinished`.
    pub outcome: String,
    pub opening: Option<String>,
    /// `None` until the game is reviewed.
    pub accuracy: Option<f64>,
    pub their_accuracy: Option<f64>,
    /// The position the game ended in, for a picture of it (standard chess only).
    pub fen: Option<String>,
    /// The review's labels for your moves, `None` until the game is reviewed.
    pub counts: Option<LabelCounts>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YourOpening {
    pub name: String,
    pub as_white: bool,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YourMistake {
    pub game_id: i64,
    pub ply: usize,
    /// The position you had to move in.
    pub fen: String,
    pub as_white: bool,
    pub opponent: String,
    pub played: String,
    /// The engine's move, in UCI.
    pub best: String,
}
