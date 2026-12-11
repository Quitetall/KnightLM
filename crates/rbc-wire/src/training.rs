//! Puzzles and repertoire review.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: String,
    pub moves_san: String,
    pub rating: i32,
    pub rating_deviation: i32,
    pub popularity: i32,
    pub nb_plays: i32,
    pub themes: Option<String>,
    pub game_url: Option<String>,
    pub opening_tags: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PuzzleAttempt {
    pub id: i64,
    pub puzzle_id: String,
    pub solved: bool,
    pub rating_before: i32,
    pub rating_after: i32,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repertoire {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub cards: i64,
    pub due: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepertoireCard {
    pub id: i64,
    pub repertoire_id: i64,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub due_at: String,
    pub interval_days: f64,
    pub ease: f64,
    pub reviews: i64,
    pub lapses: i64,
}

/// How many puzzles carry a theme.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeCount {
    pub theme: String,
    pub count: i64,
}

/// `POST /api/repertoires`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewRepertoire {
    pub name: String,
    pub color: String,
}

/// `POST /api/repertoires/review`: whether the card was answered right.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardReview {
    pub card_id: i64,
    pub correct: bool,
}

/// How many rows an import added: repertoire lines or puzzles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Imported {
    pub imported: usize,
}

/// `GET /api/puzzles/next`: a puzzle near this rating (the saved puzzle
/// rating when absent), with this theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PuzzleQuery {
    #[serde(default)]
    pub rating: Option<i32>,
    #[serde(default)]
    pub theme: Option<String>,
}

/// `GET /api/puzzles/attempts`: how many of the latest attempts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptsQuery {
    #[serde(default)]
    pub limit: Option<u32>,
}

/// `POST /api/puzzles/attempt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PuzzleTry {
    pub puzzle_id: String,
    pub solved: bool,
}

/// The person's puzzle rating before and after an attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PuzzleRated {
    pub rating_before: i32,
    pub rating_after: i32,
}

/// `POST /api/puzzles/import`: puzzles in Lichess's CSV layout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PuzzleCsv {
    pub csv: String,
}
