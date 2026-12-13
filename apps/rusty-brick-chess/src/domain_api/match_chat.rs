use super::*;
use rbc_wire::{
    ChatEntry, CoachTools, MatchChatReply, ModelMoveOptions, ModelMoveReply, RolledChat, TakenBack,
};

fn to_lines(entries: &[ChatEntry]) -> Vec<rbc_ai::model_turn::ChatLine> {
    use rbc_ai::model_turn::ChatRole;
    entries
        .iter()
        .map(|entry| {
            let text: String = entry
                .text
                .chars()
                .take(rbc_ai::model_turn::MAX_MESSAGE_CHARS)
                .collect();
            let role = if entry.role == "assistant" {
                ChatRole::Assistant
            } else {
                ChatRole::User
            };
            rbc_ai::model_turn::ChatLine::new(role, &text)
        })
        .collect()
}

/// Fold a chat into the rolling summary plus the recent messages, the shape a
/// coach turn reads.
fn rolled(
    summary: Option<&str>,
    entries: &[ChatEntry],
) -> (Option<String>, Vec<rbc_ai::model_turn::ChatLine>) {
    let summary: Option<String> = summary.map(|text| {
        text.chars()
            .take(rbc_ai::model_turn::MAX_SUMMARY_CHARS)
            .collect()
    });
    rbc_ai::model_turn::roll_chat(summary.as_deref(), &to_lines(entries))
}

fn rolled_chat(summary: Option<String>, recent: &[rbc_ai::model_turn::ChatLine]) -> RolledChat {
    RolledChat {
        summary,
        recent: recent
            .iter()
            .map(|line| ChatEntry {
                role: line.role.as_str().to_owned(),
                text: line.text.clone(),
            })
            .collect(),
    }
}

/// The endpoint and key of a seat that names a registered provider
/// (`provider:<id>`), or `None` for every other kind of seat. The key is read
/// from its reference here and goes no further than the provider's header.
pub(super) async fn registered_seat(
    state: &AppState,
    seat: &rbc_ai::protocol::ModelRef,
) -> Result<Option<(String, Option<String>)>, ApiError> {
    let Some(id) = seat
        .provider
        .strip_prefix(crate::provider_api::REGISTERED_PREFIX)
    else {
        return Ok(None);
    };
    let id = id.to_owned();
    let row = state
        .with_db(move |db| db.provider(&id))
        .await?
        .ok_or_else(|| ApiError::BadRequest("the seat's provider is not registered".into()))?;
    // A keyring lookup can wait for a person to unlock it.
    let (data_dir, key_ref, base) = (
        state.data_dir.clone(),
        row.key_ref.clone(),
        row.base_url.clone(),
    );
    let key =
        blocking(move || crate::providers::provider_access(&data_dir, key_ref.as_deref(), &base))
            .await?
            .map_err(|refused| ApiError::BadRequest(refused.message))?
            .map(|(value, _)| value);
    let base = row.base_url.trim().trim_end_matches('/');
    Ok(Some((format!("{base}/chat/completions"), key)))
}

/// Whether a seat names a registered provider that is a KnightLM server. Such a seat is
/// answered through the seam contract (`MoveHarness::Served*`); every other seat keeps the
/// generic prompts.
pub(super) async fn is_knightlm_provider(
    state: &AppState,
    seat: &rbc_ai::protocol::ModelRef,
) -> bool {
    // The built-in test bot speaks the same contract (it is not a model).
    if rbc_ai::provider::is_test_bot(&seat.provider) {
        return true;
    }
    let Some(id) = seat
        .provider
        .strip_prefix(crate::provider_api::REGISTERED_PREFIX)
        .map(str::to_owned)
    else {
        return false;
    };
    state
        .with_db(move |db| db.provider(&id))
        .await
        .ok()
        .flatten()
        .is_some_and(|row| row.kind == crate::providers::KNIGHTLM_KIND)
}

/// `POST /api/ai/matches/{id}/model-move`
///
/// Asks the seat a model holds for one move. The move is validated against the
/// real position before the match records it, so a model that answers with
/// something illegal is retried, not trusted.
pub async fn model_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
    options: Option<Json<ModelMoveOptions>>,
) -> Result<Json<ModelMoveReply>, ApiError> {
    // Run to the end in its own task, so Stop reaches the call until the move
    // is saved, even if the client leaves.
    tokio::spawn(run_model_move(
        state,
        id,
        options.map(|Json(options)| options),
    ))
    .await?
}

async fn run_model_move(
    state: AppState,
    id: String,
    options: Option<ModelMoveOptions>,
) -> Result<Json<ModelMoveReply>, ApiError> {
    let call = claim_call(&state, &id)?;
    let settings = crate::api::effective(&state).await?;
    let (row, mut game) = interactive_match(&state, &id).await?;
    let mut policy = play_policy(&game);
    let Some(seat) = rbc_ai::play::model_seat(game.config()) else {
        return Err(ApiError::BadRequest(
            "this match has no model seat".to_string(),
        ));
    };

    let longer =
        options.as_ref().is_some_and(|options| options.thinking) && policy.request_reasoning;
    let lamu = seat.provider == rbc_wire::LAMU_PROVIDER;
    let knightlm = rbc_ai::provider::is_lamu_knightlm(&seat);
    let native_thinking = longer && lamu && !knightlm;
    let sampled = longer && knightlm;
    if lamu {
        policy.request_reasoning = native_thinking;
    }
    let stored = crate::provider_api::stored_seats(&state).await?;
    // Chat on is a coach turn; chat off is the competition (play) harness. A
    // game that forbids chat (rated) is always off.
    let chat_on = options
        .as_ref()
        .and_then(|value| value.chat)
        .or(stored.chat)
        .unwrap_or_else(|| policy.allows(rbc_ai::play::PlayAction::Chat))
        && policy.allows(rbc_ai::play::PlayAction::Chat);
    let chat_requested =
        options.as_ref().is_some_and(|value| value.chat.is_some()) || stored.chat.is_some();
    let registered_play = seat
        .provider
        .starts_with(crate::provider_api::REGISTERED_PREFIX);
    let tools_harness = std::env::var("RBC_TOOLS_HARNESS").is_ok_and(|v| v == "1")
        || chat_requested
        || registered_play;
    // The model that answers: the coach seat on a coach turn, else the player.
    let answering = if chat_on && tools_harness {
        options
            .as_ref()
            .and_then(|value| value.coach.clone())
            .or(stored.coach.clone())
            .map(|coach| rbc_ai::protocol::ModelRef::new(coach.provider, coach.model))
            .unwrap_or_else(|| seat.clone())
    } else {
        seat.clone()
    };
    let (summary, recent) = rolled(
        options.as_ref().and_then(|v| v.summary.as_deref()),
        options.as_ref().map_or(&[][..], |v| &v.history[..]),
    );
    let context = rbc_ai::play::CoachContext { summary, recent };
    let history_in = options
        .as_ref()
        .map(|value| value.history.clone())
        .unwrap_or_default();
    let summary_in = options.as_ref().and_then(|value| value.summary.clone());
    let (url, key) = seat_target(&state, settings.model_url.as_deref(), &answering).await?;
    let served = is_knightlm_provider(&state, &answering).await;
    let cancel = call.cancel.clone();
    let playing = blocking(move || {
        let provider = provider_for(&url, &answering, true, native_thinking, key.as_deref())?;
        let mut harness_report = None;
        let (played, vote) = if sampled {
            let samples = options
                .as_ref()
                .and_then(|value| value.knightlm_samples)
                .unwrap_or(5);
            let temperature = options
                .as_ref()
                .and_then(|value| value.knightlm_temperature)
                .unwrap_or(0.6);
            let (played, vote) = rbc_ai::play::request_sampled_knightlm_move(
                &mut game,
                &*provider,
                &answering,
                &cancel,
                samples,
                temperature,
            )
            .map_err(|error| error.message)?;
            (played, Some(vote))
        } else {
            // The harness follows the chat toggle: coach with chat on, play tools
            // with it off. A seat that never asked for tools (and no env flag)
            // keeps the existing path.
            let harness = if served {
                // A KnightLM server speaks the seam contract, chat on or off.
                if chat_on {
                    rbc_ai::play::MoveHarness::ServedCoach(context)
                } else {
                    rbc_ai::play::MoveHarness::ServedPlay
                }
            } else if !tools_harness {
                rbc_ai::play::MoveHarness::Default
            } else if chat_on {
                rbc_ai::play::MoveHarness::Coach(context)
            } else {
                rbc_ai::play::MoveHarness::Play
            };
            let harnessed = rbc_ai::play::request_move_with_harness(
                &mut game, &*provider, &answering, &policy, &harness, &cancel,
            )
            .map_err(|error| error.message)?;
            let played = harnessed.played.clone();
            if harness != rbc_ai::play::MoveHarness::Default {
                harness_report = Some(harnessed);
            }
            (played, None)
        };
        Ok::<_, String>((game, played, vote, harness_report))
    })
    .await?
    .map_err(|message| stopped_or(&call.cancel, message))?;

    let (mut game, played, vote, harness_report) = playing;
    // Kept on the ply, as a watched game keeps it, and held back until the end.
    let reasoning = if game.config().competitive {
        if let Some(text) = played
            .reasoning
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        {
            game.annotate_ply(played.mv.ply, text);
        }
        played.reasoning.filter(|_| !sealed(&game))
    } else {
        played.reasoning
    };
    save_match_after(&state, &id, &row.state_json, &game).await?;
    // The chat after this turn: the coach's reply joins the history, then it is
    // rolled again so the client can send it back next time.
    let chat = harness_report
        .as_ref()
        .and_then(|report| report.reply.clone())
        .map(|reply| {
            let mut history = history_in.clone();
            history.push(ChatEntry {
                role: "assistant".into(),
                text: reply,
            });
            let (summary, recent) = rolled(summary_in.as_deref(), &history);
            rolled_chat(summary, &recent)
        });
    Ok(Json(ModelMoveReply {
        chat,
        chat_on,
        view: match_payload(&id, &game),
        mv: played.mv,
        reasoning,
        attempts: played.attempts,
        knightlm_vote: vote,
        tools: harness_report.map(|h| CoachTools {
            fallback: h.fallback,
            rejected: h.rejected,
            reply: h.reply,
            marks: h.marks,
            ui: h.ui,
        }),
    }))
}

/// `POST /api/ai/matches/{id}/takeback`
///
/// Allowed in a casual game and refused in a competitive one.
pub async fn takeback_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<TakenBack>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let policy = play_policy(&game);
    if let Some(refusal) = policy.check(rbc_ai::play::PlayAction::Takeback) {
        return Err(ApiError::BadRequest(refusal.message));
    }
    let taken_back = game
        .takeback()
        .ok_or_else(|| ApiError::BadRequest("there is no move to take back".to_string()))?;
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(TakenBack {
        view: match_payload(&id, &game),
        taken_back,
    }))
}

/// `POST /api/ai/matches/{id}/chat`
///
/// Talking about a game is a casual-game thing; a competitive match refuses it
/// before the model is asked anything.
pub async fn chat_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<rbc_wire::MatchChat>,
) -> Result<Json<MatchChatReply>, ApiError> {
    tokio::spawn(run_chat(state, id, body)).await?
}

/// A failed model call's answer: that it stopped, when Stop stopped it.
fn stopped_or(cancel: &rbc_ai::provider::Cancellation, message: String) -> ApiError {
    if cancel.is_cancelled() {
        ApiError::Conflict(rbc_wire::MODEL_CALL_STOPPED.into())
    } else {
        ApiError::BadRequest(message)
    }
}

async fn run_chat(
    state: AppState,
    id: String,
    body: rbc_wire::MatchChat,
) -> Result<Json<MatchChatReply>, ApiError> {
    let call = claim_call(&state, &chat_key(&id))?;
    let settings = crate::api::effective(&state).await?;
    let row = stored_match(&state, &id).await?;
    let game = stored_game(&row)?;
    let policy = play_policy(&game);
    if let Some(refusal) = policy.check(rbc_ai::play::PlayAction::Chat) {
        return Err(ApiError::BadRequest(refusal.message));
    }
    let Some(seat) = rbc_ai::play::model_seat(game.config()) else {
        return Err(ApiError::BadRequest(
            "this match has no model seat".to_string(),
        ));
    };
    let stored = crate::provider_api::stored_seats(&state).await?;
    let seat = body
        .coach
        .clone()
        .or(stored.coach)
        .map(|coach| rbc_ai::protocol::ModelRef::new(coach.provider, coach.model))
        .unwrap_or(seat);
    // A chat goes to the seat's chat endpoint, never KnightLM's move one.
    let (url, key) = match registered_seat(&state, &seat).await? {
        Some(target) => target,
        None => (match_endpoint(settings.model_url.as_deref(), &seat)?, None),
    };
    // The rolling summary and the recent messages go in front of the message, in
    // the same shape a coach turn reads.
    let (summary, recent) = rolled(body.summary.as_deref(), &body.history);
    let context = rbc_ai::model_turn::chat_context(summary.as_deref(), &recent)
        .map_err(ApiError::BadRequest)?;
    let message = format!("{context}{}", body.message);
    let user_text = body.message;
    let user_text_for_chat = user_text.clone();
    let served = is_knightlm_provider(&state, &seat).await;
    let coach_context = rbc_ai::play::CoachContext {
        summary: summary.clone(),
        recent: recent.clone(),
    };
    let cancel = call.cancel.clone();
    let reply = blocking(move || {
        let provider = provider_for(&url, &seat, false, false, key.as_deref())?;
        if served {
            // A KnightLM server (or the test bot) is asked through the seam contract.
            return rbc_ai::play::served_chat(
                &game,
                &*provider,
                &seat,
                &policy,
                &coach_context,
                &user_text_for_chat,
                &cancel,
            )
            .map_err(|error| error.message);
        }
        rbc_ai::play::request_chat(&game, &*provider, &seat, &policy, &message, &cancel)
            .map_err(|error| error.message)
    })
    .await?
    .map_err(|message| stopped_or(&call.cancel, message))?;

    let mut history = body.history;
    history.push(ChatEntry {
        role: "user".into(),
        text: user_text,
    });
    history.push(ChatEntry {
        role: "assistant".into(),
        text: reply.clone(),
    });
    let (summary, recent) = rolled(body.summary.as_deref(), &history);
    Ok(Json(MatchChatReply {
        reply,
        chat: rolled_chat(summary, &recent),
    }))
}
