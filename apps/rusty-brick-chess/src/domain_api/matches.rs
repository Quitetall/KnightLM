use super::*;

#[derive(Deserialize)]
pub struct CreateMatch {
    pub config: MatchConfig,
    pub session_id: Option<String>,
}

pub(super) fn match_payload(id: &str, game: &Match) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "tournament": id.starts_with("tour-"),
        "state": game.state(),
        "white": &game.config().white,
        "black": &game.config().black,
        "fen": game.fen(),
        "turn": if game.turn() == shakmaty::Color::White { "white" } else { "black" },
        "moves": game.moves(),
        "legal_moves": game.legal_moves(),
        "result": game.result(),
        "clock": game.clock(),
        "pgn": game.pgn(),
    })
}

pub async fn create_match(
    State(state): State<AppState>,
    Json(body): Json<CreateMatch>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let mut game = Match::new(body.config.clone())?;
    // A timed match starts its clock when it is created, not on the first move:
    // otherwise the side to move would think for free.
    if game.clock().is_some() {
        game.tick(now_ms());
    }
    let config_json = serde_json::to_string(&body.config)?;
    let white_json = serde_json::to_string(&body.config.white)?;
    let black_json = serde_json::to_string(&body.config.black)?;
    let row = state.db.create_ai_match(
        body.session_id.as_deref(),
        &white_json,
        &black_json,
        &config_json,
    )?;
    let snapshot = game.snapshot();
    state.db.save_ai_match(
        &row.id,
        &serde_json::to_string(&snapshot)?,
        &game.pgn(),
        None,
        None,
        false,
    )?;
    Ok(Json(match_payload(&row.id, &game)))
}

pub(super) fn interactive_match(state: &AppState, id: &str) -> Result<rbc_db::AiMatch, ApiError> {
    let row = state.db.ai_match(id)?.ok_or(ApiError::NotFound)?;
    if id.starts_with("tour-") {
        return Err(ApiError::BadRequest(
            "use Tournament Step to advance this match".into(),
        ));
    }
    Ok(row)
}

pub async fn get_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = state.db.ai_match(&id)?.ok_or(ApiError::NotFound)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let game = Match::from_snapshot(snapshot)?;
    Ok(Json(match_payload(&row.id, &game)))
}

#[derive(Deserialize)]
pub struct MatchMoveBody {
    pub mv: String,
}

pub async fn play_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<MatchMoveBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    // A timed match is charged against the wall clock; an untimed one ignores
    // the timestamp entirely.
    if game.clock().is_some() {
        game.apply_at(&body.mv, now_ms())
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    } else {
        game.apply(&body.mv)
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    save_match_after(&state, &id, &row.state_json, &game)?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/engine-move`
///
/// Plays one move for the engine seat whose turn it is. Refused when the side
/// to move is not an engine or the game is over.
pub async fn engine_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    if game.result().is_some() {
        return Err(ApiError::BadRequest("the game is over".into()));
    }
    let seat = if game.turn() == shakmaty::Color::White {
        &game.config().white
    } else {
        &game.config().black
    };
    let Player::Engine { engine, elo } = seat.clone() else {
        return Err(ApiError::BadRequest(
            "the side to move is not an engine".into(),
        ));
    };
    let mv = crate::api::engine_seat_move(&state, &game.fen(), &engine, elo).await?;
    if game.clock().is_some() {
        game.apply_at(&mv, now_ms())
    } else {
        game.apply(&mv)
    }
    .map_err(|error| ApiError::Internal(anyhow::anyhow!("engine move {mv}: {error}")))?;
    save_match_after(&state, &id, &row.state_json, &game)?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/draw`
///
/// A draw by agreement. Only two people sharing a board can agree: an engine or
/// a model seat has no way to accept, so the offer is refused there.
pub async fn draw_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    let both_people = matches!(game.config().white, Player::Human { .. })
        && matches!(game.config().black, Player::Human { .. });
    if !both_people {
        return Err(ApiError::BadRequest(
            "a draw can only be agreed between two people".into(),
        ));
    }
    if game.clock().is_some() {
        game.tick(now_ms());
    }
    if !game.agree_draw() {
        return Err(ApiError::BadRequest("the game is over".into()));
    }
    save_match_after(&state, &id, &row.state_json, &game)?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/tick`
///
/// Charges the clock of the side to move up to now. A side whose time has run
/// out loses on time; otherwise nothing changes but the clock.
pub async fn tick_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    if game.clock().is_some() && game.result().is_none() {
        game.tick(now_ms());
        save_match_after(&state, &id, &row.state_json, &game)?;
    }
    Ok(Json(match_payload(&id, &game)))
}

#[derive(Deserialize)]
pub struct ResignBody {
    pub color: String,
}

pub async fn resign_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ResignBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let row = interactive_match(&state, &id)?;
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    let mut game = Match::from_snapshot(snapshot)?;
    let color = match body.color.as_str() {
        "white" => shakmaty::Color::White,
        "black" => shakmaty::Color::Black,
        other => return Err(ApiError::BadRequest(format!("unknown colour {other}"))),
    };
    // Charging the clock before resigning keeps the recorded time honest.
    if game.clock().is_some() {
        game.tick(now_ms());
    }
    game.resign(color);
    let snapshot = game.snapshot();
    let result_json = game.result().map(serde_json::to_string).transpose()?;
    state.db.save_ai_match(
        &id,
        &serde_json::to_string(&snapshot)?,
        &game.pgn(),
        result_json.as_deref(),
        Some("resignation"),
        true,
    )?;
    Ok(Json(match_payload(&id, &game)))
}

pub async fn match_pgn(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<String, ApiError> {
    let row = state.db.ai_match(&id)?.ok_or(ApiError::NotFound)?;
    Ok(row.pgn)
}

// --- playing a match -------------------------------------------------------

/// Casual games are the unrated ones; a rated match is competitive, so the
/// moves-only policy follows from the config a match was created with.
pub(super) fn play_policy(game: &Match) -> rbc_ai::play::PlayPolicy {
    if game.config().rated {
        rbc_ai::play::PlayPolicy::competitive()
    } else {
        rbc_ai::play::PlayPolicy::casual()
    }
}

/// Save `game`, computed from the stored state `read`, unless the match
/// changed in the meantime: then nothing is written and the caller gets a 409
/// instead of silently undoing the other change.
pub(super) fn save_match_after(
    state: &AppState,
    id: &str,
    read: &str,
    game: &Match,
) -> Result<(), ApiError> {
    let result_json = game.result().map(serde_json::to_string).transpose()?;
    let termination = game.result().map(|result| result.termination.clone());
    let saved = state.db.save_ai_match_if(
        id,
        read,
        &serde_json::to_string(&game.snapshot())?,
        &game.pgn(),
        result_json.as_deref(),
        termination.as_deref(),
        game.result().is_some(),
    )?;
    if saved {
        Ok(())
    } else {
        Err(ApiError::Conflict(
            "The game changed while this move was being made, so it was not saved. Reload the game.".into(),
        ))
    }
}

#[derive(Deserialize)]
pub struct MatchChatBody {
    pub message: String,
    /// The coach model for this message; defaults to the stored coach seat, then
    /// the seat that is playing.
    #[serde(default)]
    pub coach: Option<crate::provider_api::SeatRef>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub history: Vec<ChatEntry>,
}

/// `GET /api/ai/matches`
///
/// Recent matches, for the match list.
pub async fn list_matches(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_db::AiMatch>>, ApiError> {
    Ok(Json(state.db.ai_matches(50)?))
}
