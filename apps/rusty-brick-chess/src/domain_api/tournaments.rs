use super::*;

// --- leaderboard and metrics ----------------------------------------------

/// `GET /api/ai/ratings`
///
/// The leaderboard, best conservative rank first.
pub async fn list_ratings(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_ai::ratings::LeaderboardRow>>, ApiError> {
    Ok(Json(
        state.with_db(rbc_ai::ratings::leaderboard_rows).await?,
    ))
}

/// `GET /api/ai/metrics`
///
/// Usage and legal rate per model: what a leaderboard needs beside the rating.
pub async fn list_metrics(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_ai::ratings::ModelMetrics>>, ApiError> {
    Ok(Json(state.with_db(rbc_ai::ratings::metrics).await?))
}

// --- tournaments -----------------------------------------------------------

/// A double round robin schedules every pairing twice and works the whole
/// schedule out again on every step, so the field is bounded.
const MAX_COMPETITORS: usize = 64;
/// Each game of a step's batch makes a provider call while the tournament
/// lock is held.
const MAX_CONCURRENCY: u32 = 8;

#[derive(Deserialize)]
pub struct CreateTournament {
    pub name: String,
    /// `swiss`, `knockout` or `double-round-robin`.
    pub format: String,
    #[serde(default)]
    pub rounds: Option<u32>,
    #[serde(default)]
    pub competitors: Vec<String>,
    #[serde(default)]
    pub concurrency: Option<u32>,
}

fn parse_format(
    name: &str,
    rounds: Option<u32>,
    players: usize,
) -> Result<rbc_ai::tournament::Format, ApiError> {
    use rbc_ai::tournament::Format;
    Ok(match name {
        "swiss" => Format::Swiss {
            rounds: rounds.unwrap_or_else(|| Format::swiss_default_rounds(players)),
        },
        "knockout" => Format::Knockout,
        "double-round-robin" => Format::DoubleRoundRobin,
        other => return Err(ApiError::BadRequest(format!("unknown format {other}"))),
    })
}

/// `POST /api/ai/tournaments` — at most [`MAX_COMPETITORS`] competitors, and a
/// concurrency of at most [`MAX_CONCURRENCY`].
pub async fn create_tournament(
    State(state): State<AppState>,
    Json(body): Json<CreateTournament>,
) -> Result<Json<rbc_ai::tournament::Running>, ApiError> {
    use rbc_ai::tournament::{Entrant, Running, Tournament};
    if body.competitors.len() < 2 {
        return Err(ApiError::BadRequest(
            "a tournament needs at least two competitors".into(),
        ));
    }
    if body.competitors.len() > MAX_COMPETITORS {
        return Err(ApiError::BadRequest(format!(
            "a tournament takes at most {MAX_COMPETITORS} competitors"
        )));
    }
    let unique: std::collections::HashSet<_> =
        body.competitors.iter().map(|id| id.trim()).collect();
    if unique.contains("") || unique.len() != body.competitors.len() {
        return Err(ApiError::BadRequest(
            "choose distinct tournament competitors".into(),
        ));
    }
    let format = parse_format(&body.format, body.rounds, body.competitors.len())?;
    let entrants: Vec<Entrant> = body
        .competitors
        .iter()
        .enumerate()
        .map(|(index, competitor)| Entrant::model(competitor.trim(), index as u32 + 1))
        .collect();
    let schedule = Tournament::new(format, entrants);
    let id = format!(
        "tour-{}-{}",
        crate::ai_host::now_ms(),
        body.name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(16)
            .collect::<String>()
    );
    let mut running = Running::new(id, body.name.clone(), schedule);
    if let Some(concurrency) = body.concurrency {
        running.concurrency = concurrency.clamp(1, MAX_CONCURRENCY);
    }
    let _action = state.tournament_actions.lock().await;
    save_tournament(&state, &running).await?;
    Ok(Json(running))
}

/// `GET /api/ai/tournaments`
pub async fn list_tournaments(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_ai::tournament::Running>>, ApiError> {
    Ok(Json(state.with_db(rbc_ai::tournament_store::all).await?))
}

/// `GET /api/ai/tournaments/{id}`
pub async fn get_tournament(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (running, standings) = state
        .with_db(move |db| {
            let Some(running) = rbc_ai::tournament_store::load(db, &id)? else {
                return Ok(None);
            };
            Ok(Some((
                running,
                rbc_ai::tournament_store::standings(db, &id)?,
            )))
        })
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(serde_json::json!({
        "tournament": running,
        "standings": standings,
    })))
}

async fn load_tournament(
    state: &AppState,
    id: &str,
) -> Result<rbc_ai::tournament::Running, ApiError> {
    let id = id.to_owned();
    state
        .with_db(move |db| rbc_ai::tournament_store::load(db, &id))
        .await?
        .ok_or(ApiError::NotFound)
}

async fn save_tournament(
    state: &AppState,
    running: &rbc_ai::tournament::Running,
) -> Result<(), ApiError> {
    let running = running.clone();
    state
        .with_db(move |db| rbc_ai::tournament_store::save(db, &running))
        .await
}

fn tournament_seat(competitor: &str) -> rbc_ai::game::Player {
    let identity = competitor
        .strip_prefix("llm:")
        .and_then(|value| value.rsplit_once(':'))
        .map_or(competitor, |(identity, _version)| identity);
    let split = if let Some(local) = identity.strip_prefix("local:") {
        local.find(':').map(|index| index + "local:".len())
    } else {
        identity.find(':')
    };
    let (provider, model) = split
        .map(|index| (&identity[..index], &identity[index + 1..]))
        .unwrap_or(("local", identity));
    rbc_ai::game::Player::Model {
        provider: provider.into(),
        model: model.into(),
    }
}

fn tournament_match_id(id: &str, round: u32, board: usize) -> String {
    format!("{id}-r{round}-b{}", board + 1)
}

/// `POST /api/ai/tournaments/{id}/{action}` — step, pause, resume.
pub async fn tournament_action(
    State(state): State<AppState>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _action = state.tournament_actions.lock().await;
    let mut running = load_tournament(&state, &id).await?;
    let mut started = Vec::new();
    let mut advanced = 0;
    let mut completed = 0;
    let mut errors = Vec::new();
    match action.as_str() {
        "pause" => running.pause(),
        "resume" => running.resume(),
        "step" => {
            let batch = running.next_batch();
            // Persist the round before inserting any match. A retry uses the
            // same round and board IDs even if only some inserts succeeded.
            save_tournament(&state, &running).await?;
            let mut results = Vec::new();
            if let Some(round) = running.schedule.rounds.last() {
                for (board, pairing) in round.games.iter().enumerate() {
                    if pairing.outcome.is_some()
                        || !batch
                            .iter()
                            .any(|p| p.white == pairing.white && p.black == pairing.black)
                    {
                        continue;
                    }
                    let match_id = tournament_match_id(&id, round.number, board);
                    let stored = {
                        let match_id = match_id.clone();
                        state.with_db(move |db| db.ai_match(&match_id)).await?
                    };
                    if let Some(row) = stored {
                        let mut game = stored_game(&row)?;
                        if game.result().is_none() {
                            match watch_match_steps(&state, game, 1).await {
                                Ok((played, _)) => {
                                    game = played;
                                    save_match_after(&state, &match_id, &row.state_json, &game)
                                        .await?;
                                    advanced += 1;
                                }
                                Err(error) => {
                                    let message = match error {
                                        ApiError::BadRequest(message)
                                        | ApiError::Upstream(message) => message,
                                        ApiError::Unavailable(message) => message.into(),
                                        _ => "match could not advance".into(),
                                    };
                                    errors.push(format!(
                                        "{} vs {}: {message}",
                                        pairing.white, pairing.black
                                    ));
                                    continue;
                                }
                            }
                        }
                        if let Some(result) = game.result() {
                            results.push((
                                pairing.white.clone(),
                                pairing.black.clone(),
                                result.score,
                            ));
                        }
                    } else {
                        let game = Match::new(MatchConfig {
                            white: tournament_seat(&pairing.white),
                            black: tournament_seat(&pairing.black),
                            ..MatchConfig::default()
                        })?;
                        let config = game.config();
                        let id = match_id.clone();
                        let white = serde_json::to_string(&config.white)?;
                        let black = serde_json::to_string(&config.black)?;
                        let config = serde_json::to_string(config)?;
                        let snapshot = serde_json::to_string(&game.snapshot())?;
                        let pgn = game.pgn();
                        let inserted = state
                            .with_db(move |db| {
                                db.ensure_tournament_match(
                                    &id, &white, &black, &config, &snapshot, &pgn,
                                )
                            })
                            .await?;
                        if inserted {
                            started.push(serde_json::json!({
                                "white": pairing.white,
                                "black": pairing.black,
                                "match_id": match_id,
                            }));
                        }
                    }
                }
            }
            for (white, black, outcome) in results {
                completed += usize::from(running.finish(&white, &black, outcome, 0, 0.0));
            }
        }
        other => return Err(ApiError::BadRequest(format!("unknown action {other}"))),
    }
    save_tournament(&state, &running).await?;
    Ok(Json(serde_json::json!({
        "status": running.status.as_str(),
        "started": started,
        "advanced": advanced,
        "completed": completed,
        "errors": errors,
        "tournament": running,
    })))
}

/// `GET /api/ai/tournaments/{id}/pgn`
pub async fn tournament_pgn(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<String, ApiError> {
    state
        .with_db(move |db| {
            let Some(running) = rbc_ai::tournament_store::load(db, &id)? else {
                return Ok(None);
            };
            let mut moves = Vec::new();
            for round in &running.schedule.rounds {
                let mut board_moves = Vec::new();
                for (board, _) in round.games.iter().enumerate() {
                    let match_id = tournament_match_id(&id, round.number, board);
                    let movetext = db.ai_match(&match_id)?.and_then(|row| {
                        let (_, text) = row.pgn.split_once("\n\n")?;
                        // The exporter supplies the result from the tournament schedule.
                        Some(
                            text.trim()
                                .rsplit_once(' ')
                                .map_or("", |(moves, _)| moves)
                                .to_owned(),
                        )
                    });
                    board_moves.push(movetext.unwrap_or_default());
                }
                moves.push(board_moves);
            }
            Ok(Some(rbc_ai::tournament::combined_pgn(
                &running.name,
                &running.schedule.rounds,
                &moves,
            )))
        })
        .await?
        .ok_or(ApiError::NotFound)
}
