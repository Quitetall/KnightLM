//! Stored games and what is listed about them.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    pub event: Option<String>,
    pub site: Option<String>,
    pub date: Option<String>,
    pub round: Option<String>,
    pub white: String,
    pub white_elo: Option<i32>,
    pub black: String,
    pub black_elo: Option<i32>,
    pub result: String,
    pub fen: String,
    /// Main-line SAN, space separated.
    pub moves: String,
    /// Full PGN movetext tree (mainline + variations + comments + NAGs) as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movetext: Option<String>,
    pub ply_count: i64,
    pub time_control: Option<String>,
    pub other: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub added_at: String,
}

impl Game {
    /// The main line.
    pub fn sans(&self) -> Vec<String> {
        self.moves.split_whitespace().map(str::to_owned).collect()
    }

    /// A game with no variant tag is standard chess.
    pub fn variant_name(&self) -> &str {
        self.variant.as_deref().unwrap_or("standard")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    pub games: Vec<Game>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalRow {
    pub ply: i64,
    pub depth: u32,
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: i64,
    pub game_id: i64,
    pub ply: i64,
    #[serde(default)]
    pub path: Option<String>,
    pub comment: Option<String>,
    pub nag: Option<i64>,
    pub shapes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRow {
    pub name: String,
    pub elo: Option<i32>,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub name: String,
    pub games: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stats {
    pub games: i64,
    pub white_wins: i64,
    pub draws: i64,
    pub black_wins: i64,
    pub unfinished: i64,
    pub players: i64,
    pub events: i64,
    pub collections: i64,
    pub puzzles: i64,
    pub top_players: Vec<PlayerRow>,
    pub top_events: Vec<EventRow>,
}

/// `GET /api/games`: the filters, order and page of the game list.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GameQuery {
    pub white: Option<String>,
    pub black: Option<String>,
    pub result: Option<String>,
    pub event: Option<String>,
    pub player: Option<String>,
    pub collection_id: Option<i64>,
    /// Inclusive lower bound on the PGN date (`YYYY.MM.DD`).
    pub date_from: Option<String>,
    /// Inclusive upper bound on the PGN date (`YYYY.MM.DD`).
    pub date_to: Option<String>,
    /// Keep games where either side's Elo falls inside this range.
    pub elo_min: Option<i32>,
    pub elo_max: Option<i32>,
    /// Variant name; `standard` also matches games with no variant tag.
    pub variant: Option<String>,
    /// `newest` (default), `oldest`, `date`, `white`, `black`, `length` (longest first).
    pub sort: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// `GET /api/positions`: the games that reached a position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionQuery {
    pub fen: String,
    #[serde(default)]
    pub partial: bool,
    #[serde(default)]
    pub variant: Option<String>,
}

/// `GET /api/openings`: the moves played from a position, from the stored
/// games or, with `source` `lichess` or `masters`, from Lichess's explorer.
/// `GET /api/tablebase` reads its `fen` and `variant`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningQuery {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Continuation {
    pub uci: String,
    pub san: String,
    pub games: i64,
    pub white: i64,
    pub draw: i64,
    pub black: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Explorer {
    pub eco: Option<String>,
    pub name: Option<String>,
    pub continuations: Vec<Continuation>,
}

/// `GET /api/profile`: a player's record across the database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub games: i64,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub unfinished: i64,
    pub score_pct: f32,
}

/// `GET /api/profile`: whose record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileQuery {
    pub player: String,
}

/// One database file the app can switch to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseInfo {
    pub name: String,
    pub path: String,
    pub current: bool,
}

/// Editable PGN tags. Only the fields present are written.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameTags {
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub round: Option<String>,
    #[serde(default)]
    pub white: Option<String>,
    #[serde(default)]
    pub black: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub white_elo: Option<i32>,
    #[serde(default)]
    pub black_elo: Option<i32>,
    #[serde(default)]
    pub time_control: Option<String>,
}

/// PGN text: games to import (`POST /api/games`, a repertoire's import) or a
/// game's whole move tree (`PUT /api/games/{id}/tree`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PgnText {
    pub pgn: String,
}

/// What `POST /api/games` stored: the new games' ids, how many games it
/// skipped because they could not be replayed, and why the first few were.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GamesImported {
    pub imported: Vec<i64>,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// `POST /api/import/{lichess|chesscom}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlineImport {
    pub username: String,
    #[serde(default)]
    pub max: Option<u32>,
    #[serde(default)]
    pub months: Option<u32>,
}

/// What an import from a website did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlineImported {
    pub imported: usize,
    pub skipped: usize,
}

/// A node of a game's move tree, by its path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreePath {
    pub path: String,
}

/// `POST /api/games/{id}/tree/add`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddTreeMove {
    pub parent: String,
    pub san: String,
    #[serde(default)]
    pub clock: Option<String>,
}

/// The game after `POST /api/games/{id}/tree/add`, and the path of the move.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeMoveAdded {
    pub game: Game,
    pub path: String,
}

/// `POST /api/games/{id}/moves/truncate`: keep the main line up to `ply`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TruncateMoves {
    pub ply: usize,
}

/// An annotation on the game named in the path; a `game_id` in the body, as
/// older clients sent, is ignored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAnnotation {
    pub ply: i64,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub nag: Option<i64>,
    #[serde(default)]
    pub shapes: Option<String>,
}

/// A collection's or a database's name, to create, rename or switch to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
}
