use super::*;

// --- watching two models ---------------------------------------------------

#[derive(Deserialize)]
pub struct WatchRunBody {
    /// How many plies to play; defaults to one.
    #[serde(default)]
    pub plies: Option<u32>,
}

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
    if seat.provider == "local:LAMU" {
        return Ok(format!(
            "{}/chat/completions",
            crate::lamu_runtime::base_url()?
        ));
    }
    if let Some(label) = seat.provider.strip_prefix("local:") {
        return crate::providers::LOCAL_CANDIDATES
            .iter()
            .find(|(candidate, _)| *candidate == label)
            .map(|(_, base)| format!("{base}/chat/completions"))
            .ok_or_else(|| ApiError::BadRequest("unknown local model provider".into()));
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
    if seat.provider == "local:LAMU" && seat.model == crate::lamu_runtime::KNIGHTLM_MODEL {
        return Ok(crate::lamu_runtime::knightlm_move_endpoint(&state.lamu_child).await?);
    }
    match_endpoint(default, seat)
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
    let local_move = move_only && seat.provider == "local:LAMU";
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

/// `POST /api/ai/matches/{id}/watch/step`
///
/// Plays one ply for whichever side is to move, stopping at the end of the game.
pub async fn watch_step(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<WatchRunBody>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let game = Match::from_snapshot(serde_json::from_str(&row.state_json)?)?;
    let plies = body
        .and_then(|Json(body)| body.plies)
        .unwrap_or(1)
        .clamp(1, 20);
    let (game, steps) = watch_match_steps(&state, game, plies).await?;
    save_match_after(&state, &id, &row.state_json, &game)?;
    Ok(Json(serde_json::json!({
        "match": match_payload(&id, &game),
        "steps": steps,
    })))
}

pub(super) async fn watch_match_steps(
    state: &AppState,
    mut game: Match,
    plies: u32,
) -> Result<(Match, Vec<rbc_ai::play::WatchStep>), ApiError> {
    let settings = crate::api::effective(state).await?;
    let seats = watch_seats_or_refuse(&game)?;
    let white_target = match registered_seat(state, &seats.white)? {
        Some(target) => target,
        None => (
            move_endpoint(state, settings.model_url.as_deref(), &seats.white).await?,
            None,
        ),
    };
    let black_target = match registered_seat(state, &seats.black)? {
        Some(target) => target,
        None => (
            move_endpoint(state, settings.model_url.as_deref(), &seats.black).await?,
            None,
        ),
    };
    let white_served = is_knightlm_provider(state, &seats.white);
    let black_served = is_knightlm_provider(state, &seats.black);

    tokio::task::spawn_blocking(move || {
        let cancel = rbc_ai::provider::Cancellation::new();
        let mut steps = Vec::new();
        for _ in 0..plies {
            if game.result().is_some() || game.moves().len() >= game.config().max_plies as usize {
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
                    if steps.is_empty() {
                        return Err(failure.message);
                    }
                    break;
                }
            }
        }
        Ok::<_, String>((game, steps))
    })
    .await
    .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))?
    .map_err(ApiError::BadRequest)
}

/// `POST /api/ai/matches/{id}/watch/pause` and `/watch/resume`.
pub async fn watch_pause(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    let changed = game.pause();
    if changed {
        save_match_after(&state, &id, &row.state_json, &game)?;
    }
    Ok(Json(serde_json::json!({
        "paused": game.is_paused(),
        "changed": changed,
    })))
}

pub async fn watch_resume(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    let changed = game.resume();
    if changed {
        save_match_after(&state, &id, &row.state_json, &game)?;
    }
    Ok(Json(serde_json::json!({
        "paused": game.is_paused(),
        "changed": changed,
        "state": game.state(),
    })))
}

/// `POST /api/ai/matches/{id}/watch/reset`
///
/// Back to the start, with the same seats: a new game, not an edit.
pub async fn watch_reset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    if !game.reset() {
        return Err(ApiError::BadRequest(
            "this match could not be reset".to_string(),
        ));
    }
    save_match_after(&state, &id, &row.state_json, &game)?;
    Ok(Json(
        serde_json::json!({ "match": match_payload(&id, &game) }),
    ))
}
