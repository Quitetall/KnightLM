use super::*;

#[derive(Deserialize)]
pub struct CreateAiSession {
    pub title: String,
    #[serde(default = "default_chat_mode")]
    pub mode: String,
    pub home_board_id: Option<String>,
    pub target_board_id: Option<String>,
    #[serde(default = "default_json_object")]
    pub model_json: String,
    #[serde(default = "default_json_object")]
    pub context_spec_json: String,
    #[serde(default = "default_json_object")]
    pub permissions_json: String,
}

fn default_chat_mode() -> String {
    "chat".into()
}

fn default_json_object() -> String {
    "{}".into()
}

pub async fn list_ai_sessions(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_db::AiSession>>, ApiError> {
    Ok(Json(state.db.ai_sessions()?))
}

pub async fn create_ai_session(
    State(state): State<AppState>,
    Json(body): Json<CreateAiSession>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(state.db.create_ai_session(
        &body.title,
        &body.mode,
        body.home_board_id.as_deref(),
        body.target_board_id.as_deref(),
        rbc_db::SessionProfile {
            model_json: &body.model_json,
            context_spec_json: &body.context_spec_json,
            permissions_json: &body.permissions_json,
        },
    )?))
}

pub async fn get_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    state
        .db
        .ai_session(&id)?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
pub struct RenameAiSession {
    pub title: String,
}

pub async fn rename_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RenameAiSession>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(state.db.rename_ai_session(&id, &body.title)?))
}

#[derive(Deserialize)]
pub struct SetAiTarget {
    pub board_id: Option<String>,
}

pub async fn set_ai_target(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetAiTarget>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(
        state
            .db
            .set_ai_session_target(&id, body.board_id.as_deref())?,
    ))
}

pub async fn archive_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.db.archive_ai_session(&id)?;
    Ok(Json(serde_json::json!({"archived": true})))
}

pub async fn list_ai_turns(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<rbc_db::AiTurn>>, ApiError> {
    Ok(Json(state.db.ai_turns(&id)?))
}

#[derive(Deserialize)]
pub struct AppendAiTurn {
    pub role: String,
    #[serde(default)]
    pub content: String,
    pub reasoning: Option<String>,
    #[serde(default = "default_json_array")]
    pub tool_calls_json: String,
    #[serde(default = "default_json_array")]
    pub tool_results_json: String,
    #[serde(default = "default_json_object")]
    pub context_json: String,
    #[serde(default)]
    pub context_sha256: String,
    #[serde(default)]
    pub spec_version: String,
    #[serde(default)]
    pub template_version: String,
    #[serde(default)]
    pub tool_schema_version: String,
    pub engine_fingerprint: Option<String>,
    #[serde(default = "default_json_object")]
    pub model_json: String,
    #[serde(default)]
    pub tokens_in: i64,
    #[serde(default)]
    pub tokens_out: i64,
    #[serde(default)]
    pub latency_ms: i64,
    pub error_json: Option<String>,
}

fn default_json_array() -> String {
    "[]".into()
}

pub async fn append_ai_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AppendAiTurn>,
) -> Result<Json<rbc_db::AiTurn>, ApiError> {
    let input = rbc_db::AiTurnInput {
        role: body.role,
        content: body.content,
        reasoning: body.reasoning,
        tool_calls_json: body.tool_calls_json,
        tool_results_json: body.tool_results_json,
        context_json: body.context_json,
        context_sha256: body.context_sha256,
        spec_version: body.spec_version,
        template_version: body.template_version,
        tool_schema_version: body.tool_schema_version,
        engine_fingerprint: body.engine_fingerprint,
        model_json: body.model_json,
        tokens_in: body.tokens_in,
        tokens_out: body.tokens_out,
        latency_ms: body.latency_ms,
        error_json: body.error_json,
    };
    Ok(Json(state.db.append_ai_turn(&id, &input)?))
}

#[derive(Deserialize)]
pub struct CompileContextBody {
    pub fen: Option<String>,
    #[serde(default)]
    pub history: Vec<String>,
    pub mode: Option<String>,
    pub side: Option<String>,
    pub variant: Option<String>,
    pub preset: Option<String>,
    pub token_budget: Option<u32>,
}

pub async fn compile_context(
    Json(body): Json<CompileContextBody>,
) -> Result<Json<rbc_context::CompiledContext>, ApiError> {
    let mut spec = match body.preset.as_deref().unwrap_or("chat-v1") {
        "play-v1" => rbc_context::ContextSpec::play_v1(),
        "rated-standard-v1" => rbc_context::ContextSpec::rated_standard_v1(),
        "training-v1" => rbc_context::ContextSpec::training_v1(),
        "chat-v1" => rbc_context::ContextSpec::chat_v1(),
        other => return Err(ApiError::BadRequest(format!("unknown preset {other}"))),
    };
    if let Some(budget) = body.token_budget {
        spec.token_budget = budget;
    }
    let mode = match body.mode.as_deref().unwrap_or("chat") {
        "chat" => rbc_context::Mode::Chat,
        "play" => rbc_context::Mode::Play,
        "watch" => rbc_context::Mode::Watch,
        other => return Err(ApiError::BadRequest(format!("unknown mode {other}"))),
    };
    let side = match body.side.as_deref() {
        Some("white") => Some(rbc_context::Side::White),
        Some("black") => Some(rbc_context::Side::Black),
        Some(other) => return Err(ApiError::BadRequest(format!("unknown side {other}"))),
        None => None,
    };
    let input = rbc_context::ContextInput {
        fen: body.fen,
        history: body.history,
        mode,
        side,
        variant: body.variant,
        ..Default::default()
    };
    Ok(Json(rbc_context::compile(&spec, &input)?))
}

#[derive(Deserialize)]
pub struct SendAiTurn {
    pub message: String,
    pub fen: Option<String>,
    pub depth: Option<u32>,
    /// Sampling temperature for this turn. Absent means the session's default.
    pub temperature: Option<f32>,
    /// Model id for this turn. Absent means the session's configured model.
    pub model: Option<String>,
}

pub async fn send_ai_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SendAiTurn>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // The turn runs to its end in its own task. A request whose client goes
    // away (a closed tab, a reload) is dropped by the server; run inline, the
    // model's answer was then never stored and the session showed a question
    // with no reply. Now the answer is stored and shown next time.
    tokio::spawn(run_ai_turn(state, id, body))
        .await
        .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))?
}

/// The one running turn of a session, and the token `POST /cancel` stops it
/// with. Claiming refuses a second turn while one runs (their tokens would
/// overwrite each other, and the first to finish removed the other's); the
/// slot frees itself however the turn ends.
struct TurnSlot {
    registry: TurnRegistry,
    key: String,
}

type TurnRegistry = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<String, rbc_ai::provider::Cancellation>>,
>;

impl TurnSlot {
    fn claim(
        registry: &TurnRegistry,
        key: &str,
        cancel: rbc_ai::provider::Cancellation,
    ) -> Result<Self, ApiError> {
        let mut map = registry.lock().expect("turn registry");
        if map.contains_key(key) {
            return Err(ApiError::Conflict(
                "A reply is already being written in this session. Wait for it, or stop it first."
                    .into(),
            ));
        }
        map.insert(key.to_owned(), cancel);
        Ok(Self {
            registry: registry.clone(),
            key: key.to_owned(),
        })
    }
}

impl Drop for TurnSlot {
    fn drop(&mut self) {
        if let Ok(mut map) = self.registry.lock() {
            map.remove(&self.key);
        }
    }
}

async fn run_ai_turn(
    state: AppState,
    id: String,
    body: SendAiTurn,
) -> Result<Json<serde_json::Value>, ApiError> {
    use rbc_ai::agent::{AgentLoop, TurnContext, TurnPlan};
    use rbc_ai::policy::PermissionProfile;
    use rbc_ai::protocol::{ModelRef, SessionMode};

    // One token per running turn; `POST /cancel` finds it in the registry.
    let cancel = rbc_ai::provider::Cancellation::new();
    let slot = TurnSlot::claim(&state.turn_cancels, &id, cancel.clone())?;
    // Read after the claim, so the budget check sees the newest token count. A
    // turn adds its tokens just after it frees its slot, so one sent right
    // behind it can still miss them.
    let session = state.db.ai_session(&id)?.ok_or(ApiError::NotFound)?;
    // A session can carry its own ceiling. A spent budget refuses the turn with
    // a reason instead of half-running it.
    if !session.has_budget() {
        return Err(ApiError::BadRequest(format!(
            "this session has spent its {} token budget",
            session.token_budget.unwrap_or(0)
        )));
    }
    let settings = crate::api::effective(&state);
    let mut model: ModelRef = serde_json::from_str(&session.model_json)
        .unwrap_or_else(|_| ModelRef::new("openai_compatible", "knightlm"));
    if let Some(id) = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        model.model = id.to_owned();
    }
    let knightlm = model.model == crate::lamu_runtime::KNIGHTLM_MODEL;
    let url = if knightlm {
        model.provider = "local:LAMU".into();
        format!(
            "{}/chat/completions",
            crate::lamu_runtime::ensure_runtime(&state.lamu_child).await?
        )
    } else {
        settings
            .model_url
            .clone()
            .ok_or(ApiError::Unavailable("model URL is not set"))?
    };
    let model_json = serde_json::to_string(&model)?;
    let fen = match body.fen.filter(|value| !value.trim().is_empty()) {
        Some(fen) => fen,
        None => {
            let board_id = session
                .target_board_id
                .as_deref()
                .or(session.home_board_id.as_deref());
            match board_id {
                Some(board_id) => state
                    .db
                    .board(board_id)?
                    .map(|board| board.start_fen)
                    .unwrap_or_else(|| {
                        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into()
                    }),
                None => "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
            }
        }
    };
    let spec = rbc_context::ContextSpec::chat_v1();
    let input = rbc_context::ContextInput {
        fen: Some(fen.clone()),
        evidence: rbc_context::Evidence {
            compare: compare_directory(&state.db),
            ..Default::default()
        },
        ..Default::default()
    };
    let compiled = rbc_context::compile(&spec, &input)?;
    let mut stored_context = compiled.data.clone();
    stored_context["_rbc_packet"] = serde_json::to_value(&compiled)?;
    let stored_context_json = serde_json::to_string(&stored_context)?;

    let user_turn = state.db.append_ai_turn(
        &id,
        &rbc_db::AiTurnInput {
            role: "user".into(),
            content: body.message.clone(),
            context_json: stored_context_json.clone(),
            context_sha256: compiled.sha256.clone(),
            spec_version: format!("{}@{}", compiled.spec_id, compiled.spec_version),
            template_version: "rbc-prompt-v1".into(),
            tool_schema_version: "1".into(),
            model_json: model_json.clone(),
            ..Default::default()
        },
    )?;

    let permissions: PermissionProfile =
        serde_json::from_str(&session.permissions_json).unwrap_or_default();

    let mut plan = TurnPlan::chat(
        id.clone(),
        format!("turn-{}", user_turn.seq),
        model.clone(),
        TurnContext {
            system: compiled.prompt.clone(),
            context_json: serde_json::to_string(&compiled.data).unwrap_or_default(),
            context_sha256: compiled.sha256.clone(),
            spec_version: format!("{}@{}", compiled.spec_id, compiled.spec_version),
            template_version: "rbc-prompt-v1".into(),
            tool_schema_version: "1".into(),
            engine_fingerprint: None,
            tokens_estimate: compiled.tokens,
        },
        body.message.clone(),
    );
    plan.seq = user_turn.seq as u64;
    // Clamp rather than trust: a temperature outside 0..=2 makes some providers
    // answer 400 and others answer nonsense.
    if let Some(temperature) = body.temperature {
        plan.temperature = temperature.clamp(0.0, 2.0);
    }
    plan.mode = match session.mode.as_str() {
        "play" => SessionMode::Play,
        "watch" => SessionMode::Watch,
        _ => SessionMode::Chat,
    };
    plan.permissions = permissions;
    plan.history = history_messages(&state.db, &id, user_turn.seq);

    let db_for_turn = state.db.clone();
    let engine_path = settings.engine_path.clone();
    let plan_for_turn = plan.clone();
    let cancel_for_turn = cancel.clone();
    let outcome =
        tokio::task::spawn_blocking(move || -> Result<rbc_ai::agent::AgentOutcome, String> {
            let config = rbc_ai::provider::ProviderConfig::openai_compatible(
                &url,
                "openai_compatible",
                plan_for_turn.model.model.clone(),
            );
            let provider =
                rbc_ai::provider::OpenAiProvider::new(config).map_err(|error| error.message)?;
            let provider = if knightlm {
                provider.with_direct_answers(96)
            } else {
                provider
            };
            let engine = engine_path.and_then(|path| {
                crate::ai_host::LocalEngine::spawn(&path, Default::default()).ok()
            });
            let engine_ref: Option<&dyn rbc_ai::reads::Engine> = engine
                .as_ref()
                .map(|engine| engine as &dyn rbc_ai::reads::Engine);
            let mut host = crate::ai_host::SessionHost::new(
                &db_for_turn,
                "assistant",
                engine_ref,
                plan_for_turn.session_id.clone(),
                rbc_ai::policy::Origin::InApp,
            );
            // The text-only pilot checkpoint has no tool-calling qualification.
            let registry = if knightlm {
                rbc_ai::tools::ToolRegistry::default()
            } else {
                rbc_ai::tools::ToolRegistry::builtin()
            };
            let cancel = cancel_for_turn;
            // Each event is stored as it happens, so a client watching the
            // stream sees a turn as it runs rather than all at once when it
            // ends. Recording is best effort: a failing write must not lose
            // the answer itself.
            let log = rbc_ai::events::EventLog::new(&db_for_turn);
            let stream = rbc_ai::events::StreamKey::session(plan_for_turn.session_id.clone());
            let outcome = AgentLoop::new(&provider, &registry, &mut host).run(
                &plan_for_turn,
                &cancel,
                &mut |event| {
                    let _ = log.append(&stream, &event);
                },
            );
            Ok(outcome)
        })
        .await
        .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))?;
    // The turn is over, whatever it returned: nothing can cancel it now.
    drop(slot);

    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(message) => {
            let error_json = serde_json::json!({
                "code": "provider_error",
                "message": message,
                "retryable": true,
            })
            .to_string();
            let assistant_turn = state.db.append_ai_turn(
                &id,
                &rbc_db::AiTurnInput {
                    role: "assistant".into(),
                    context_json: stored_context_json.clone(),
                    context_sha256: compiled.sha256.clone(),
                    spec_version: format!("{}@{}", compiled.spec_id, compiled.spec_version),
                    template_version: "rbc-prompt-v1".into(),
                    tool_schema_version: "1".into(),
                    engine_fingerprint: None,
                    model_json: model_json.clone(),
                    error_json: Some(error_json),
                    ..Default::default()
                },
            )?;
            return Ok(Json(serde_json::json!({
                "user_turn": user_turn,
                "assistant_turn": assistant_turn,
                "error": message,
            })));
        }
    };

    // One assistant turn records the whole loop: final text, every tool call
    // and result, the summed usage and any terminal error.
    let calls: Vec<rbc_ai::protocol::ToolCall> = outcome
        .drafts
        .iter()
        .flat_map(|draft| draft.tool_calls.clone())
        .collect();
    let reply = outcome.reply();
    let assistant_turn = state.db.append_ai_turn(
        &id,
        &rbc_db::AiTurnInput {
            role: "assistant".into(),
            content: reply.clone(),
            reasoning: outcome
                .drafts
                .iter()
                .rev()
                .find_map(|draft| draft.reasoning.clone()),
            tool_calls_json: serde_json::to_string(&calls).unwrap_or_else(|_| "[]".into()),
            tool_results_json: serde_json::to_string(&outcome.tool_results)
                .unwrap_or_else(|_| "[]".into()),
            context_json: stored_context_json.clone(),
            context_sha256: compiled.sha256.clone(),
            spec_version: format!("{}@{}", compiled.spec_id, compiled.spec_version),
            template_version: "rbc-prompt-v1".into(),
            tool_schema_version: "1".into(),
            engine_fingerprint: None,
            model_json: model_json.clone(),
            tokens_in: outcome.usage.tokens_in as i64,
            tokens_out: outcome.usage.tokens_out as i64,
            latency_ms: outcome.usage.latency_ms as i64,
            error_json: outcome
                .error
                .as_ref()
                .map(|error| serde_json::to_string(error).unwrap_or_default()),
        },
    )?;
    // What the turn cost counts against the session's own ceiling.
    state.db.add_ai_session_tokens(
        &id,
        (outcome.usage.tokens_in + outcome.usage.tokens_out) as i64,
    )?;

    if reply.trim().is_empty()
        && let Some(error) = &outcome.error
    {
        return Ok(Json(serde_json::json!({
            "user_turn": user_turn,
            "assistant_turn": assistant_turn,
            "error": error.message,
        })));
    }

    Ok(Json(serde_json::json!({
        "reply": reply,
        "actions": [],
        "tools": outcome
            .tool_results
            .iter()
            .map(|result| result.tool.clone())
            .collect::<Vec<_>>(),
        "user_turn": user_turn,
        "assistant_turn": assistant_turn,
        "context": {
            "sha256": compiled.sha256,
            "spec_id": compiled.spec_id,
            "spec_version": compiled.spec_version,
            "tokens": compiled.tokens,
            "sections": compiled.sections,
        },
    })))
}

/// The conversation before a turn, as provider messages.
///
/// Only text is replayed: tool calls and their results live on the stored turn
/// for the transcript, and replaying them here would mean re-sending arguments
/// the model no longer has context for. The window is bounded so a long
/// session cannot grow the prompt without limit.
fn history_messages(
    db: &rbc_db::Db,
    session_id: &str,
    before_seq: i64,
) -> Vec<rbc_ai::provider::ChatMessage> {
    use rbc_ai::provider::ChatMessage;
    const HISTORY_TURNS: usize = 20;
    let Ok(turns) = db.ai_turns(session_id) else {
        return Vec::new();
    };
    let mut messages: Vec<ChatMessage> = turns
        .into_iter()
        .filter(|turn| turn.seq < before_seq && !turn.content.trim().is_empty())
        .filter_map(|turn| match turn.role.as_str() {
            "user" => Some(ChatMessage::user(turn.content)),
            "assistant" => Some(ChatMessage::assistant(turn.content)),
            _ => None,
        })
        .collect();
    if messages.len() > HISTORY_TURNS {
        messages.drain(..messages.len() - HISTORY_TURNS);
    }
    messages
}

#[derive(Deserialize, Default)]
pub struct ReplayPosition {
    pub fen: Option<String>,
}

pub async fn replay_ai_turn(
    State(state): State<AppState>,
    Path((id, seq)): Path<(String, i64)>,
    Query(position): Query<ReplayPosition>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let session = state.db.ai_session(&id)?.ok_or(ApiError::NotFound)?;
    let turn = state
        .db
        .ai_turns(&id)?
        .into_iter()
        .find(|turn| turn.seq == seq)
        .ok_or(ApiError::NotFound)?;
    let board_id = session
        .target_board_id
        .as_deref()
        .or(session.home_board_id.as_deref());
    let fen = if let Some(fen) = position.fen.filter(|fen| !fen.trim().is_empty()) {
        fen
    } else {
        match board_id {
            Some(board_id) => state
                .db
                .board(board_id)?
                .map(|board| board.start_fen)
                .unwrap_or_else(|| {
                    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into()
                }),
            None => "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
        }
    };
    let compiled = rbc_context::compile(
        &rbc_context::ContextSpec::chat_v1(),
        &rbc_context::ContextInput {
            fen: Some(fen),
            ..Default::default()
        },
    )?;
    let mut stored_context: serde_json::Value =
        serde_json::from_str(&turn.context_json).unwrap_or(serde_json::Value::Null);
    if let Some(data) = stored_context.as_object_mut() {
        data.remove("_rbc_packet");
    }
    let diff = rbc_ai::context_diff::diff_contexts(&stored_context, &compiled.data);
    Ok(Json(serde_json::json!({
        "seq": seq,
        "stored_sha256": turn.context_sha256,
        "stored_spec": turn.spec_version,
        "diff": diff,
        "rebuilt_sha256": compiled.sha256,
        "rebuilt_spec": format!("{}@{}", compiled.spec_id, compiled.spec_version),
        "match": turn.context_sha256 == compiled.sha256,
        "tokens": compiled.tokens,
        "sections": compiled.sections,
    })))
}

#[cfg(test)]
mod turn_slot_tests {
    use super::*;

    #[test]
    fn a_session_runs_one_turn_at_a_time_and_its_slot_frees_itself() {
        let registry = TurnRegistry::default();
        let first = rbc_ai::provider::Cancellation::new();
        let slot = TurnSlot::claim(&registry, "s", first.clone()).expect("first turn");
        assert!(matches!(
            TurnSlot::claim(&registry, "s", rbc_ai::provider::Cancellation::new()),
            Err(ApiError::Conflict(_))
        ));
        // Another session is not blocked.
        let other = TurnSlot::claim(&registry, "t", rbc_ai::provider::Cancellation::new());
        assert!(other.is_ok());
        // The registered token is the first turn's, so cancel reaches it.
        registry.lock().unwrap()["s"].cancel();
        assert!(first.is_cancelled());
        drop(slot);
        assert!(!registry.lock().unwrap().contains_key("s"));
        assert!(TurnSlot::claim(&registry, "s", rbc_ai::provider::Cancellation::new()).is_ok());
    }
}
