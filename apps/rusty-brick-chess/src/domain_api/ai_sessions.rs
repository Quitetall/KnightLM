use super::*;
use crate::api::lock;
use rbc_wire::{
    AiSessionsQuery, AiTurnReplayed, AiTurnSent, CompileContext, ContextQuery, ContextSummary,
    CreateAiSession, RenameAiSession, SendAiTurn, SetAiBudget, SetAiTarget, SteerAiTurn,
};

fn default_json_object() -> String {
    "{}".into()
}

pub async fn list_ai_sessions(
    State(state): State<AppState>,
    Query(query): Query<AiSessionsQuery>,
) -> Result<Json<Vec<rbc_db::AiSession>>, ApiError> {
    let sessions = if query.archived {
        state.with_db(|db| db.archived_ai_sessions()).await?
    } else {
        state.with_db(|db| db.ai_sessions()).await?
    };
    Ok(Json(sessions))
}

pub async fn create_ai_session(
    State(state): State<AppState>,
    Json(body): Json<CreateAiSession>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                db.create_ai_session(
                    &body.title,
                    body.mode.as_str(),
                    None,
                    None,
                    rbc_db::SessionProfile::default(),
                )
            })
            .await?,
    ))
}

pub async fn get_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    state
        .with_db(move |db| db.ai_session(&id))
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn rename_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RenameAiSession>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.rename_ai_session(&id, &body.title))
            .await?,
    ))
}

pub async fn set_ai_target(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetAiTarget>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_ai_session_target(&id, body.board_id.as_deref()))
            .await?,
    ))
}

/// `PUT /api/ai/sessions/{id}/budget`: the session's own token ceiling, or
/// none.
pub async fn set_ai_budget(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetAiBudget>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    if body.tokens.is_some_and(|tokens| tokens <= 0) {
        return Err(ApiError::BadRequest(
            "a ceiling is a number of tokens above zero".into(),
        ));
    }
    Ok(Json(
        state
            .with_db(move |db| db.set_ai_session_budget(&id, body.tokens))
            .await?,
    ))
}

pub async fn archive_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.with_db(move |db| db.archive_ai_session(&id)).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST /api/ai/sessions/{id}/delete`: an archived session gone for good,
/// with its turns and event log. The turn slot is held so no turn starts on
/// it meanwhile, and one running refuses the delete.
pub async fn delete_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let cancel = rbc_ai::provider::Cancellation::new();
    let _slot = TurnSlot::claim(&state.turn_cancels, &id, cancel, TURN_RUNNING)?;
    state
        .with_db(move |db| db.delete_archived_ai_session(&id))
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST /api/ai/sessions/{id}/restore`: an archived session back in the list.
pub async fn restore_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    Ok(Json(
        state.with_db(move |db| db.restore_ai_session(&id)).await?,
    ))
}

pub async fn list_ai_turns(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<rbc_db::AiTurn>>, ApiError> {
    Ok(Json(state.with_db(move |db| db.ai_turns(&id)).await?))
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
    Ok(Json(
        state
            .with_db(move |db| db.append_ai_turn(&id, &input))
            .await?,
    ))
}

pub async fn compile_context(
    Json(body): Json<CompileContext>,
) -> Result<Json<rbc_context::CompiledContext>, ApiError> {
    let name = body.preset.as_deref().unwrap_or("chat-v1");
    let mut spec = rbc_context::ContextSpec::preset(name)
        .ok_or_else(|| ApiError::BadRequest(format!("unknown preset {name}")))?;
    if let Some(budget) = body.token_budget {
        spec.token_budget = budget;
    }
    let input = rbc_context::ContextInput {
        fen: body.fen,
        history: body.history,
        mode: match body.mode.unwrap_or_default() {
            rbc_wire::SessionMode::Chat => rbc_context::Mode::Chat,
            rbc_wire::SessionMode::Play => rbc_context::Mode::Play,
            rbc_wire::SessionMode::Watch => rbc_context::Mode::Watch,
        },
        side: body.side.map(|side| match side {
            rbc_wire::Side::White => rbc_context::Side::White,
            rbc_wire::Side::Black => rbc_context::Side::Black,
        }),
        variant: body.variant,
        ..Default::default()
    };
    Ok(Json(rbc_context::compile(&spec, &input)?))
}

pub async fn send_ai_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SendAiTurn>,
) -> Result<Json<AiTurnSent>, ApiError> {
    // The turn runs to its end in its own task. A request whose client goes
    // away (a closed tab, a reload) is dropped by the server; run inline, the
    // model's answer was then never stored and the session showed a question
    // with no reply. Now the answer is stored and shown next time.
    tokio::spawn(run_ai_turn(state, id, body)).await?
}

/// The one running turn of a session, or model call of a match, and what
/// reaches it from other requests: the token `POST /cancel` or `/stop` stops
/// it with, the queue `POST /steer` adds to. Claiming refuses a second one
/// while one runs (their tokens would overwrite each other, and the first to
/// finish removed the other's) with `busy`; the slot frees itself however the
/// call ends.
pub(super) struct TurnSlot<T> {
    registry: Registry<T>,
    key: String,
}

pub(super) type Registry<T> =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, T>>>;
#[cfg(test)]
type TurnRegistry = Registry<rbc_ai::provider::Cancellation>;

const TURN_RUNNING: &str =
    "A reply is already being written in this session. Wait for it, or stop it first.";

impl<T> TurnSlot<T> {
    pub(super) fn claim(
        registry: &Registry<T>,
        key: &str,
        value: T,
        busy: &str,
    ) -> Result<Self, ApiError> {
        let mut map = lock(registry);
        if map.contains_key(key) {
            return Err(ApiError::Conflict(busy.into()));
        }
        map.insert(key.to_owned(), value);
        Ok(Self {
            registry: registry.clone(),
            key: key.to_owned(),
        })
    }
}

impl<T> Drop for TurnSlot<T> {
    fn drop(&mut self) {
        // The map holds plain data, so a poisoned lock still frees the slot;
        // otherwise the session would refuse every later turn.
        lock(&self.registry).remove(&self.key);
    }
}

async fn run_ai_turn(
    state: AppState,
    id: String,
    body: SendAiTurn,
) -> Result<Json<AiTurnSent>, ApiError> {
    use rbc_ai::agent::{AgentLoop, TurnContext, TurnPlan};
    use rbc_ai::policy::PermissionProfile;
    use rbc_ai::protocol::{ModelRef, SessionMode};

    // One token per running turn; `POST /cancel` finds it in the registry. The
    // slot is held until the turn is stored, so the budget check of a send
    // right behind it sees this turn's tokens.
    let cancel = rbc_ai::provider::Cancellation::new();
    let _slot = TurnSlot::claim(&state.turn_cancels, &id, cancel.clone(), TURN_RUNNING)?;
    let steering = rbc_ai::agent::Steering::default();
    let _steer_slot = TurnSlot::claim(&state.turn_steering, &id, steering.clone(), TURN_RUNNING)?;
    let _open_file = crate::api::hold_off_switches().await;
    let session = {
        let id = id.clone();
        state.with_db(move |db| db.ai_session(&id)).await?
    }
    .ok_or(ApiError::NotFound)?;
    // A session can carry its own ceiling. A spent budget refuses the turn with
    // a reason instead of half-running it.
    if !session.has_budget() {
        return Err(ApiError::Conflict(format!(
            "this conversation has used {} of its {}-token ceiling; raise or clear the ceiling to send more",
            session.tokens_used,
            session.token_budget.unwrap_or(0)
        )));
    }
    let settings = crate::api::effective(&state).await?;
    // Sessions store "{}" for their model, which reads as this default.
    let mut model: ModelRef = serde_json::from_str(&session.model_json)
        .unwrap_or_else(|_| ModelRef::new("openai_compatible", "knightlm"));
    let picked = |field: &Option<String>| {
        field
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    if let Some(provider) = picked(&body.provider) {
        // A provider's models are its own: the session's default id means
        // nothing to it.
        if picked(&body.model).is_none() {
            return Err(ApiError::BadRequest(
                "pick one of this provider's models".into(),
            ));
        }
        model.provider = provider;
    }
    if let Some(id) = picked(&body.model) {
        model.model = id;
    }
    let knightlm = model.model == rbc_wire::LAMU_KNIGHTLM_MODEL;
    // The key goes no further than the provider's request header: model_json
    // and every stored turn name the provider, never the key.
    let (url, key) = if knightlm {
        // Picking the KnightLM model id routes an Assistant session to LAMU,
        // whatever provider it had.
        model.provider = rbc_wire::LAMU_PROVIDER.into();
        let base = crate::lamu_runtime::ensure_runtime(&state.lamu_child)
            .await
            .map_err(crate::lamu_runtime::upstream)?;
        (format!("{base}/chat/completions"), None)
    } else if let Some(target) = registered_seat(&state, &model).await? {
        target
    } else {
        let url = settings
            .model_url
            .clone()
            .ok_or(ApiError::Unavailable("model URL is not set"))?;
        (url, None)
    };
    let model_json = serde_json::to_string(&model)?;
    let compiled = {
        let (session, fen) = (session.clone(), body.fen);
        state
            .with_db(move |db| session_context(db, &session, fen))
            .await?
    };
    let mut stored_context = compiled.data.clone();
    stored_context["_rbc_packet"] = serde_json::to_value(&compiled)?;
    // The replay metadata every stored turn of this send carries.
    let stored = rbc_db::AiTurnInput {
        context_json: serde_json::to_string(&stored_context)?,
        context_sha256: compiled.sha256.clone(),
        spec_version: spec_label(&compiled),
        template_version: rbc_context::PROMPT_TEMPLATE_VERSION.into(),
        tool_schema_version: rbc_ai::tools::TOOL_SCHEMA_VERSION.into(),
        model_json,
        ..Default::default()
    };

    let user_turn = append_turn(
        &state,
        &id,
        rbc_db::AiTurnInput {
            role: "user".into(),
            content: body.message.clone(),
            ..stored.clone()
        },
    )
    .await?;

    let permissions: PermissionProfile =
        serde_json::from_str(&session.permissions_json).unwrap_or_default();

    let mut plan = TurnPlan::chat(
        id.clone(),
        format!("turn-{}", user_turn.seq),
        model.clone(),
        TurnContext {
            system: compiled.prompt.clone(),
            context_sha256: compiled.sha256.clone(),
            spec_version: stored.spec_version.clone(),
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
    plan.mode = SessionMode::parse(&session.mode).unwrap_or_default();
    plan.permissions = permissions;

    let db_for_turn = state.db.clone();
    let mut plan_for_turn = plan;
    let cancel_for_turn = cancel.clone();
    let steering_for_turn = steering.clone();
    let steer_stored = stored.clone();
    let outcome = tokio::task::spawn_blocking(
        move || -> Result<(rbc_ai::agent::AgentOutcome, Vec<rbc_db::AiTurn>), String> {
            // Read with the turn, off the async workers: it loads the transcript.
            plan_for_turn.history =
                history_messages(&db_for_turn, &plan_for_turn.session_id, user_turn.seq);
            let config = rbc_ai::provider::ProviderConfig::openai_compatible(
                &url,
                "openai_compatible",
                plan_for_turn.model.model.clone(),
            );
            let config = match key {
                Some(key) => config.with_api_key(key),
                None => config,
            };
            let provider =
                rbc_ai::provider::OpenAiProvider::new(config).map_err(|error| error.message)?;
            let provider = if knightlm {
                provider.with_direct_answers(96)
            } else {
                provider
            };
            // Started only when a tool analyses, in an engine slot, with the
            // person's engine options: a turn that never asks holds none.
            let engine = crate::ai_host::SlotEngine::new(Ok(settings));
            let mut host = crate::ai_host::SessionHost::new(
                &db_for_turn,
                "assistant",
                Some(&engine),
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
            // ends; streamed text is stored in pieces, not token by token.
            // Recording is best effort: a failing write must not lose the
            // answer itself.
            let log = rbc_ai::events::EventLog::new(&db_for_turn);
            let session_id = plan_for_turn.session_id.clone();
            let store = |event: &rbc_ai::protocol::AiEventPayload| {
                let _ = log.append(&session_id, event);
            };
            // Stored while the lock is held, so events keep their order.
            let held = std::sync::Mutex::new(Deltas::default());
            let hold = || lock(&held);
            // A message the model read is stored when it reads it, so the
            // transcript keeps the order the model saw.
            let mut steered = Vec::new();
            let outcome = std::thread::scope(|scope| {
                // Text held while the provider is quiet (before a tool call,
                // or stalled) is stored when it is due, not at the next event.
                let (stop, stopped) = std::sync::mpsc::channel::<()>();
                let (hold, store) = (&hold, &store);
                scope.spawn(move || {
                    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                        stopped.recv_timeout(Deltas::WAIT / 3)
                    {
                        let mut held = hold();
                        if let Some(event) = held.due(std::time::Instant::now()) {
                            store(&event);
                        }
                    }
                });
                let outcome = AgentLoop::new(&provider, &registry, &mut host)
                    .with_steering(steering_for_turn)
                    .run(&plan_for_turn, &cancel, &mut |event| {
                        if let rbc_ai::protocol::AiEventPayload::Steered { text } = &event
                            && let Ok(turn) = db_for_turn.append_ai_turn(
                                &session_id,
                                &rbc_db::AiTurnInput {
                                    role: "user".into(),
                                    content: text.clone(),
                                    ..steer_stored.clone()
                                },
                            )
                        {
                            steered.push(turn);
                        }
                        let mut held = hold();
                        for event in held.take(event, std::time::Instant::now()) {
                            store(&event);
                        }
                    });
                drop(stop);
                outcome
            });
            if let Some(event) = hold().flush() {
                store(&event);
            }
            Ok((outcome, steered))
        },
    )
    .await
    // A panicking turn is stored like a failed provider call, so the
    // question never stands without a reply. The default hook has printed
    // the panic; its text is not sent.
    .unwrap_or_else(|_| Err("the reply stopped with an internal error".to_owned()));
    // From here a steer is refused. What the turn never read is its next
    // message only when it ended as it should: a person who pressed Stop, or a
    // provider that failed, would only see it stopped or failing again.
    let unread = steering.close();

    let (outcome, steered) = match outcome {
        Ok(outcome) => outcome,
        Err(message) => {
            let error_json = serde_json::json!({
                "code": "provider_error",
                "message": message,
                "retryable": true,
            })
            .to_string();
            let assistant_turn = append_turn(
                &state,
                &id,
                rbc_db::AiTurnInput {
                    role: "assistant".into(),
                    error_json: Some(error_json),
                    ..stored
                },
            )
            .await?;
            return Ok(Json(AiTurnSent {
                user_turn,
                assistant_turn,
                steered: Vec::new(),
                unread: Vec::new(),
                unsent: unread,
                reply: None,
                tools: Vec::new(),
                context: None,
                error: Some(message),
            }));
        }
    };

    let (unread, unsent) = if outcome.error.is_none()
        && outcome.stop_reason != rbc_ai::protocol::StopReason::Cancelled
    {
        (unread, Vec::new())
    } else {
        (Vec::new(), unread)
    };

    // One assistant turn records the whole loop: final text, every tool call
    // and result, the summed usage and any terminal error.
    let calls: Vec<rbc_ai::protocol::ToolCall> = outcome
        .drafts
        .iter()
        .flat_map(|draft| draft.tool_calls.clone())
        .collect();
    let reply = outcome.reply();
    let tokens_in = i64::from(outcome.usage.tokens_in);
    let tokens_out = i64::from(outcome.usage.tokens_out);
    let assistant_turn = append_turn(
        &state,
        &id,
        rbc_db::AiTurnInput {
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
            tokens_in,
            tokens_out,
            latency_ms: outcome.usage.latency_ms as i64,
            error_json: outcome
                .error
                .as_ref()
                .map(|error| serde_json::to_string(error).unwrap_or_default()),
            ..stored
        },
    )
    .await?;
    // What the turn cost counts against the session's own ceiling.
    state
        .with_db(move |db| db.add_ai_session_tokens(&id, tokens_in + tokens_out))
        .await?;

    let tools = outcome
        .tool_results
        .iter()
        .map(|result| result.tool.clone())
        .collect();
    if reply.trim().is_empty()
        && let Some(error) = outcome.error
    {
        return Ok(Json(AiTurnSent {
            user_turn,
            assistant_turn,
            steered,
            unread,
            unsent,
            reply: None,
            tools,
            context: None,
            error: Some(error.message),
        }));
    }

    Ok(Json(AiTurnSent {
        user_turn,
        assistant_turn,
        steered,
        unread,
        unsent,
        reply: Some(reply),
        tools,
        context: Some(summary(compiled)),
        error: None,
    }))
}

/// `POST /api/ai/sessions/{id}/steer`
///
/// Gives the session's running turn one more message, read before its next
/// round. With no turn running, or one past its last round, the answer is 409
/// and the client keeps the text.
pub async fn steer_ai_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SteerAiTurn>,
) -> Result<axum::http::StatusCode, ApiError> {
    let message = body.message.trim();
    if message.is_empty() {
        return Err(ApiError::BadRequest("write a message first".into()));
    }
    let steering = lock(&state.turn_steering).get(&id).cloned();
    match steering {
        Some(steering) if steering.push(message.to_owned()) => Ok(axum::http::StatusCode::ACCEPTED),
        _ => Err(ApiError::Conflict(
            "no reply is being written in this conversation now; send it as a new message".into(),
        )),
    }
}

/// `GET /api/ai/audit?limit=`: the newest audit rows, 50 unless asked.
pub async fn list_ai_audit(
    State(state): State<AppState>,
    Query(query): Query<rbc_wire::AuditQuery>,
) -> Result<Json<Vec<rbc_wire::AuditEntry>>, ApiError> {
    let limit = query.limit.unwrap_or(50);
    Ok(Json(state.with_db(move |db| db.audit_log(limit)).await?))
}

fn summary(compiled: rbc_context::CompiledContext) -> ContextSummary {
    ContextSummary {
        sha256: compiled.sha256,
        spec_id: compiled.spec_id,
        spec_version: compiled.spec_version,
        tokens: compiled.tokens,
        sections: compiled.sections,
    }
}

async fn append_turn(
    state: &AppState,
    session_id: &str,
    input: rbc_db::AiTurnInput,
) -> Result<rbc_db::AiTurn, ApiError> {
    let session_id = session_id.to_owned();
    state
        .with_db(move |db| db.append_ai_turn(&session_id, &input))
        .await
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

pub async fn replay_ai_turn(
    State(state): State<AppState>,
    Path((id, seq)): Path<(String, i64)>,
    Query(position): Query<ContextQuery>,
) -> Result<Json<AiTurnReplayed>, ApiError> {
    let (turn, compiled) = state
        .with_db(move |db| {
            let Some(session) = db.ai_session(&id)? else {
                return Ok(None);
            };
            let Some(turn) = db.ai_turns(&id)?.into_iter().find(|turn| turn.seq == seq) else {
                return Ok(None);
            };
            let compiled = if turn.spec_version == LEGACY_CHAT_SPEC {
                legacy_context(db, &session, position.fen)?
            } else {
                session_context(db, &session, position.fen)?
            };
            Ok(Some((turn, compiled)))
        })
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut stored_context: serde_json::Value =
        serde_json::from_str(&turn.context_json).unwrap_or(serde_json::Value::Null);
    if let Some(data) = stored_context.as_object_mut() {
        data.remove("_rbc_packet");
    }
    Ok(Json(AiTurnReplayed {
        seq,
        diff: rbc_context::diff_contexts(&stored_context, &compiled.data),
        matches: turn.context_sha256 == compiled.sha256,
        stored_sha256: turn.context_sha256,
        stored_spec: turn.spec_version,
        rebuilt_spec: spec_label(&compiled),
        rebuilt_sha256: compiled.sha256,
        tokens: compiled.tokens,
        sections: compiled.sections,
    }))
}

/// `GET /api/ai/sessions/{id}/context?fen=`: the context a message sent now
/// would carry. It is built by the call a send uses, so the inspector's Live
/// view hashes the same as what was sent until something it reads changes.
pub async fn live_ai_context(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(position): Query<ContextQuery>,
) -> Result<Json<ContextSummary>, ApiError> {
    let compiled = state
        .with_db(move |db| match db.ai_session(&id)? {
            Some(session) => session_context(db, &session, position.fen).map(Some),
            None => Ok(None),
        })
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(summary(compiled)))
}

/// The spec every turn was sent with before turns read their board. Such a
/// turn is rebuilt by [`legacy_context`], so its hash still matches.
const LEGACY_CHAT_SPEC: &str = "chat-v1@1";

/// Boards beside the target that a context lists. A workspace can hold many,
/// and each costs a line of the prompt.
const MAX_SIBLINGS: usize = 20;

/// The context a turn is sent with; Live and Replay rebuild it with the same
/// call. A conversation with a board reads that board as it is stored: its
/// moves, its revision and the boards beside it, so a write can name it and a
/// question about "this game" sees the game. One without a board reads the
/// position the person has on screen, `fen`.
fn session_context(
    db: &rbc_db::Db,
    session: &rbc_db::AiSession,
    fen: Option<String>,
) -> anyhow::Result<rbc_context::CompiledContext> {
    let mut input = rbc_context::ContextInput::default();
    input.evidence.compare = compare_directory(db);
    let board_id = session
        .target_board_id
        .as_deref()
        .or(session.home_board_id.as_deref());
    match board_id.map(|id| db.board(id)).transpose()?.flatten() {
        Some(board) => {
            let start = start_of(&board);
            if start != knightlm_core::state::START_FEN || board.variant != "standard" {
                input.start_fen = Some(start.to_owned());
                input.variant = Some(board.variant.clone());
            }
            input.history = rbc_ai::board::BoardContent::parse(&board.content_json)
                .unwrap_or_default()
                .moves;
            input.evidence.siblings = siblings(db, &board);
            let locked = board.mutability == "locked" || board.lifecycle == "published";
            input.board = Some(rbc_context::TargetBoard {
                id: board.id,
                title: board.title,
                revision: board.revision,
                mutability: if locked { "locked" } else { "mutable" }.to_owned(),
            });
        }
        None => {
            let fen = fen.filter(|fen| !fen.trim().is_empty());
            input.fen = Some(fen.unwrap_or_else(|| knightlm_core::state::START_FEN.to_owned()));
        }
    }
    rbc_context::compile(&rbc_context::ContextSpec::chat_v2(), &input)
}

/// Where a board starts; a board stored without a start begins at the
/// standard position.
fn start_of(board: &rbc_db::Board) -> &str {
    if board.start_fen.trim().is_empty() {
        knightlm_core::state::START_FEN
    } else {
        &board.start_fen
    }
}

/// The other boards in `board`'s workspace or chapter, each at the position
/// it has reached.
fn siblings(db: &rbc_db::Db, board: &rbc_db::Board) -> Vec<rbc_context::BoardSummary> {
    db.boards(&board.parent_kind, &board.parent_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|other| other.id != board.id)
        .take(MAX_SIBLINGS)
        .map(|other| {
            let content =
                rbc_ai::board::BoardContent::parse(&other.content_json).unwrap_or_default();
            let start = start_of(&other);
            rbc_context::BoardSummary {
                fen: content.fen(start).unwrap_or_else(|_| start.to_owned()),
                ply: Some(content.moves.len() as u32),
                id: other.id,
                title: other.title,
                note: None,
            }
        })
        .collect()
}

/// The context of a turn sent under [`LEGACY_CHAT_SPEC`]: the position sent,
/// else the start of the session's board, and the compare directory, which
/// that spec leaves out.
fn legacy_context(
    db: &rbc_db::Db,
    session: &rbc_db::AiSession,
    sent: Option<String>,
) -> anyhow::Result<rbc_context::CompiledContext> {
    let fen = match sent.filter(|fen| !fen.trim().is_empty()) {
        Some(fen) => fen,
        None => {
            let board_id = session
                .target_board_id
                .as_deref()
                .or(session.home_board_id.as_deref());
            let start = match board_id {
                Some(id) => db.board(id)?.map(|board| board.start_fen),
                None => None,
            };
            start.unwrap_or_else(|| knightlm_core::state::START_FEN.to_owned())
        }
    };
    let input = rbc_context::ContextInput {
        fen: Some(fen),
        evidence: rbc_context::Evidence {
            compare: compare_directory(db),
            ..Default::default()
        },
        ..Default::default()
    };
    rbc_context::compile(&rbc_context::ContextSpec::chat_v1(), &input)
}

fn spec_label(compiled: &rbc_context::CompiledContext) -> String {
    format!("{}@{}", compiled.spec_id, compiled.spec_version)
}

/// Streamed text not yet stored. Adjacent deltas of one kind are stored as
/// one event, once it holds 512 bytes or 150 ms of text, or when anything
/// else happens (the turn's flusher stores text that is due when no event
/// comes): each stored event is a committed write, and a model streams
/// a token at a time.
#[derive(Default)]
struct Deltas {
    text: String,
    reasoning: bool,
    since: Option<std::time::Instant>,
}

impl Deltas {
    const BYTES: usize = 512;
    const WAIT: std::time::Duration = std::time::Duration::from_millis(150);

    /// Take `event` in, and give back what is to be stored now, in order.
    fn take(
        &mut self,
        event: rbc_ai::protocol::AiEventPayload,
        now: std::time::Instant,
    ) -> Vec<rbc_ai::protocol::AiEventPayload> {
        use rbc_ai::protocol::AiEventPayload;
        let (text, reasoning) = match event {
            AiEventPayload::ContentDelta { text } => (text, false),
            AiEventPayload::ReasoningDelta { text } => (text, true),
            other => return self.flush().into_iter().chain([other]).collect(),
        };
        let mut out = Vec::new();
        if reasoning != self.reasoning {
            out.extend(self.flush());
            self.reasoning = reasoning;
        }
        let since = *self.since.get_or_insert(now);
        self.text.push_str(&text);
        if self.text.len() >= Self::BYTES || now.duration_since(since) >= Self::WAIT {
            out.extend(self.flush());
        }
        out
    }

    /// The text held, as one event, once it has waited long enough.
    fn due(&mut self, now: std::time::Instant) -> Option<rbc_ai::protocol::AiEventPayload> {
        let since = self.since?;
        if now.duration_since(since) < Self::WAIT {
            return None;
        }
        self.flush()
    }

    /// The text held, as one event.
    fn flush(&mut self) -> Option<rbc_ai::protocol::AiEventPayload> {
        use rbc_ai::protocol::AiEventPayload;
        self.since = None;
        if self.text.is_empty() {
            return None;
        }
        let text = std::mem::take(&mut self.text);
        Some(if self.reasoning {
            AiEventPayload::ReasoningDelta { text }
        } else {
            AiEventPayload::ContentDelta { text }
        })
    }
}

#[cfg(test)]
mod delta_tests {
    use super::Deltas;
    use rbc_ai::protocol::AiEventPayload::{self, ContentDelta, ReasoningDelta, TurnDone};
    use std::time::Instant;

    fn content(text: &str) -> AiEventPayload {
        ContentDelta { text: text.into() }
    }

    fn reasoning(text: &str) -> AiEventPayload {
        ReasoningDelta { text: text.into() }
    }

    #[test]
    fn adjacent_deltas_of_a_kind_are_stored_as_one_and_order_is_kept() {
        let now = Instant::now();
        let mut deltas = Deltas::default();
        assert!(deltas.take(reasoning("pla"), now).is_empty());
        assert!(deltas.take(reasoning("n"), now).is_empty());
        assert_eq!(deltas.take(content("e4"), now), [reasoning("plan")]);
        assert!(deltas.take(content("!"), now).is_empty());
        let done = TurnDone {
            turn_id: "t".into(),
            stop_reason: rbc_ai::protocol::StopReason::EndTurn,
        };
        assert_eq!(deltas.take(done.clone(), now), [content("e4!"), done]);
        assert_eq!(deltas.flush(), None);
    }

    #[test]
    fn text_is_stored_once_it_is_long_or_old() {
        let now = Instant::now();
        let mut deltas = Deltas::default();
        let long = "x".repeat(Deltas::BYTES);
        assert_eq!(deltas.take(content(&long), now), [content(&long)]);
        assert!(deltas.take(content("a"), now).is_empty());
        let later = now + Deltas::WAIT;
        assert_eq!(deltas.take(content("b"), later), [content("ab")]);
        assert!(deltas.take(content("c"), later).is_empty());
        assert_eq!(deltas.flush(), Some(content("c")));
    }

    #[test]
    fn held_text_is_due_once_it_is_old_without_another_event() {
        let now = Instant::now();
        let mut deltas = Deltas::default();
        assert_eq!(deltas.due(now), None);
        assert!(deltas.take(content("one chunk"), now).is_empty());
        assert_eq!(deltas.due(now + Deltas::WAIT / 2), None);
        assert_eq!(deltas.due(now + Deltas::WAIT), Some(content("one chunk")));
        assert_eq!(deltas.due(now + Deltas::WAIT * 2), None);
    }
}

#[cfg(test)]
mod turn_slot_tests {
    use super::*;

    #[test]
    fn a_session_runs_one_turn_at_a_time_and_its_slot_frees_itself() {
        let registry = TurnRegistry::default();
        let first = rbc_ai::provider::Cancellation::new();
        let slot =
            TurnSlot::claim(&registry, "s", first.clone(), TURN_RUNNING).expect("first turn");
        assert!(matches!(
            TurnSlot::claim(
                &registry,
                "s",
                rbc_ai::provider::Cancellation::new(),
                TURN_RUNNING
            ),
            Err(ApiError::Conflict(_))
        ));
        // Another session is not blocked.
        let other = TurnSlot::claim(
            &registry,
            "t",
            rbc_ai::provider::Cancellation::new(),
            TURN_RUNNING,
        );
        assert!(other.is_ok());
        // The registered token is the first turn's, so cancel reaches it.
        registry.lock().unwrap()["s"].cancel();
        assert!(first.is_cancelled());
        drop(slot);
        assert!(!registry.lock().unwrap().contains_key("s"));
        assert!(
            TurnSlot::claim(
                &registry,
                "s",
                rbc_ai::provider::Cancellation::new(),
                TURN_RUNNING
            )
            .is_ok()
        );
    }

    #[test]
    fn a_turn_that_panicked_holding_the_registry_does_not_block_the_session() {
        let registry = TurnRegistry::default();
        let held = registry.clone();
        let _ = std::thread::spawn(move || {
            let _guard = held.lock();
            panic!("a turn panics while it holds the registry");
        })
        .join();
        assert!(registry.is_poisoned());
        let slot = TurnSlot::claim(
            &registry,
            "s",
            rbc_ai::provider::Cancellation::new(),
            TURN_RUNNING,
        )
        .expect("claimed despite the poison");
        drop(slot);
        let map = lock(&registry);
        assert!(!map.contains_key("s"), "the slot was freed");
    }
}
