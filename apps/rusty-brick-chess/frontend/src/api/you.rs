//! Your own chess, for Home.

use super::*;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct You {
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub recent: Vec<YourGame>,
    pub openings: Vec<YourOpening>,
    pub mistakes: Vec<YourMistake>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct YourGame {
    pub id: i64,
    pub white: String,
    pub black: String,
    pub as_white: bool,
    pub outcome: String,
    pub opening: Option<String>,
    pub accuracy: Option<f64>,
    pub their_accuracy: Option<f64>,
    /// The position the game ended in.
    #[serde(default)]
    pub fen: Option<String>,
    /// The review's labels for your moves, once reviewed.
    #[serde(default)]
    pub counts: Option<Counts>,
}

/// How many of your moves the review gave each label.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct Counts {
    pub best: usize,
    pub excellent: usize,
    pub good: usize,
    pub inaccuracy: usize,
    pub mistake: usize,
    pub blunder: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct YourOpening {
    pub name: String,
    pub as_white: bool,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct YourMistake {
    pub game_id: i64,
    pub ply: usize,
    pub fen: String,
    pub as_white: bool,
    pub opponent: String,
    pub played: String,
    pub best: String,
}

pub async fn you(player: &str) -> Result<You, String> {
    let url = if player.is_empty() {
        "/api/you".to_owned()
    } else {
        format!("/api/you?player={}", encode(player))
    };
    json_or_error(Request::get(&url).send().await.map_err(|e| e.to_string())?).await
}
