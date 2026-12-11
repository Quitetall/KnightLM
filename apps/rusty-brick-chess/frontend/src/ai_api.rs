//! Assistant API client: sessions, turns, sends and context compilation.
//!
//! The types carry the fields the screens read from `rbc_db::AiSession`,
//! `rbc_db::AiTurn` and the routes in `apps/rusty-brick-chess/src/domain_api/`.

use crate::api::{delete, encode, get, post, post_empty, put};
use serde::Deserialize;
use serde_json::{Value, json};

/// A named assistant conversation (`GET /api/ai/sessions`).
#[derive(Debug, Clone, Deserialize)]
pub struct AiSessionInfo {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub target_board_id: Option<String>,
    #[serde(default)]
    pub permissions_json: String,
}

/// One append-only transcript entry (`GET /api/ai/sessions/{id}/turns`).
#[derive(Debug, Clone, Deserialize)]
pub struct AiTurnInfo {
    pub id: String,
    #[serde(default)]
    pub seq: i64,
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub tool_calls_json: String,
    #[serde(default)]
    pub tool_results_json: String,
    #[serde(default)]
    pub context_json: String,
    #[serde(default)]
    pub context_sha256: String,
    #[serde(default)]
    pub tokens_in: i64,
    #[serde(default)]
    pub tokens_out: i64,
    #[serde(default)]
    pub error_json: Option<String>,
}

/// A section of the compiled context (`rbc_context::Section`).
#[derive(Debug, Clone, Deserialize)]
pub struct AiContextSection {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub included: bool,
    #[serde(default)]
    pub truncated: bool,
}

/// `POST /api/ai/sessions/{id}/send`.
///
/// The route answers with `{reply, actions, tools, user_turn,
/// assistant_turn, context}` on success and `{user_turn, assistant_turn,
/// error}` when the provider fails, so both halves are optional here.
#[derive(Debug, Clone, Deserialize)]
pub struct AiSendResponse {
    #[serde(default)]
    pub reply: Option<String>,
    #[serde(default)]
    pub user_turn: Option<AiTurnInfo>,
    #[serde(default)]
    pub assistant_turn: Option<AiTurnInfo>,
    #[serde(default)]
    pub context: Option<AiCompiledContext>,
    #[serde(default)]
    pub error: Option<String>,
}

/// The context a message is sent with: `send` answers with it, and
/// `POST /api/ai/context/compile` previews it.
#[derive(Debug, Clone, Deserialize)]
pub struct AiCompiledContext {
    #[serde(default)]
    pub sections: Vec<AiContextSection>,
    #[serde(default)]
    pub tokens: u32,
    #[serde(default)]
    pub sha256: String,
}

pub async fn list_ai_sessions() -> Result<Vec<AiSessionInfo>, String> {
    get("/api/ai/sessions").json().await
}

pub async fn create_ai_session(title: &str, mode: &str) -> Result<AiSessionInfo, String> {
    post("/api/ai/sessions", &json!({ "title": title, "mode": mode }))
        .json()
        .await
}

pub async fn get_ai_session(id: &str) -> Result<AiSessionInfo, String> {
    get(&format!("/api/ai/sessions/{id}")).json().await
}

pub async fn rename_ai_session(id: &str, title: &str) -> Result<AiSessionInfo, String> {
    post(
        &format!("/api/ai/sessions/{id}/rename"),
        &json!({ "title": title }),
    )
    .json()
    .await
}

pub async fn archive_ai_session(id: &str) -> Result<(), String> {
    delete(&format!("/api/ai/sessions/{id}")).done().await
}

pub async fn set_ai_target(id: &str, board_id: Option<&str>) -> Result<AiSessionInfo, String> {
    post(
        &format!("/api/ai/sessions/{id}/target"),
        &json!({ "board_id": board_id }),
    )
    .json()
    .await
}

pub async fn list_ai_turns(id: &str) -> Result<Vec<AiTurnInfo>, String> {
    get(&format!("/api/ai/sessions/{id}/turns")).json().await
}

pub async fn send_ai_message(
    id: &str,
    message: &str,
    fen: Option<&str>,
    temperature: Option<f32>,
    model: Option<&str>,
) -> Result<AiSendResponse, String> {
    // Round before sending: an f32 0.9 widens to 0.8999999761581421 in JSON,
    // and a person who set 0.9 should see 0.9 in the transcript of the call.
    let body = json!({
        "message": message,
        "fen": fen,
        "temperature": temperature.map(|t| (f64::from(t) * 100.0).round() / 100.0),
        "model": model,
    });
    post(&format!("/api/ai/sessions/{id}/send"), &body)
        .json()
        .await
}

pub async fn compile_context(
    fen: Option<&str>,
    mode: &str,
    side: Option<&str>,
    preset: &str,
) -> Result<AiCompiledContext, String> {
    let body = json!({ "fen": fen, "mode": mode, "side": side, "preset": preset });
    post("/api/ai/context/compile", &body).json().await
}

/// Stop the turn running in a session.
///
/// The server answers `{cancelled: bool}`: cancelling a session with nothing
/// running is a no-op, not an error.
pub async fn cancel_ai_turn(id: &str) -> Result<bool, String> {
    let answer: Value = post_empty(&format!("/api/ai/sessions/{id}/cancel"))
        .json()
        .await?;
    Ok(answer["cancelled"].as_bool().unwrap_or(false))
}

/// The event stream of a session. No cursor is given, so the server decides how
/// far back it starts; the view ignores events of turns it already shows.
pub fn stream_url(id: &str) -> String {
    format!("/api/ai/sessions/{id}/stream")
}

/// Rebuild a stored turn's context and compare it with what was sent.
pub async fn replay_ai_turn(id: &str, seq: i64, fen: &str) -> Result<Value, String> {
    get(&format!(
        "/api/ai/sessions/{id}/replay/{seq}?fen={}",
        encode(fen)
    ))
    .json()
    .await
}

/// One queued approval, as the queue API returns it.
#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub changeset_summary: String,
    #[serde(default)]
    pub changeset: Option<Value>,
}

/// Everything waiting for a person, oldest first.
pub async fn list_approvals() -> Result<Vec<ApprovalInfo>, String> {
    #[derive(Deserialize)]
    struct Queue {
        #[serde(default)]
        pending: Vec<ApprovalInfo>,
    }
    let queue: Queue = get("/api/ai/approvals").json().await?;
    Ok(queue.pending)
}

/// Answer a pending approval. The answer carries what the approved write did.
pub async fn resolve_approval(id: &str, approve: bool) -> Result<Value, String> {
    let path = if approve { "approve" } else { "deny" };
    post_empty(&format!("/api/ai/approvals/{id}/{path}"))
        .json()
        .await
}

/// Replace the scopes this session may take without asking.
pub async fn set_ai_permissions(id: &str, in_app: &[String]) -> Result<(), String> {
    put(
        &format!("/api/ai/sessions/{id}/permissions"),
        &json!({ "in_app": in_app }),
    )
    .done()
    .await
}

// --- matches ---------------------------------------------------------------

/// Recent matches, newest first.
pub async fn list_ai_matches() -> Result<Vec<Value>, String> {
    get("/api/ai/matches").json().await
}

/// One match's live state.
pub async fn get_ai_match(id: &str) -> Result<Value, String> {
    get(&format!("/api/ai/matches/{id}")).json().await
}

pub async fn manage_lamu_model(action: &str, model: &str) -> Result<(), String> {
    post(
        &format!("/api/providers/lamu/{action}"),
        &json!({ "model": model }),
    )
    .done()
    .await
}

/// Create a match from a config.
pub async fn create_ai_match(config: Value) -> Result<Value, String> {
    post("/api/ai/matches", &json!({ "config": config }))
        .json()
        .await
}

/// Post to a match sub-route: `move`, `model-move`, `takeback`, `chat`,
/// `watch/step`, `watch/pause`, `watch/resume`, `watch/reset`.
pub async fn match_action(id: &str, action: &str, body: Value) -> Result<Value, String> {
    post(&format!("/api/ai/matches/{id}/{action}"), &body)
        .json()
        .await
}

// --- leaderboard and tournaments -------------------------------------------

/// One leaderboard row.
#[derive(Debug, Clone, Deserialize)]
pub struct LeaderboardRow {
    pub competitor: String,
    pub rating: f64,
    pub deviation: f64,
    pub conservative: f64,
    pub games: i64,
}

/// Usage per model.
#[derive(Debug, Clone, Deserialize)]
pub struct ModelMetrics {
    pub model: String,
    pub turns: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    #[serde(default)]
    pub legal_rate: Option<f64>,
}

pub async fn leaderboard() -> Result<Vec<LeaderboardRow>, String> {
    get("/api/ai/ratings").json().await
}

pub async fn metrics() -> Result<Vec<ModelMetrics>, String> {
    get("/api/ai/metrics").json().await
}

/// A tournament in the list.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentRow {
    pub id: String,
    pub name: String,
    pub status: String,
}

/// A tournament with its schedule and standings.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentDetail {
    pub tournament: ScheduledTournament,
    pub standings: Vec<TournamentStanding>,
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
    pub outcome: Option<TournamentOutcome>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum TournamentOutcome {
    White,
    Black,
    Draw,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TournamentStanding {
    pub competitor: String,
    pub points: f64,
    pub wins: i64,
    pub buchholz: f64,
}

/// What a `step`, `pause` or `resume` did.
#[derive(Debug, Clone, Deserialize)]
pub struct TournamentStep {
    pub status: String,
    pub started: Vec<serde::de::IgnoredAny>,
    pub advanced: u64,
    pub completed: u64,
    pub errors: Vec<String>,
}

pub async fn list_tournaments() -> Result<Vec<TournamentRow>, String> {
    get("/api/ai/tournaments").json().await
}

pub async fn create_tournament(
    name: &str,
    format: &str,
    competitors: &[String],
) -> Result<TournamentRow, String> {
    post(
        "/api/ai/tournaments",
        &json!({ "name": name, "format": format, "competitors": competitors }),
    )
    .json()
    .await
}

/// Post to a tournament sub-route: `step`, `pause` or `resume`.
///
/// Its own path, not the match one: the two nouns have separate routes and
/// reusing the match helper sent these to the wrong endpoint.
pub async fn tournament_action(id: &str, action: &str) -> Result<TournamentStep, String> {
    post(&format!("/api/ai/tournaments/{id}/{action}"), &json!({}))
        .json()
        .await
}

pub async fn tournament_detail(id: &str) -> Result<TournamentDetail, String> {
    get(&format!("/api/ai/tournaments/{id}")).json().await
}

pub async fn tournament_pgn(id: &str) -> Result<String, String> {
    get(&format!("/api/ai/tournaments/{id}/pgn")).text().await
}
