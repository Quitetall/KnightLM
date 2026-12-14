use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::*;
use rbc_ai::play::{ModelPly, PROVIDER_FAILURE, WatchSeats};
use rbc_ai::provider::Cancellation;
use rbc_ai::tournament::{Entrant, Outcome, Pairing, Running, SeatRef, Status};
use rbc_wire::{CreateTournament, StartedGame, TokenCap, TournamentMatch};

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

/// `POST /api/ai/ratings/rebuild`
///
/// The ratings worked out again from every rated game, then the leaderboard.
pub async fn rebuild_ratings(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_ai::ratings::LeaderboardRow>>, ApiError> {
    Ok(Json(
        state
            .with_db(|db| {
                rbc_ai::ratings::rebuild(db)?;
                rbc_ai::ratings::leaderboard_rows(db)
            })
            .await?,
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
/// Each game in flight holds a provider connection.
const MAX_CONCURRENCY: u32 = 8;

/// The tournaments the server is playing on its own: by id, the run's number
/// and the signal that stops it.
///
/// A run that is about to end is cancelled first, under the tournament lock,
/// so Resume never takes an ending run for a live one.
#[derive(Clone, Default)]
pub struct TournamentRuns(Arc<Mutex<Runs>>);

#[derive(Default)]
struct Runs {
    /// How many runs have started, which numbers the next.
    started: u64,
    by_id: HashMap<String, (u64, Cancellation)>,
    /// What the steps of a tournament in flight share, so Pause stops them.
    steps: HashMap<String, Cancellation>,
}

impl TournamentRuns {
    fn runs(&self) -> std::sync::MutexGuard<'_, Runs> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new run of `id`, unless a live one is playing it.
    fn start(&self, id: &str) -> Option<(u64, Cancellation)> {
        let mut runs = self.runs();
        if runs
            .by_id
            .get(id)
            .is_some_and(|(_, cancel)| !cancel.is_cancelled())
        {
            return None;
        }
        runs.started += 1;
        let run = (runs.started, Cancellation::new());
        runs.by_id.insert(id.to_owned(), run.clone());
        Some(run)
    }

    /// Whether a live run is playing `id`.
    fn is_playing(&self, id: &str) -> bool {
        self.runs()
            .by_id
            .get(id)
            .is_some_and(|(_, cancel)| !cancel.is_cancelled())
    }

    /// Stop `id`'s run and steps at their next move; the provider calls they
    /// are waiting on are cancelled.
    fn stop(&self, id: &str) {
        let mut runs = self.runs();
        if let Some((_, cancel)) = runs.by_id.get(id) {
            cancel.cancel();
        }
        if let Some(cancel) = runs.steps.remove(id) {
            cancel.cancel();
        }
    }

    /// The signal a step of `id` plays under: the one steps in flight share,
    /// or a new one once a Pause has stopped them.
    fn stepping(&self, id: &str) -> Cancellation {
        self.runs().steps.entry(id.to_owned()).or_default().clone()
    }

    /// Run `run` of `id` is over. A newer run of `id` stays.
    fn end(&self, id: &str, run: u64) {
        let mut runs = self.runs();
        if runs.by_id.get(id).is_some_and(|(number, _)| *number == run) {
            runs.by_id.remove(id);
        }
    }
}

fn parse_format(
    name: &str,
    rounds: Option<u32>,
    players: usize,
) -> Result<rbc_ai::tournament::Format, ApiError> {
    use rbc_ai::tournament::Format;
    Ok(match name {
        "swiss" if rounds == Some(0) => {
            return Err(ApiError::BadRequest(
                "a Swiss tournament plays at least one round".into(),
            ));
        }
        "swiss" => Format::Swiss {
            rounds: rounds.unwrap_or_else(|| Format::swiss_default_rounds(players)),
        },
        "knockout" => Format::Knockout,
        "double-round-robin" => Format::DoubleRoundRobin,
        other => return Err(ApiError::BadRequest(format!("unknown format {other}"))),
    })
}

/// `POST /api/ai/tournaments` — at most [`MAX_COMPETITORS`] model seats, and a
/// concurrency of at most [`MAX_CONCURRENCY`]. A new tournament waits, paused,
/// for Run or Step.
pub async fn create_tournament(
    State(state): State<AppState>,
    Json(body): Json<CreateTournament>,
) -> Result<Json<Running>, ApiError> {
    use rbc_ai::tournament::Tournament;
    let count = body.competitors.len();
    if count < 2 {
        return Err(ApiError::BadRequest(
            "a tournament needs at least two competitors".into(),
        ));
    }
    if count > MAX_COMPETITORS {
        return Err(ApiError::BadRequest(format!(
            "a tournament takes at most {MAX_COMPETITORS} competitors"
        )));
    }
    let seats: Vec<SeatRef> = body
        .competitors
        .iter()
        .map(|seat| SeatRef {
            provider: seat.provider.trim().to_owned(),
            model: seat.model.trim().to_owned(),
        })
        .collect();
    let distinct: std::collections::HashSet<_> = seats
        .iter()
        .map(|seat| (&seat.provider, &seat.model))
        .collect();
    if distinct.len() != count
        || seats
            .iter()
            .any(|seat| seat.provider.is_empty() || seat.model.is_empty())
    {
        return Err(ApiError::BadRequest(
            "choose distinct tournament competitors".into(),
        ));
    }
    if body.max_tokens == Some(0) {
        return Err(ApiError::BadRequest(
            "a token cap must be more than zero".into(),
        ));
    }
    let format = parse_format(&body.format, body.rounds, count)?;
    let registered: Vec<String> = seats
        .iter()
        .filter_map(|seat| {
            seat.provider
                .strip_prefix(crate::provider_api::REGISTERED_PREFIX)
        })
        .map(str::to_owned)
        .collect();
    state
        .with_db(move |db| {
            for id in registered {
                if db.provider(&id)?.is_none() {
                    anyhow::bail!(rbc_db::Refusal::Invalid(format!(
                        "provider {id} is not registered"
                    )));
                }
            }
            Ok(())
        })
        .await?;
    let entrants: Vec<Entrant> = seats
        .into_iter()
        .zip(1..)
        .map(|(seat, seed)| Entrant::seat(seat, seed))
        .collect();
    let name: String = body
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(16)
        .collect();
    // Held from choosing the id to saving it: saving overwrites a tournament
    // of the same id, and two of one name made in one millisecond had one.
    let _action = state.tournament_actions.lock().await;
    let id = state
        .with_db(move |db| {
            let mut at = crate::ai_host::now_ms();
            loop {
                let id = format!("tour-{at}-{name}");
                if db.tournament(&id)?.is_none() {
                    return Ok(id);
                }
                at += 1;
            }
        })
        .await?;
    let mut running = Running::new(id, body.name.clone(), Tournament::new(format, entrants));
    running.pause();
    if let Some(concurrency) = body.concurrency {
        running.concurrency = concurrency.clamp(1, MAX_CONCURRENCY);
    }
    running.budget.max_tokens = body.max_tokens;
    save_tournament(&state, &running).await?;
    Ok(Json(running))
}

/// A tournament as a person sees it: one stored running that nothing is
/// playing (the app restarted, or another database was open) is paused.
fn shown(state: &AppState, mut running: Running) -> Running {
    if running.status == Status::Running && !state.tournament_runs.is_playing(&running.id) {
        running.status = Status::Paused;
    }
    running
}

/// `GET /api/ai/tournaments`
pub async fn list_tournaments(
    State(state): State<AppState>,
) -> Result<Json<Vec<Running>>, ApiError> {
    let all = state.with_db(rbc_ai::tournament_store::all).await?;
    Ok(Json(
        all.into_iter()
            .map(|running| shown(&state, running))
            .collect(),
    ))
}

/// `GET /api/ai/tournaments/{id}`
pub async fn get_tournament(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (running, standings, endings) = state
        .with_db(move |db| {
            let Some(running) = rbc_ai::tournament_store::load(db, &id)? else {
                return Ok(None);
            };
            let standings = rbc_ai::tournament_store::standings(db, &id)?;
            let endings: HashMap<String, Option<String>> =
                db.match_endings(&format!("{id}-r"))?.into_iter().collect();
            Ok(Some((running, standings, endings)))
        })
        .await?
        .ok_or(ApiError::NotFound)?;
    let matches: Vec<Vec<Option<TournamentMatch>>> = running
        .schedule
        .rounds
        .iter()
        .map(|round| {
            (0..round.games.len())
                .map(|board| {
                    let id = tournament_match_id(&running.id, round.number, board);
                    endings.get(&id).map(|termination| TournamentMatch {
                        termination: termination.clone(),
                        id,
                    })
                })
                .collect()
        })
        .collect();
    Ok(Json(serde_json::json!({
        "tournament": shown(&state, running),
        "standings": standings,
        "matches": matches,
    })))
}

async fn load_tournament(state: &AppState, id: &str) -> Result<Running, ApiError> {
    let id = id.to_owned();
    state
        .with_db(move |db| rbc_ai::tournament_store::load(db, &id))
        .await?
        .ok_or(ApiError::NotFound)
}

async fn save_tournament(state: &AppState, running: &Running) -> Result<(), ApiError> {
    let running = running.clone();
    state
        .with_db(move |db| rbc_ai::tournament_store::save(db, &running))
        .await
}

/// The seat an entrant stored before seats were kept plays from, read from
/// its id (`llm:<provider>:<model>:<version>`, or `<provider>:<model>`).
fn legacy_seat(competitor: &str) -> Player {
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
    Player::Model {
        provider: provider.into(),
        model: model.into(),
    }
}

/// The seat entrant `id` plays from.
fn seat_of(running: &Running, id: &str) -> Player {
    let seat = running
        .schedule
        .entrants
        .iter()
        .find(|entrant| entrant.id == id)
        .and_then(|entrant| entrant.seat.clone());
    match seat {
        Some(SeatRef { provider, model }) => Player::Model { provider, model },
        None => legacy_seat(id),
    }
}

fn tournament_match_id(id: &str, round: u32, board: usize) -> String {
    format!("{id}-r{round}-b{}", board + 1)
}

/// The stored match of a tournament game, or `None` when this call made it.
async fn open_match(
    state: &AppState,
    running: &Running,
    match_id: &str,
    pairing: &Pairing,
) -> Result<Option<rbc_db::AiMatch>, ApiError> {
    let stored = {
        let match_id = match_id.to_owned();
        state.with_db(move |db| db.ai_match(&match_id)).await?
    };
    if stored.is_some() {
        return Ok(stored);
    }
    let game = Match::new(MatchConfig {
        white: seat_of(running, &pairing.white),
        black: seat_of(running, &pairing.black),
        rated: true,
        ..MatchConfig::default()
    })?;
    let config = game.config().clone();
    let id = match_id.to_owned();
    let snapshot = serde_json::to_string(&game.snapshot())?;
    let pgn = game.pgn();
    state
        .with_db(move |db| db.ensure_tournament_match(&id, &config, &snapshot, &pgn))
        .await?;
    Ok(None)
}

/// The open round's games of `batch` with their match ids, by board.
fn batch_games(running: &Running, batch: &[Pairing]) -> Vec<(Pairing, String)> {
    let Some(round) = running.schedule.rounds.last() else {
        return Vec::new();
    };
    round
        .games
        .iter()
        .enumerate()
        .filter(|(_, game)| game.outcome.is_none())
        .filter_map(|(board, game)| {
            let pairing = batch
                .iter()
                .find(|p| p.white == game.white && p.black == game.black)?;
            Some((
                pairing.clone(),
                tournament_match_id(&running.id, round.number, board),
            ))
        })
        .collect()
}

/// Where each seat of a game between two models is asked for its moves.
struct Seats {
    seats: WatchSeats,
    white: (String, Option<String>),
    black: (String, Option<String>),
    white_served: bool,
    black_served: bool,
}

async fn seats_of(state: &AppState, game: &Match) -> Result<Seats, ApiError> {
    let settings = crate::api::effective(state).await?;
    let seats = rbc_ai::play::watch_seats(game.config())
        .ok_or_else(|| ApiError::BadRequest("this match is not two models".into()))?;
    let default = settings.model_url.as_deref();
    Ok(Seats {
        white: seat_target(state, default, &seats.white).await?,
        black: seat_target(state, default, &seats.black).await?,
        white_served: is_knightlm_provider(state, &seats.white).await,
        black_served: is_knightlm_provider(state, &seats.black).await,
        seats,
    })
}

/// One ply of `game`, which ends it when the side to move cannot move.
async fn play_ply(
    seats: Arc<Seats>,
    mut game: Match,
    cancel: Cancellation,
) -> Result<(Match, ModelPly), ApiError> {
    blocking(move || {
        let ((url, key), seat, served) = if game.turn() == shakmaty::Color::White {
            (&seats.white, &seats.seats.white, seats.white_served)
        } else {
            (&seats.black, &seats.seats.black, seats.black_served)
        };
        let provider =
            provider_for(url, seat, true, false, key.as_deref()).map_err(ApiError::BadRequest)?;
        let ply = rbc_ai::play::model_ply(&mut game, &*provider, &seats.seats, served, &cancel)
            .map_err(|failure| ApiError::BadRequest(failure.message))?;
        Ok((game, ply))
    })
    .await?
}

/// A game a step or a run is done with: its result, or none when it stopped
/// before the end, and the tokens it used meanwhile.
struct Ended {
    pairing: Pairing,
    outcome: Option<Outcome>,
    tokens: u64,
}

/// Record `ended` in tournament `id` and save it, rating the round when these
/// games closed it. Returns how many results were recorded.
fn record(db: &rbc_db::Db, id: &str, ended: &[Ended]) -> anyhow::Result<usize> {
    let Some(mut running) = rbc_ai::tournament_store::load(db, id)? else {
        return Ok(0);
    };
    let mut recorded = 0;
    for end in ended {
        match end.outcome {
            Some(outcome) => {
                recorded += usize::from(running.finish(
                    &end.pairing.white,
                    &end.pairing.black,
                    outcome,
                    end.tokens,
                ));
            }
            None => running.charge(end.tokens),
        }
    }
    let closed = running
        .schedule
        .rounds
        .last()
        .filter(|round| recorded > 0 && rbc_ai::tournament::round_is_complete(round));
    match closed {
        Some(round) => {
            let endings: HashMap<String, Option<String>> = db
                .match_endings(&format!("{id}-r{}-", round.number))?
                .into_iter()
                .collect();
            let games = running.round_ratings(|board| {
                endings
                    .get(&tournament_match_id(id, round.number, board))
                    .is_some_and(|ending| ending.as_deref() == Some(PROVIDER_FAILURE))
            });
            rbc_ai::tournament_store::save_closing_round(db, &running, &games)?;
        }
        None => rbc_ai::tournament_store::save(db, &running)?,
    }
    Ok(recorded)
}

/// What a person reads when a game could not go on.
fn said(error: ApiError) -> String {
    match error {
        ApiError::BadRequest(message)
        | ApiError::Upstream(message)
        | ApiError::Conflict(message) => message,
        ApiError::Unavailable(message) => message.into(),
        ApiError::Internal(error) => error.to_string(),
        _ => "the game could not go on".into(),
    }
}

/// What a step, a pause or a run answers with.
#[derive(Default)]
struct Report {
    started: Vec<StartedGame>,
    advanced: usize,
    completed: usize,
    errors: Vec<String>,
}

/// One manual advance: the next games start, and each one already started
/// plays one ply. `lock`, the tournament lock, is let go while the models
/// think, so a slow model holds up no run, Pause or database switch.
async fn step(
    state: &AppState,
    lock: tokio::sync::MutexGuard<'_, ()>,
    running: &mut Running,
    report: &mut Report,
) -> Result<(), ApiError> {
    if running.status == Status::Finished {
        return Ok(());
    }
    if !running.budget.allows_more() {
        report.errors.push("the token budget is spent".into());
        return Ok(());
    }
    let path = state.with_db(|db| Ok(db.path())).await?;
    let batch = running.next_batch();
    // Persist the round before inserting any match. A retry uses the same
    // round and board IDs even if only some inserts succeeded.
    save_tournament(state, running).await?;
    let mut ended = Vec::new();
    let mut moving = Vec::new();
    for (pairing, match_id) in batch_games(running, &batch) {
        let Some(row) = open_match(state, running, &match_id, &pairing).await? else {
            report.started.push(StartedGame {
                white: pairing.white.clone(),
                black: pairing.black.clone(),
                match_id,
            });
            continue;
        };
        let game = stored_game(&row)?;
        match game.result() {
            Some(result) => ended.push(Ended {
                outcome: Some(result.score),
                pairing,
                tokens: 0,
            }),
            None => moving.push((pairing, match_id, row.state_json, game)),
        }
    }
    drop(lock);
    // The games are played at once, as a run plays them, and answered in
    // batch order.
    let cancel = state.tournament_runs.stepping(&running.id);
    let mut playing = tokio::task::JoinSet::new();
    let mut games = Vec::new();
    for (index, (pairing, match_id, read, game)) in moving.into_iter().enumerate() {
        games.push((pairing, match_id, read));
        let (state, cancel) = (state.clone(), cancel.clone());
        playing.spawn(async move {
            let ply = match seats_of(&state, &game).await {
                Ok(seats) => play_ply(Arc::new(seats), game, cancel).await,
                Err(error) => Err(error),
            };
            (index, ply)
        });
    }
    let mut plies = Vec::new();
    while let Some(joined) = playing.join_next().await {
        plies.push(joined.map_err(|error| ApiError::Internal(error.into()))?);
    }
    plies.sort_by_key(|(index, _)| *index);
    let mut moved = Vec::new();
    for ((pairing, match_id, read), (_, ply)) in games.into_iter().zip(plies) {
        match ply {
            Ok((game, ply)) => moved.push((pairing, match_id, read, game, ply)),
            Err(error) => report.errors.push(format!(
                "{} vs {}: {}",
                pairing.white,
                pairing.black,
                said(error)
            )),
        }
    }
    let _action = state.tournament_actions.lock().await;
    if !same_database(state, &path).await? {
        report
            .errors
            .push("another database was opened, so the step was not saved".into());
        return Ok(());
    }
    for (pairing, match_id, read, game, ply) in moved {
        let versus = format!("{} vs {}", pairing.white, pairing.black);
        match save_match_after(state, &match_id, &read, &game).await {
            Ok(()) => {
                report.advanced += 1;
                if let Some(failure) = ply.failure {
                    report.errors.push(format!("{versus}: {}", failure.message));
                }
                ended.push(Ended {
                    outcome: game.result().map(|result| result.score),
                    pairing,
                    tokens: ply.tokens,
                });
            }
            // A run or another step moved this game meanwhile; the provider
            // still spent the tokens.
            Err(ApiError::Conflict(message)) => {
                report.errors.push(format!("{versus}: {message}"));
                ended.push(Ended {
                    outcome: None,
                    pairing,
                    tokens: ply.tokens,
                });
            }
            Err(error) => return Err(error),
        }
    }
    let id = running.id.clone();
    report.completed = state.with_db(move |db| record(db, &id, &ended)).await?;
    *running = load_tournament(state, &running.id).await?;
    Ok(())
}

/// `POST /api/ai/tournaments/{id}/{action}` — `resume` (Run), `pause`, `step`.
pub async fn tournament_action(
    State(state): State<AppState>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let lock = state.tournament_actions.lock().await;
    let mut running = load_tournament(&state, &id).await?;
    let mut report = Report::default();
    match action.as_str() {
        "pause" => {
            running.pause();
            save_tournament(&state, &running).await?;
            state.tournament_runs.stop(&id);
        }
        "resume" if running.status != Status::Finished => {
            if !running.budget.allows_more() {
                return Err(ApiError::Conflict("the token budget is spent".into()));
            }
            running.resume();
            running.last_error = None;
            save_tournament(&state, &running).await?;
            if let Some((run, cancel)) = state.tournament_runs.start(&id) {
                tokio::spawn(run_tournament(state.clone(), id.clone(), run, cancel));
            }
        }
        "resume" => {}
        "step" => {
            if state.tournament_runs.is_playing(&id) {
                return Err(ApiError::Conflict(
                    "the tournament is running; pause it to step it".into(),
                ));
            }
            step(&state, lock, &mut running, &mut report).await?;
        }
        other => return Err(ApiError::BadRequest(format!("unknown action {other}"))),
    }
    let running = shown(&state, running);
    Ok(Json(serde_json::json!({
        "status": running.status.as_str(),
        "started": report.started,
        "advanced": report.advanced,
        "completed": report.completed,
        "errors": report.errors,
        "tournament": running,
    })))
}

/// `PUT /api/ai/tournaments/{id}/budget` — set, raise or clear the token cap,
/// so a tournament paused at its cap can go on. A running tournament stops
/// starting games once it is past a lowered cap.
pub async fn set_token_cap(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<TokenCap>,
) -> Result<Json<Running>, ApiError> {
    if body.max_tokens == Some(0) {
        return Err(ApiError::BadRequest(
            "a token cap must be more than zero".into(),
        ));
    }
    let _action = state.tournament_actions.lock().await;
    let mut running = load_tournament(&state, &id).await?;
    running.budget.max_tokens = body.max_tokens;
    save_tournament(&state, &running).await?;
    Ok(Json(shown(&state, running)))
}

// --- the runner ------------------------------------------------------------

/// Play tournament `id` until it finishes, is paused, spends its budget or
/// fails, or another database is opened. A failure pauses it and says why.
async fn run_tournament(state: AppState, id: String, run: u64, cancel: Cancellation) {
    let failure = drive(&state, &id, &cancel).await.err();
    cancel.cancel();
    let _action = state.tournament_actions.lock().await;
    if let Some(error) = failure {
        let message = said(error);
        let noted = load_tournament(&state, &id).await.map(|mut running| {
            running.pause();
            running.last_error = Some(message);
            running
        });
        if let Err(error) = match noted {
            Ok(running) => save_tournament(&state, &running).await,
            Err(error) => Err(error),
        } {
            eprintln!("rbc: tournament {id} stopped and could not say why: {error:?}");
        }
    }
    state.tournament_runs.end(&id, run);
}

/// A game a run finished playing.
struct Played {
    end: Ended,
    match_id: String,
    failed: Option<ApiError>,
}

async fn drive(state: &AppState, id: &str, cancel: &Cancellation) -> Result<(), ApiError> {
    let path = state.with_db(|db| Ok(db.path())).await?;
    let mut playing = tokio::task::JoinSet::new();
    let mut in_flight: Vec<String> = Vec::new();
    loop {
        {
            let _action = state.tournament_actions.lock().await;
            let started = if cancel.is_cancelled() {
                Vec::new()
            } else {
                open_games(state, id, &path, &in_flight, cancel).await?
            };
            if started.is_empty() && playing.is_empty() {
                cancel.cancel();
                return Ok(());
            }
            for (pairing, match_id) in started {
                in_flight.push(match_id.clone());
                playing.spawn(play_game(
                    state.clone(),
                    pairing,
                    match_id,
                    path.clone(),
                    cancel.clone(),
                ));
            }
        }
        let Some(joined) = playing.join_next().await else {
            continue;
        };
        let played = joined.map_err(|error| ApiError::Internal(error.into()))?;
        in_flight.retain(|match_id| *match_id != played.match_id);
        let _action = state.tournament_actions.lock().await;
        if !same_database(state, &path).await? {
            cancel.cancel();
            continue;
        }
        let id = id.to_owned();
        state
            .with_db(move |db| record(db, &id, std::slice::from_ref(&played.end)))
            .await?;
        if let Some(error) = played.failed {
            return Err(error);
        }
    }
}

/// Whether the database the run started on is still the open one. Opening
/// another takes the tournament lock, which the caller holds.
async fn same_database(state: &AppState, path: &str) -> Result<bool, ApiError> {
    Ok(state.with_db(|db| Ok(db.path())).await? == path)
}

/// The games a run may start now, their matches made: the open round's next
/// ones up to the tournament's concurrency, less those in flight. None once
/// the tournament is paused, finished or out of budget, or another database
/// is open.
async fn open_games(
    state: &AppState,
    id: &str,
    path: &str,
    in_flight: &[String],
    cancel: &Cancellation,
) -> Result<Vec<(Pairing, String)>, ApiError> {
    if !same_database(state, path).await? {
        cancel.cancel();
        return Ok(Vec::new());
    }
    let mut running = load_tournament(state, id).await?;
    if !running.can_start() {
        return Ok(Vec::new());
    }
    let batch = running.next_batch();
    save_tournament(state, &running).await?;
    let mut games = Vec::new();
    for (pairing, match_id) in batch_games(&running, &batch) {
        if !in_flight.contains(&match_id) {
            open_match(state, &running, &match_id, &pairing).await?;
            games.push((pairing, match_id));
        }
    }
    Ok(games)
}

async fn play_game(
    state: AppState,
    pairing: Pairing,
    match_id: String,
    path: String,
    cancel: Cancellation,
) -> Played {
    let mut tokens = 0;
    let played = play_to_end(&state, &match_id, &path, &cancel, &mut tokens).await;
    let (outcome, failed) = match played {
        Ok(outcome) => (outcome, None),
        Err(error) => (None, Some(error)),
    };
    Played {
        end: Ended {
            pairing,
            outcome,
            tokens,
        },
        match_id,
        failed,
    }
}

/// Play a game ply by ply until it ends, or `cancel` stops it. Each ply is
/// saved under the tournament lock, and only while the run is live and its
/// database open.
async fn play_to_end(
    state: &AppState,
    match_id: &str,
    path: &str,
    cancel: &Cancellation,
    tokens: &mut u64,
) -> Result<Option<Outcome>, ApiError> {
    let row = stored_match(state, match_id).await?;
    let mut game = stored_game(&row)?;
    let mut read = row.state_json;
    let seats = match game.result() {
        Some(result) => return Ok(Some(result.score)),
        None => Arc::new(seats_of(state, &game).await?),
    };
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let (next, ply) = match play_ply(seats.clone(), game.clone(), cancel.clone()).await {
            Ok(played) => played,
            Err(_) if cancel.is_cancelled() => return Ok(None),
            Err(error) => return Err(error),
        };
        *tokens += ply.tokens;
        let _action = state.tournament_actions.lock().await;
        if cancel.is_cancelled() || !same_database(state, path).await? {
            cancel.cancel();
            return Ok(None);
        }
        save_match_after(state, match_id, &read, &next).await?;
        read = serde_json::to_string(&next.snapshot())?;
        game = next;
        if let Some(result) = game.result() {
            return Ok(Some(result.score));
        }
    }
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
