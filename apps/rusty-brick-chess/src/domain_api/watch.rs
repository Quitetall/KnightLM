use super::*;
use rbc_wire::{WatchPaused, WatchReset, WatchRun, WatchStepped};

// --- watching two models ---------------------------------------------------

fn watch_seats_or_refuse(game: &Match) -> Result<rbc_ai::play::WatchSeats, ApiError> {
    rbc_ai::play::watch_seats(game.config())
        .ok_or_else(|| ApiError::BadRequest("this match is not two models".to_string()))
}

pub(super) fn match_endpoint(
    default: Option<&str>,
    seat: &rbc_ai::protocol::ModelRef,
) -> Result<String, ApiError> {
    if rbc_ai::provider::is_test_bot(&seat.provider) {
        // In process: there is no URL, and nothing to reach.
        return Ok("rbc-test-bot://in-process".to_string());
    }
    if seat.provider == rbc_ai::provider::SERVE_PROVIDER {
        return Ok(crate::providers::knightlm_serve_url());
    }
    if let Some(label) = seat.provider.strip_prefix("local:") {
        let base = crate::providers::local_base(label)
            .ok_or_else(|| ApiError::BadRequest("unknown local model provider".into()))??;
        return Ok(format!("{base}/chat/completions"));
    }
    default
        .map(str::to_owned)
        .ok_or(ApiError::Unavailable("model URL is not set"))
}

pub(super) async fn move_endpoint(
    state: &AppState,
    default: Option<&str>,
    seat: &rbc_ai::protocol::ModelRef,
) -> Result<String, ApiError> {
    if rbc_ai::provider::is_lamu_knightlm(seat) {
        return crate::lamu_runtime::knightlm_move_endpoint(&state.lamu_child)
            .await
            .map_err(crate::lamu_runtime::upstream);
    }
    match_endpoint(default, seat)
}

/// Where a seat is asked for its moves, and the key it is asked with.
pub(super) async fn seat_target(
    state: &AppState,
    default: Option<&str>,
    seat: &rbc_ai::protocol::ModelRef,
) -> Result<(String, Option<String>), ApiError> {
    match registered_seat(state, seat).await? {
        Some(target) => Ok(target),
        None => Ok((move_endpoint(state, default, seat).await?, None)),
    }
}

pub(super) fn provider_for(
    url: &str,
    seat: &rbc_ai::protocol::ModelRef,
    move_only: bool,
    thinking: bool,
    key: Option<&str>,
) -> Result<Box<dyn rbc_ai::provider::Provider>, String> {
    if rbc_ai::provider::is_test_bot(&seat.provider) {
        return Ok(Box::new(rbc_ai::provider::TestBotProvider::new(
            crate::providers::test_bot_seed(),
        )));
    }
    if seat.provider == rbc_ai::provider::SERVE_PROVIDER {
        // The served checkpoint only plays moves; it has no chat endpoint.
        if !move_only {
            return Err("the served KnightLM checkpoint only plays moves".into());
        }
        let provider = rbc_ai::provider::KnightLmServeProvider::new(url, 120)
            .map_err(|error| error.message)?;
        return Ok(Box::new(provider));
    }
    let local_move = move_only && seat.provider == rbc_wire::LAMU_PROVIDER;
    let config = rbc_ai::provider::ProviderConfig::openai_compatible(
        url,
        "openai_compatible",
        seat.model.clone(),
    );
    let config = match key {
        Some(key) => config.with_api_key(key),
        None => config,
    };
    let config = if local_move && thinking {
        use std::time::Duration;
        config.with_timeouts(
            Duration::from_secs(5),
            Duration::from_secs(180),
            Duration::from_secs(180),
        )
    } else {
        config
    };
    let provider = rbc_ai::provider::OpenAiProvider::new(config).map_err(|error| error.message)?;
    Ok(Box::new(match (local_move, thinking) {
        (true, true) => provider.with_thinking(2048),
        (true, false) => provider.with_direct_answers(96),
        _ => provider,
    }))
}

/// A model call running for a match: the token that stops it, and a channel
/// that closes once the call has ended.
#[derive(Clone)]
pub struct MatchCall {
    cancel: rbc_ai::provider::Cancellation,
    ended: tokio::sync::watch::Receiver<()>,
}

/// A match call in the registry for as long as this is held. Fields drop in
/// order: the slot is free before the channel says the call has ended.
pub(super) struct ClaimedCall {
    pub(super) cancel: rbc_ai::provider::Cancellation,
    _slot: super::ai_sessions::TurnSlot<MatchCall>,
    _ended: tokio::sync::watch::Sender<()>,
}

/// Register a model call for `key`: the match id for a move or watched plies,
/// [`chat_key`] for a chat. A second call while one runs is refused before it
/// reads the game or spends a token.
pub(super) fn claim_call(state: &AppState, key: &str) -> Result<ClaimedCall, ApiError> {
    let cancel = rbc_ai::provider::Cancellation::new();
    let (ended_sender, ended) = tokio::sync::watch::channel(());
    let call = MatchCall {
        cancel: cancel.clone(),
        ended,
    };
    let busy = "This game is already waiting for a model. Wait for it, or stop it first.";
    Ok(ClaimedCall {
        cancel,
        _slot: super::ai_sessions::TurnSlot::claim(&state.match_calls, key, call, busy)?,
        _ended: ended_sender,
    })
}

pub(super) fn chat_key(id: &str) -> String {
    format!("{id}/chat")
}

/// `POST /api/ai/matches/{id}/stop`
///
/// Stops the match's running model call (a move, watched plies, a chat). A
/// run of plies keeps the ones played; a move or chat answers that it stopped.
pub async fn stop_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> axum::http::StatusCode {
    let calls = crate::api::lock(&state.match_calls);
    for key in [id.clone(), chat_key(&id)] {
        if let Some(call) = calls.get(&key) {
            call.cancel.cancel();
        }
    }
    axum::http::StatusCode::NO_CONTENT
}

/// Stop the match's running move call and wait for it to save what it
/// played: a change read before then would be refused when saved, or would
/// make the call's save refused.
async fn stop_and_wait(state: &AppState, id: &str) {
    let call = crate::api::lock(&state.match_calls).get(id).cloned();
    if let Some(MatchCall { cancel, mut ended }) = call {
        cancel.cancel();
        // The provider read sees the cancel within 100 ms; the cap only
        // bounds a call stuck somewhere that never looks.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), ended.changed()).await;
    }
}

/// `POST /api/ai/matches/{id}/watch/step`
///
/// Plays one ply for whichever side is to move, stopping at the end of the game.
pub async fn watch_step(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<WatchRun>>,
) -> Result<Json<WatchStepped>, ApiError> {
    let plies = body
        .and_then(|Json(body)| body.plies)
        .unwrap_or(1)
        .clamp(1, 20);
    // Run to the end in its own task: plies the providers were paid for are
    // saved even if the client leaves, and Stop reaches the call until then.
    tokio::spawn(run_watch_step(state, id, plies)).await?
}

async fn run_watch_step(
    state: AppState,
    id: String,
    plies: u32,
) -> Result<Json<WatchStepped>, ApiError> {
    let call = claim_call(&state, &id)?;
    let (row, game) = interactive_match(&state, &id).await?;
    let was_over = game.result().is_some();
    let (game, steps) = watch_match_steps(&state, game, plies, &call.cancel).await?;
    save_match_after(&state, &id, &row.state_json, &game).await?;
    // A watched game is a rating period of its own; close it once, on the step
    // that ended it. Games the pool cannot rate are left out by close_period.
    if !was_over && let Some(rated) = rbc_ai::ratings::RatingGame::of_match(&game) {
        state
            .with_db(move |db| rbc_ai::ratings::close_period(db, &[rated]).map(drop))
            .await?;
    }
    Ok(Json(WatchStepped {
        view: match_payload(&id, &game),
        steps,
    }))
}

/// Up to `plies` plies of a watched game. Stopped, or failing after some
/// plies, it gives back the plies played.
async fn watch_match_steps(
    state: &AppState,
    mut game: Match,
    plies: u32,
    cancel: &rbc_ai::provider::Cancellation,
) -> Result<(Match, Vec<rbc_ai::play::WatchStep>), ApiError> {
    let settings = crate::api::effective(state).await?;
    let seats = watch_seats_or_refuse(&game)?;
    let white_target = seat_target(state, settings.model_url.as_deref(), &seats.white).await?;
    let black_target = seat_target(state, settings.model_url.as_deref(), &seats.black).await?;
    let white_served = is_knightlm_provider(state, &seats.white).await;
    let black_served = is_knightlm_provider(state, &seats.black).await;

    let cancel = cancel.clone();
    blocking(move || {
        let mut steps = Vec::new();
        for _ in 0..plies {
            if cancel.is_cancelled()
                || game.result().is_some()
                || game.moves().len() >= game.config().max_plies as usize
            {
                break;
            }
            // One provider per seat: the model name travels with the seat.
            let (seat, (url, key), served) = if game.turn() == shakmaty::Color::White {
                (&seats.white, &white_target, white_served)
            } else {
                (&seats.black, &black_target, black_served)
            };
            let provider = provider_for(url, seat, true, false, key.as_deref())?;
            match rbc_ai::play::watch_step_with(&mut game, &*provider, &seats, served, &cancel) {
                Ok(step) => steps.push(step),
                // A model that cannot produce a legal move stops the run; the
                // plies already played are kept.
                Err(failure) => {
                    if steps.is_empty() && !cancel.is_cancelled() {
                        return Err(failure.message);
                    }
                    break;
                }
            }
        }
        Ok::<_, String>((game, steps))
    })
    .await?
    .map_err(ApiError::BadRequest)
}

/// `POST /api/ai/matches/{id}/watch/pause` and `/watch/resume`.
///
/// Pause stops a run of plies in progress; the plies it played are kept.
pub async fn watch_pause(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WatchPaused>, ApiError> {
    stop_and_wait(&state, &id).await;
    let (row, mut game) = interactive_match(&state, &id).await?;
    let changed = game.pause();
    if changed {
        save_match_after(&state, &id, &row.state_json, &game).await?;
    }
    Ok(Json(WatchPaused {
        paused: game.is_paused(),
        changed,
        state: None,
    }))
}

pub async fn watch_resume(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WatchPaused>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let changed = game.resume();
    if changed {
        save_match_after(&state, &id, &row.state_json, &game).await?;
    }
    Ok(Json(WatchPaused {
        paused: game.is_paused(),
        changed,
        state: Some(game.state().clone()),
    }))
}

/// `POST /api/ai/matches/{id}/watch/reset`
///
/// Back to the start, with the same seats: a new game, not an edit.
pub async fn watch_reset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WatchReset>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    if !game.reset() {
        return Err(ApiError::BadRequest(
            "this match could not be reset".to_string(),
        ));
    }
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(WatchReset {
        view: match_payload(&id, &game),
    }))
}
