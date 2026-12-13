//! Assistant API client: sessions, turns, sends, context compilation,
//! approvals, matches and tournaments, all in rbc-wire's types.

use crate::api::{delete, get, get_with, post, post_empty, put};

pub use rbc_wire::{
    AiMatch, LeaderboardRow, MatchView, ModelMetrics, Outcome, TournamentDetail, TournamentRow,
    TournamentStep,
};
use rbc_wire::{
    AiSession, AiTurn, AiTurnReplayed, AiTurnSent, ApprovalQueue, ApprovalRequest,
    ApprovalResolved, Cancelled, ContextSummary, CreateAiSession, CreateMatch, CreateTournament,
    MatchChat, MatchChatReply, MatchConfig, ModelMoveOptions, ModelMoveReply, PermissionScope,
    PlayMove, RenameAiSession, Resign, SendAiTurn, SessionMode, SetAiTarget, SetPermissions, Side,
    TakenBack, WatchPaused, WatchReset, WatchRun, WatchStepped,
};

pub async fn list_ai_sessions() -> Result<Vec<AiSession>, String> {
    get("/api/ai/sessions").json().await
}

pub async fn create_ai_session(title: &str, mode: SessionMode) -> Result<AiSession, String> {
    let body = CreateAiSession {
        title: title.into(),
        mode,
    };
    post("/api/ai/sessions", &body).json().await
}

pub async fn get_ai_session(id: &str) -> Result<AiSession, String> {
    get(&format!("/api/ai/sessions/{id}")).json().await
}

pub async fn rename_ai_session(id: &str, title: &str) -> Result<AiSession, String> {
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

/// Cap what a session may spend, or with `None` lift its cap.
pub async fn set_ai_budget(id: &str, tokens: Option<i64>) -> Result<AiSession, String> {
    let body = rbc_wire::SetAiBudget { tokens };
    put(&format!("/api/ai/sessions/{id}/budget"), &body)
        .json()
        .await
}

pub async fn list_archived_ai_sessions() -> Result<Vec<AiSession>, String> {
    let query = rbc_wire::AiSessionsQuery { archived: true };
    get_with("/api/ai/sessions", &query).json().await
}

pub async fn restore_ai_session(id: &str) -> Result<AiSession, String> {
    post_empty(&format!("/api/ai/sessions/{id}/restore"))
        .json()
        .await
}

pub async fn set_ai_target(id: &str, board_id: Option<&str>) -> Result<AiSession, String> {
    let body = SetAiTarget {
        board_id: board_id.map(str::to_owned),
    };
    post(&format!("/api/ai/sessions/{id}/target"), &body)
        .json()
        .await
}

pub async fn list_ai_turns(id: &str) -> Result<Vec<AiTurn>, String> {
    get(&format!("/api/ai/sessions/{id}/turns")).json().await
}

pub async fn send_ai_message(
    id: &str,
    message: &str,
    fen: Option<&str>,
    temperature: Option<f32>,
    model: Option<&str>,
) -> Result<AiTurnSent, String> {
    let body = SendAiTurn {
        message: message.into(),
        fen: fen.map(str::to_owned),
        depth: None,
        temperature,
        model: model.map(str::to_owned),
        provider: None,
    };
    send_turn(id, &body).await
}

/// Send one message of a session, as the composer sets it up.
pub async fn send_turn(id: &str, body: &SendAiTurn) -> Result<AiTurnSent, String> {
    // To hundredths: a person who set 0.9 should see 0.9 in the transcript of
    // the call, not what a slider's arithmetic left in the last bits.
    let body = SendAiTurn {
        temperature: body.temperature.map(|t| (t * 100.0).round() / 100.0),
        ..body.clone()
    };
    post(&format!("/api/ai/sessions/{id}/send"), &body)
        .json()
        .await
}

/// The context a message sent now would carry: built for the conversation's
/// board, or for `fen` when it has none.
pub async fn live_context(id: &str, fen: &str) -> Result<ContextSummary, String> {
    let query = rbc_wire::ContextQuery {
        fen: Some(fen.into()),
    };
    get_with(&format!("/api/ai/sessions/{id}/context"), &query)
        .json()
        .await
}

/// Stop the turn running in a session: whether one was running.
pub async fn cancel_ai_turn(id: &str) -> Result<bool, String> {
    let answer: Cancelled = post_empty(&format!("/api/ai/sessions/{id}/cancel"))
        .json()
        .await?;
    Ok(answer.cancelled)
}

/// Give the turn running in a session one more message, read before its next
/// round. Refused once the turn has ended.
pub async fn steer_ai_turn(id: &str, message: &str) -> Result<(), String> {
    let body = rbc_wire::SteerAiTurn {
        message: message.into(),
    };
    post(&format!("/api/ai/sessions/{id}/steer"), &body)
        .done()
        .await
}

/// The event stream of a session. No cursor is given, so the server decides how
/// far back it starts; the view ignores events of turns it already shows.
pub fn stream_url(id: &str) -> String {
    format!("/api/ai/sessions/{id}/stream")
}

/// Rebuild a stored turn's context and compare it with what was sent.
pub async fn replay_ai_turn(id: &str, seq: i64, fen: &str) -> Result<AiTurnReplayed, String> {
    let query = rbc_wire::ContextQuery {
        fen: Some(fen.into()),
    };
    get_with(&format!("/api/ai/sessions/{id}/replay/{seq}"), &query)
        .json()
        .await
}

/// Everything waiting for a person, oldest first.
pub async fn list_approvals() -> Result<Vec<ApprovalRequest>, String> {
    let queue: ApprovalQueue = get("/api/ai/approvals").json().await?;
    Ok(queue.pending)
}

/// The newest `limit` rows of the audit log.
pub async fn audit_log(limit: i64) -> Result<Vec<rbc_wire::AuditEntry>, String> {
    let query = rbc_wire::AuditQuery { limit: Some(limit) };
    get_with("/api/ai/audit", &query).json().await
}

/// Answer a pending approval. The answer carries what the approved write did.
pub async fn resolve_approval(id: &str, approve: bool) -> Result<ApprovalResolved, String> {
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

pub async fn manage_lamu_model(action: rbc_wire::LamuAction, model: &str) -> Result<(), String> {
    post(
        &format!("/api/providers/lamu/{}", action.as_str()),
        &rbc_wire::LamuModel {
            model: model.into(),
        },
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

pub async fn leaderboard() -> Result<Vec<LeaderboardRow>, String> {
    get("/api/ai/ratings").json().await
}

pub async fn metrics() -> Result<Vec<ModelMetrics>, String> {
    get("/api/ai/metrics").json().await
}

pub async fn list_tournaments() -> Result<Vec<TournamentRow>, String> {
    get("/api/ai/tournaments").json().await
}

pub async fn create_tournament(
    name: &str,
    format: &str,
    competitors: &[String],
) -> Result<TournamentRow, String> {
    let body = CreateTournament {
        name: name.into(),
        format: format.into(),
        rounds: None,
        competitors: competitors.to_vec(),
        concurrency: None,
    };
    post("/api/ai/tournaments", &body).json().await
}

/// Post to a tournament sub-route: `step`, `pause` or `resume`.
///
/// Its own path, not the match one: the two nouns have separate routes and
/// reusing the match helper sent these to the wrong endpoint.
pub async fn tournament_action(id: &str, action: &str) -> Result<TournamentStep, String> {
    post_empty(&format!("/api/ai/tournaments/{id}/{action}"))
        .json()
        .await
}

pub async fn tournament_detail(id: &str) -> Result<TournamentDetail, String> {
    get(&format!("/api/ai/tournaments/{id}")).json().await
}

pub async fn tournament_pgn(id: &str) -> Result<String, String> {
    get(&format!("/api/ai/tournaments/{id}/pgn")).text().await
}
