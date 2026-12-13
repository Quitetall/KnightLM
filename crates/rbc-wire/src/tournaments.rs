//! Tournaments between AI players and the leaderboard they feed.
//!
//! A tournament's schedule and the ratings are rbc-ai's types, which carry the
//! scheduling and rating rules; what the frontend reads of them is declared
//! here, and the server's tests read its real answers into these types.

use serde::{Deserialize, Serialize};

use crate::{Outcome, SeatRef};

/// `POST /api/ai/tournaments`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTournament {
    pub name: String,
    /// `swiss`, `knockout` or `double-round-robin`.
    pub format: String,
    /// Swiss only; absent is `ceil(log2 n) + 2`.
    #[serde(default)]
    pub rounds: Option<u32>,
    /// The model seats that play, strongest seed first.
    #[serde(default)]
    pub competitors: Vec<SeatRef>,
    /// How many games are played at once.
    #[serde(default)]
    pub concurrency: Option<u32>,
    /// The tokens the tournament may spend before it pauses; absent is no cap.
    #[serde(default)]
    pub max_tokens: Option<u64>,
}

/// `PUT /api/ai/tournaments/{id}/budget`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenCap {
    /// The tokens the tournament may spend before it pauses; absent is no cap.
    #[serde(default)]
    pub max_tokens: Option<u64>,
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
    /// `Running` only while the server is playing it, else `Paused` or
    /// `Finished`.
    pub status: String,
}

/// `GET /api/ai/tournaments/{id}`: the schedule, the standings, and the match
/// each game is played in.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentDetail {
    pub tournament: ScheduledTournament,
    pub standings: Vec<StandingRow>,
    /// By round and board, as the schedule lists the games: the game's match
    /// once it has one.
    #[serde(default)]
    pub matches: Vec<Vec<Option<TournamentMatch>>>,
}

/// The match a tournament game is played in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TournamentMatch {
    pub id: String,
    /// How the game ended, once it has.
    pub termination: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScheduledTournament {
    pub status: String,
    pub concurrency: u32,
    pub budget: TournamentBudget,
    pub schedule: TournamentSchedule,
    /// Why the server stopped playing it, when something went wrong.
    #[serde(default)]
    pub last_error: Option<String>,
}

/// A tournament's token cap and what it has spent.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct TournamentBudget {
    pub max_tokens: Option<u64>,
    pub spent_tokens: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentSchedule {
    pub entrants: Vec<TournamentEntrant>,
    pub rounds: Vec<TournamentRound>,
}

/// A competitor, by the id pairings and standings use.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentEntrant {
    pub id: String,
    /// Absent for a tournament stored before seats were kept.
    #[serde(default)]
    pub seat: Option<SeatRef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentRound {
    pub number: u32,
    pub games: Vec<TournamentGame>,
    /// Swiss: who sat this round out, for a point.
    #[serde(default)]
    pub bye: Option<String>,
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
    /// The tournament after the action.
    pub tournament: ScheduledTournament,
}

/// One leaderboard row (`GET /api/ai/ratings`).
#[derive(Debug, Clone, Deserialize)]
pub struct LeaderboardRow {
    pub competitor: String,
    pub rating: f64,
    pub deviation: f64,
    pub volatility: f64,
    /// `rating - 2*RD`, the rank a leaderboard sorts and shows.
    pub conservative: f64,
    pub games: i64,
    /// The rating change of the competitor's last period.
    pub last_change: Option<f64>,
}

/// Usage per model (`GET /api/ai/metrics`): its assistant turns, and its
/// moves in every stored match.
#[derive(Debug, Clone, Deserialize)]
pub struct ModelMetrics {
    pub model: String,
    pub turns: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    /// Turns that ended in an error.
    pub errors: i64,
    pub average_latency_ms: f64,
    /// Time spent on turns, in all.
    pub duration_ms: i64,
    /// Moves played in matches, and how many were legal at the first attempt.
    pub plies: i64,
    pub clean_plies: i64,
    /// `None` when the model has not played.
    #[serde(default)]
    pub legal_rate: Option<f64>,
}
