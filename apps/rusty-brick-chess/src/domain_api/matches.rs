use super::*;
use rbc_wire::{CreateMatch, PlayMove, Resign, Side};

pub(super) fn match_payload(id: &str, game: &Match) -> rbc_wire::MatchView {
    // A competitive game keeps the model's reasoning for after the game.
    let quiet = quiet(game);
    let game = quiet.as_ref().unwrap_or(game);
    let moves = game.moves().to_vec();
    let pgn = game.pgn();
    rbc_wire::MatchView {
        id: id.to_owned(),
        tournament: id.starts_with("tour-"),
        state: game.state().clone(),
        white: game.config().white.clone(),
        black: game.config().black.clone(),
        fen: game.fen(),
        turn: rbc_ai::game::side(game.turn()),
        moves,
        legal_moves: game.legal_moves(),
        result: game.result().cloned(),
        clock: game.clock().copied(),
        pgn,
        can_claim_draw: game.can_claim_draw(),
        competitive: play_policy(game).kind == rbc_ai::play::MatchKind::Competitive,
        ruleset: game.config().ruleset.clone(),
    }
}

/// Whether the model's reasoning is held back: a competitive game shows it
/// once it is over.
pub(super) fn sealed(game: &Match) -> bool {
    game.config().competitive && game.result().is_none()
}

/// The game without its ply comments while they are sealed, else `None`.
fn quiet(game: &Match) -> Option<Match> {
    sealed(game).then(|| {
        let mut quiet = game.clone();
        for mv in game.moves() {
            if mv.comment.is_some() {
                quiet.annotate_ply(mv.ply, "");
            }
        }
        quiet
    })
}

/// A stored match as anyone outside the game may read it: while its
/// reasoning is sealed, its PGN and state carry none.
pub(crate) fn sealed_row(mut row: rbc_db::AiMatch) -> rbc_db::AiMatch {
    let readable = stored_game(&row);
    match readable.as_ref().map(quiet) {
        Ok(Some(quiet)) => {
            row.pgn = quiet.pgn();
            row.state_json = serde_json::to_string(&quiet.snapshot()).unwrap_or_default();
        }
        Ok(None) => {}
        // A row that does not read as a game goes by its columns.
        Err(_)
            if row.result_json.is_none() && row.config.as_ref().is_none_or(|c| c.competitive) =>
        {
            row.pgn.clear();
            row.state_json.clear();
        }
        Err(_) => {}
    }
    row
}

pub async fn create_match(
    State(state): State<AppState>,
    Json(body): Json<CreateMatch>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let config = &body.config;
    let ruleset = &config.ruleset;
    if ruleset == rbc_wire::CHESS960_RULESET {
        let model = |seat: &Player| matches!(seat, Player::Model { .. });
        if model(&config.white) || model(&config.black) {
            return Err(ApiError::BadRequest(
                "Chess960 is played against the engine or another person: models play standard chess only.".into(),
            ));
        }
        // The rating pool is standard chess only.
        if config.rated {
            return Err(ApiError::BadRequest("A Chess960 game is not rated.".into()));
        }
    } else if ruleset != rbc_ai::game::STANDARD_RULESET {
        return Err(ApiError::BadRequest(format!(
            "unsupported ruleset {ruleset}; {} and {} are played",
            rbc_ai::game::STANDARD_RULESET,
            rbc_wire::CHESS960_RULESET
        )));
    }
    // A bad start FEN is the only way a config fails to make a match.
    let mut game = Match::new(body.config.clone())
        .map_err(|error| ApiError::BadRequest(format!("{error:#}")))?;
    // A timed match starts its clock when it is created, not on the first move:
    // otherwise the side to move would think for free. An untimed one ignores it.
    game.tick(now_ms());
    let (state_json, pgn) = (serde_json::to_string(&game.snapshot())?, game.pgn());
    let row = state
        .with_db(move |db| {
            db.create_ai_match(body.session_id.as_deref(), &body.config, &state_json, &pgn)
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

pub async fn play_match_move(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PlayMove>,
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
/// A draw claimed on a threefold repetition, by a person in the game; or else a
/// draw by agreement. Only two people sharing a board can agree: an engine or a
/// model seat has no way to accept, so the offer is refused there.
pub async fn draw_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let people = [&game.config().white, &game.config().black]
        .into_iter()
        .filter(|seat| matches!(seat, Player::Human { .. }))
        .count();
    game.tick(now_ms());
    let claimed = people > 0 && game.claim_draw();
    if !claimed {
        if people < 2 {
            return Err(ApiError::BadRequest(
                "a draw can only be agreed between two people, or claimed when a position stands for the third time".into(),
            ));
        }
        if !game.agree_draw() {
            return Err(ApiError::BadRequest("the game is over".into()));
        }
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

pub async fn resign_match(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Resign>,
) -> Result<Json<rbc_wire::MatchView>, ApiError> {
    let (row, mut game) = interactive_match(&state, &id).await?;
    let color = match body.color {
        Side::White => shakmaty::Color::White,
        Side::Black => shakmaty::Color::Black,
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

/// Casual games are the rest; a rated or competitive match is moves only, so
/// the policy follows from the config a match was created with. A competitive
/// game with a person still asks for the model's reasoning, to show it after
/// the game.
pub(super) fn play_policy(game: &Match) -> rbc_ai::play::PlayPolicy {
    use rbc_ai::play::PlayPolicy;
    let config = game.config();
    if config.competitive {
        PlayPolicy {
            request_reasoning: true,
            show_reasoning: true,
            ..PlayPolicy::competitive()
        }
    } else if config.rated {
        PlayPolicy::competitive()
    } else {
        PlayPolicy::casual()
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

/// `GET /api/ai/matches`
///
/// Recent matches, for the match list.
pub async fn list_matches(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_db::AiMatch>>, ApiError> {
    let rows = state.with_db(|db| db.ai_matches(50)).await?;
    Ok(Json(rows.into_iter().map(sealed_row).collect()))
}
