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
