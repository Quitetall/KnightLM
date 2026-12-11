//! Assistant API client: sessions, turns, sends and context compilation.
//!
//! Sessions, turns, approvals and matches are rbc-wire's types; the others
//! carry the fields the screens read from the routes in
//! `apps/rusty-brick-chess/src/domain_api/`.

use crate::api::{delete, encode, get, post, post_empty, put};
use serde::Deserialize;
use serde_json::{Value, json};

pub use rbc_wire::{
    AiMatch, AiSession as AiSessionInfo, AiTurn as AiTurnInfo, ApprovalRequest as ApprovalInfo,
    MatchView, Outcome as TournamentOutcome,
};
use rbc_wire::{
    ApprovalQueue, Cancelled, CompileContext, CreateAiSession, CreateMatch, MatchChat,
    MatchChatReply, MatchConfig, ModelMoveOptions, ModelMoveReply, PermissionScope, PlayMove,
    RenameAiSession, Resign, SendAiTurn, SessionMode, SetAiTarget, SetPermissions, Side, TakenBack,
    WatchPaused, WatchReset, WatchRun, WatchStepped,
};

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

pub async fn create_ai_session(title: &str, mode: SessionMode) -> Result<AiSessionInfo, String> {
    let body = CreateAiSession {
        title: title.into(),
        mode,
    };
    post("/api/ai/sessions", &body).json().await
}

pub async fn get_ai_session(id: &str) -> Result<AiSessionInfo, String> {
    get(&format!("/api/ai/sessions/{id}")).json().await
}

pub async fn rename_ai_session(id: &str, title: &str) -> Result<AiSessionInfo, String> {
    let body = RenameAiSession {
        title: title.into(),
    };
    post(&format!("/api/ai/sessions/{id}/rename"), &body)
        .json()
        .await
}

pub async fn archive_ai_session(id: &str) -> Result<(), String> {
    delete(&format!("/api/ai/sessions/{id}")).done().await
}

pub async fn set_ai_target(id: &str, board_id: Option<&str>) -> Result<AiSessionInfo, String> {
    let body = SetAiTarget {
        board_id: board_id.map(str::to_owned),
    };
    post(&format!("/api/ai/sessions/{id}/target"), &body)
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
    // To hundredths: a person who set 0.9 should see 0.9 in the transcript of
    // the call, not what a slider's arithmetic left in the last bits.
    let body = SendAiTurn {
        message: message.into(),
        fen: fen.map(str::to_owned),
        depth: None,
        temperature: temperature.map(|t| (t * 100.0).round() / 100.0),
        model: model.map(str::to_owned),
    };
    post(&format!("/api/ai/sessions/{id}/send"), &body)
        .json()
        .await
}

pub async fn compile_context(
    fen: Option<&str>,
    mode: SessionMode,
    side: Option<Side>,
    preset: &str,
) -> Result<AiCompiledContext, String> {
    let body = CompileContext {
        fen: fen.map(str::to_owned),
        history: Vec::new(),
        mode: Some(mode),
        side,
        variant: None,
        preset: Some(preset.into()),
        token_budget: None,
    };
    post("/api/ai/context/compile", &body).json().await
}

/// Stop the turn running in a session: whether one was running.
pub async fn cancel_ai_turn(id: &str) -> Result<bool, String> {
    let answer: Cancelled = post_empty(&format!("/api/ai/sessions/{id}/cancel"))
        .json()
        .await?;
    Ok(answer.cancelled)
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

/// Everything waiting for a person, oldest first.
pub async fn list_approvals() -> Result<Vec<ApprovalInfo>, String> {
    let queue: ApprovalQueue = get("/api/ai/approvals").json().await?;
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
pub async fn set_ai_permissions(id: &str, in_app: &[PermissionScope]) -> Result<(), String> {
    let body = SetPermissions {
        in_app: in_app.to_vec(),
    };
    put(&format!("/api/ai/sessions/{id}/permissions"), &body)
        .done()
        .await
}

// --- matches ---------------------------------------------------------------

/// Recent matches, newest first.
pub async fn list_ai_matches() -> Result<Vec<AiMatch>, String> {
    get("/api/ai/matches").json().await
}

/// One match's live state.
pub async fn get_ai_match(id: &str) -> Result<MatchView, String> {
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
pub async fn create_ai_match(config: &MatchConfig) -> Result<MatchView, String> {
    let body = CreateMatch {
        config: config.clone(),
        session_id: None,
    };
    post("/api/ai/matches", &body).json().await
}

fn match_url(id: &str, route: &str) -> String {
    format!("/api/ai/matches/{id}/{route}")
}

/// Your move, in UCI.
pub async fn play_match_move(id: &str, uci: &str) -> Result<MatchView, String> {
    let body = PlayMove { mv: uci.into() };
    post(&match_url(id, "move"), &body).json().await
}

/// The engine seat's move.
pub async fn engine_match_move(id: &str) -> Result<MatchView, String> {
    post_empty(&match_url(id, "engine-move")).json().await
}

/// The model seat's move, with what its coach said and drew.
pub async fn model_match_move(
    id: &str,
    options: &ModelMoveOptions,
) -> Result<ModelMoveReply, String> {
    post(&match_url(id, "model-move"), options).json().await
}

pub async fn take_back(id: &str) -> Result<TakenBack, String> {
    post_empty(&match_url(id, "takeback")).json().await
}

/// Report the clock: a side out of time loses.
pub async fn tick_match(id: &str) -> Result<MatchView, String> {
    post_empty(&match_url(id, "tick")).json().await
}

pub async fn match_chat(id: &str, body: &MatchChat) -> Result<MatchChatReply, String> {
    post(&match_url(id, "chat"), body).json().await
}

/// What a button of a game in progress asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchAction {
    Resign(Side),
    Draw,
    /// Play this many plies of a watched game.
    Step(u32),
    Pause,
    Resume,
    Reset,
}

/// Do `action` to a match: the match after it, when the route answers with it.
pub async fn match_action(id: &str, action: MatchAction) -> Result<Option<MatchView>, String> {
    Ok(match action {
        MatchAction::Resign(color) => Some(
            post(&match_url(id, "resign"), &Resign { color })
                .json()
                .await?,
        ),
        MatchAction::Draw => Some(post_empty(&match_url(id, "draw")).json().await?),
        MatchAction::Step(plies) => {
            let body = WatchRun { plies: Some(plies) };
            let stepped: WatchStepped = post(&match_url(id, "watch/step"), &body).json().await?;
            Some(stepped.view)
        }
        MatchAction::Pause | MatchAction::Resume => {
            let route = if action == MatchAction::Pause {
                "watch/pause"
            } else {
                "watch/resume"
            };
            let _: WatchPaused = post_empty(&match_url(id, route)).json().await?;
            None
        }
        MatchAction::Reset => {
            let reset: WatchReset = post_empty(&match_url(id, "watch/reset")).json().await?;
            Some(reset.view)
        }
    })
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
