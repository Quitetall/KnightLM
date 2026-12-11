//! Tournaments between AI players and the leaderboard they feed.
//!
//! A tournament's schedule and the ratings are rbc-ai's types, which carry the
//! scheduling and rating rules; what the frontend reads of them is declared
//! here, and the server's tests read its real answers into these types.

use serde::{Deserialize, Serialize};

use crate::Outcome;

/// `POST /api/ai/tournaments`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTournament {
    pub name: String,
    /// `swiss`, `knockout` or `double-round-robin`.
    pub format: String,
    #[serde(default)]
    pub rounds: Option<u32>,
    #[serde(default)]
    pub competitors: Vec<String>,
    #[serde(default)]
    pub concurrency: Option<u32>,
}

/// One projected standing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandingRow {
    pub competitor: String,
    pub points: f64,
    pub played: i64,
    pub wins: i64,
    pub buchholz: f64,
    pub sonneborn_berger: f64,
}

/// A tournament as `GET /api/ai/tournaments` lists it.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentRow {
    pub id: String,
    pub name: String,
    pub status: String,
}

/// `GET /api/ai/tournaments/{id}`: the schedule and the standings.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentDetail {
    pub tournament: ScheduledTournament,
    pub standings: Vec<StandingRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScheduledTournament {
    pub schedule: TournamentSchedule,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentSchedule {
    pub rounds: Vec<TournamentRound>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentRound {
    pub games: Vec<TournamentGame>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentGame {
    pub white: String,
    pub black: String,
    /// `None` until the game is over.
    pub outcome: Option<Outcome>,
}

/// A game a tournament step started.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartedGame {
    pub white: String,
    pub black: String,
    pub match_id: String,
}

/// What a tournament's `step`, `pause` or `resume` did.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentStep {
    pub status: String,
    pub started: Vec<StartedGame>,
    pub advanced: u64,
    pub completed: u64,
    pub errors: Vec<String>,
}

/// One leaderboard row (`GET /api/ai/ratings`).
#[derive(Debug, Clone, Deserialize)]
pub struct LeaderboardRow {
    pub competitor: String,
    pub rating: f64,
    pub deviation: f64,
    /// `rating - 2*RD`, the rank a leaderboard sorts and shows.
    pub conservative: f64,
    pub games: i64,
}

/// Usage per model (`GET /api/ai/metrics`).
#[derive(Debug, Clone, Deserialize)]
pub struct ModelMetrics {
    pub model: String,
    pub turns: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    /// `None` when the model has not played.
    #[serde(default)]
    pub legal_rate: Option<f64>,
}
