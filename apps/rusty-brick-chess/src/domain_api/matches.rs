use super::*;

#[derive(Deserialize)]
pub struct CreateMatch {
    pub config: MatchConfig,
    pub session_id: Option<String>,
}

pub(super) fn match_payload(id: &str, game: &Match) -> rbc_wire::MatchView {
    rbc_wire::MatchView {
        id: id.to_owned(),
        tournament: id.starts_with("tour-"),
        state: game.state().clone(),
        white: game.config().white.clone(),
        black: game.config().black.clone(),
        fen: game.fen(),
        turn: rbc_ai::game::side(game.turn()),
        moves: game.moves().to_vec(),
        legal_moves: game.legal_moves(),
        result: game.result().cloned(),
        clock: game.clock().copied(),
        pgn: game.pgn(),
    }
}

pub async fn create_match(
    State(state): State<AppState>,
    Json(body): Json<CreateMatch>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let ruleset = &body.config.ruleset;
    if ruleset != rbc_ai::game::STANDARD_RULESET {
        return Err(ApiError::BadRequest(format!(
            "unsupported ruleset {ruleset}; only {} is played",
            rbc_ai::game::STANDARD_RULESET
        )));
    }
    // A bad start FEN is the only way a config fails to make a match.
    let mut game = Match::new(body.config.clone())
        .map_err(|error| ApiError::BadRequest(format!("{error:#}")))?;
    // A timed match starts its clock when it is created, not on the first move:
    // otherwise the side to move would think for free. An untimed one ignores it.
    game.tick(now_ms());
    let config_json = serde_json::to_string(&body.config)?;
    let white_json = serde_json::to_string(&body.config.white)?;
    let black_json = serde_json::to_string(&body.config.black)?;
    let (state_json, pgn) = (serde_json::to_string(&game.snapshot())?, game.pgn());
    let row = state
        .with_db(move |db| {
            db.create_ai_match(
                body.session_id.as_deref(),
                &white_json,
                &black_json,
                &config_json,
                &state_json,
                &pgn,
            )
        })
        .await?;
    Ok(Json(match_payload(&row.id, &game)))
}

/// A match row, or 404.
pub(super) async fn stored_match(state: &AppState, id: &str) -> Result<rbc_db::AiMatch, ApiError> {
    let id = id.to_owned();
    state
        .with_db(move |db| db.ai_match(&id))
        .await?
        .ok_or(ApiError::NotFound)
}

/// The game a stored match row holds.
pub(super) fn stored_game(row: &rbc_db::AiMatch) -> Result<Match, ApiError> {
    let snapshot: MatchSnapshot = serde_json::from_str(&row.state_json)?;
    Ok(Match::from_snapshot(snapshot)?)
}

/// A match a person may act on, with its game. A tournament's matches move
/// only through the tournament.
pub(super) async fn interactive_match(
    state: &AppState,
    id: &str,
) -> Result<(rbc_db::AiMatch, Match), ApiError> {
    let row = stored_match(state, id).await?;
    if id.starts_with("tour-") {
        return Err(ApiError::BadRequest(
            "use Tournament Step to advance this match".into(),
        ));
    }
    let game = stored_game(&row)?;
    Ok((row, game))
}

pub async fn get_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let row = stored_match(&state, &id).await?;
    Ok(Json(match_payload(&row.id, &stored_game(&row)?)))
}

#[derive(Deserialize)]
pub struct MatchMoveBody {
    pub mv: String,
}

pub async fn play_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<MatchMoveBody>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    // A timed match is charged against the wall clock; an untimed one ignores
    // the timestamp entirely.
    game.apply_at(&body.mv, now_ms())
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/engine-move`
///
/// Plays one move for the engine seat whose turn it is. Refused when the side
/// to move is not an engine or the game is over.
pub async fn engine_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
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
    // The engine is a separate program; a move it should not have made is its failure.
    game.apply_at(&mv, now_ms())
        .map_err(|error| ApiError::Upstream(format!("engine move {mv}: {error}")))?;
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/draw`
///
/// A draw by agreement. Only two people sharing a board can agree: an engine or
/// a model seat has no way to accept, so the offer is refused there.
pub async fn draw_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let both_people = matches!(game.config().white, Player::Human { .. })
        && matches!(game.config().black, Player::Human { .. });
    if !both_people {
        return Err(ApiError::BadRequest(
            "a draw can only be agreed between two people".into(),
        ));
    }
    game.tick(now_ms());
    if !game.agree_draw() {
        return Err(ApiError::BadRequest("the game is over".into()));
    }
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(match_payload(&id, &game)))
}

/// `POST /api/ai/matches/{id}/tick`
///
/// Charges the clock of the side to move up to now. A side whose time has run
/// out loses on time; otherwise nothing changes but the clock.
pub async fn tick_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    if game.clock().is_some() && game.result().is_none() {
        game.tick(now_ms());
        save_match_after(&state, &id, &row.state_json, &game).await?;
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
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let color = match body.color.as_str() {
        "white" => shakmaty::Color::White,
        "black" => shakmaty::Color::Black,
        other => return Err(ApiError::BadRequest(format!("unknown colour {other}"))),
    };
    // Charging the clock before resigning keeps the recorded time honest.
    game.tick(now_ms());
    // A result already reached (checkmate, timeout, agreement) stands.
    if !game.resign(color) {
        return Err(ApiError::BadRequest("the game is over".into()));
    }
    save_match_after(&state, &id, &row.state_json, &game).await?;
    Ok(Json(match_payload(&id, &game)))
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
pub(super) async fn save_match_after(
    state: &AppState,
    id: &str,
    read: &str,
    game: &Match,
) -> Result<(), ApiError> {
    let result_json = game.result().map(serde_json::to_string).transpose()?;
    let termination = game.result().map(|result| result.termination.clone());
    let (id, read) = (id.to_owned(), read.to_owned());
    let (state_json, pgn) = (serde_json::to_string(&game.snapshot())?, game.pgn());
    let finished = game.result().is_some();
    let saved = state
        .with_db(move |db| {
            db.save_ai_match_if(
                &id,
                &read,
                &state_json,
                &pgn,
                result_json.as_deref(),
                termination.as_deref(),
                finished,
            )
        })
        .await?;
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
    Ok(Json(state.with_db(|db| db.ai_matches(50)).await?))
}
