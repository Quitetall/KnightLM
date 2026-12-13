mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use common::state;
use rusty_brick_chess::{
    api::{ApiError, AppState},
    domain_api,
};
use serde_json::{Value, json};

fn seat(model: &str) -> Value {
    json!({"provider": "fixture", "model": model})
}

async fn create_from(state: &AppState, body: Value) -> Result<Value, ApiError> {
    let body = serde_json::from_value(body).unwrap();
    domain_api::create_tournament(State(state.clone()), Json(body))
        .await
        .map(|Json(running)| serde_json::to_value(running).unwrap())
}

async fn create(state: &AppState) -> String {
    let created = create_from(
        state,
        json!({
            "name": "Retry fixture",
            "format": "double-round-robin",
            "competitors": [seat("One"), seat("Two")],
        }),
    )
    .await
    .unwrap();
    created["id"].as_str().unwrap().to_owned()
}

async fn create_with(
    state: &AppState,
    competitors: usize,
    concurrency: u32,
) -> Result<rbc_ai::tournament::Running, ApiError> {
    let competitors: Vec<Value> = (0..competitors).map(|i| seat(&format!("M{i}"))).collect();
    let body = serde_json::from_value(json!({
        "name": "Bounds",
        "format": "double-round-robin",
        "competitors": competitors,
        "concurrency": concurrency,
    }))
    .unwrap();
    domain_api::create_tournament(State(state.clone()), Json(body))
        .await
        .map(|Json(running)| running)
}

#[tokio::test]
async fn a_tournament_has_at_most_64_competitors_and_8_games_at_once() {
    let state = state();
    assert!(matches!(
        create_with(&state, 65, 1).await,
        Err(ApiError::BadRequest(_))
    ));
    assert!(create_with(&state, 64, 1).await.is_ok());
    let running = create_with(&state, 2, 1000).await.unwrap();
    assert_eq!(running.concurrency, 8);
}

#[tokio::test]
async fn a_new_tournament_waits_and_takes_only_distinct_known_seats() {
    let state = state();
    let body = |competitors: Value| json!({"name": "Cup", "format": "swiss", "rounds": 2, "competitors": competitors, "max_tokens": 500});
    let created = create_from(&state, body(json!([seat("A"), seat("B")])))
        .await
        .unwrap();
    assert_eq!(created["status"], "Paused", "nothing plays until Run");
    assert_eq!(
        created["schedule"]["format"],
        json!({"Swiss": {"rounds": 2}})
    );
    assert_eq!(created["budget"]["max_tokens"], 500);
    assert_eq!(
        created["schedule"]["entrants"][0]["seat"],
        seat("A"),
        "the seat travels whole"
    );
    for refused in [
        json!([seat("A"), seat("A")]),
        json!([seat("A"), {"provider": " ", "model": "B"}]),
        json!([seat("A"), {"provider": "provider:nobody", "model": "B"}]),
    ] {
        let error = create_from(&state, body(refused.clone())).await;
        assert!(error.is_err(), "{refused}");
    }
    let mut no_rounds = body(json!([seat("A"), seat("B")]));
    no_rounds["rounds"] = json!(0);
    assert!(create_from(&state, no_rounds).await.is_err());
}

async fn act(state: &AppState, id: &str, action: &str) -> Result<Value, ApiError> {
    domain_api::tournament_action(State(state.clone()), Path((id.into(), action.into())))
        .await
        .map(|Json(answer)| answer)
}

async fn step(state: &AppState, id: &str) -> Value {
    act(state, id, "step").await.unwrap()
}

#[tokio::test]
async fn retry_and_concurrent_steps_reuse_the_stored_match() {
    let state = state();
    let id = create(&state).await;
    let (first, second) = tokio::join!(step(&state, &id), step(&state, &id));
    assert_eq!(
        first["started"].as_array().unwrap().len() + second["started"].as_array().unwrap().len(),
        1
    );
    let matches = state.db.ai_matches(200).unwrap();
    assert_eq!(matches.len(), 1);
    let original = &matches[0];
    let game: rbc_ai::game::MatchSnapshot = serde_json::from_str(&original.state_json).unwrap();
    assert!(game.moves.is_empty());
    assert!(!original.pgn.is_empty());

    // Reloaded action state can retry after an interrupted request.
    let restarted = AppState {
        tournament_actions: Default::default(),
        ..state.clone()
    };
    let reply = step(&restarted, &id).await;
    assert!(reply["started"].as_array().unwrap().is_empty());
    assert_eq!(reply["errors"].as_array().unwrap().len(), 1);
    let retried = state.db.ai_matches(200).unwrap();
    assert_eq!(retried.len(), 1);
    assert_eq!(retried[0].id, original.id);
    assert_eq!(retried[0].state_json, original.state_json);

    // Tournament ownership prevents a stale Play control from resetting it.
    assert!(
        domain_api::watch_reset(State(state.clone()), Path(original.id.clone()))
            .await
            .is_err()
    );
    assert_eq!(
        state.db.ai_match(&original.id).unwrap().unwrap().state_json,
        original.state_json
    );
}

#[tokio::test]
async fn reset_clears_the_ended_marker_when_a_match_reopens() {
    let state = state();
    let body = serde_json::from_value(serde_json::json!({
        "config": rbc_ai::game::MatchConfig::default(),
    }))
    .unwrap();
    let created = domain_api::create_match(State(state.clone()), Json(body))
        .await
        .unwrap()
        .0;
    let id = created.id;
    let resign = serde_json::from_value(serde_json::json!({"color":"white"})).unwrap();
    let resigned = domain_api::resign_match(State(state.clone()), Path(id.clone()), Json(resign))
        .await
        .unwrap();
    assert_eq!(
        resigned.0.result.map(|result| result.score),
        Some(rbc_ai::tournament::Outcome::Black)
    );
    assert!(state.db.ai_match(&id).unwrap().unwrap().ended.is_some());
    let reset = domain_api::watch_reset(State(state.clone()), Path(id.clone()))
        .await
        .unwrap();
    assert!(reset.0.view.moves.is_empty());
    let row = state.db.ai_match(&id).unwrap().unwrap();
    assert!(row.ended.is_none());
    assert!(row.result_json.is_none());
}

async fn detail(state: &AppState, id: &str) -> Value {
    domain_api::get_tournament(State(state.clone()), Path(id.into()))
        .await
        .unwrap()
        .0
}

/// The Play page reads these answers as rbc-wire's types, so a field renamed
/// on the server fails here rather than as an empty tournament screen.
#[tokio::test]
async fn the_tournament_answers_read_as_the_frontend_reads_them() {
    let state = state();
    let id = create(&state).await;
    let stepped: rbc_wire::TournamentStep =
        serde_json::from_value(step(&state, &id).await).unwrap();
    assert_eq!(stepped.started.len(), 1);
    assert_eq!(stepped.tournament.status, "Paused");
    let Json(list) = domain_api::list_tournaments(State(state.clone()))
        .await
        .unwrap();
    let rows: Vec<rbc_wire::TournamentRow> =
        serde_json::from_value(serde_json::to_value(list).unwrap()).unwrap();
    assert_eq!(rows[0].id, id);
    let detail: rbc_wire::TournamentDetail =
        serde_json::from_value(detail(&state, &id).await).unwrap();
    let first = &detail.tournament.schedule.rounds[0].games[0];
    assert_eq!(first.white, stepped.started[0].white);
    assert_eq!(first.outcome, None);
    assert_eq!(
        detail.matches,
        [vec![Some(rbc_wire::TournamentMatch {
            id: stepped.started[0].match_id.clone(),
            termination: None,
        })]]
    );
    assert_eq!(detail.tournament.budget.max_tokens, None);
    assert_eq!(
        detail.tournament.schedule.entrants[0]
            .seat
            .as_ref()
            .unwrap()
            .model,
        "One"
    );
}

#[test]
fn the_leaderboard_and_the_metrics_read_as_the_frontend_reads_them() {
    let row = rbc_ai::ratings::LeaderboardRow {
        competitor: "llm:fixture:One:v1".into(),
        rating: 1500.0,
        deviation: 300.0,
        volatility: 0.06,
        conservative: 900.0,
        games: 2,
        period: 1,
        last_change: Some(-12.5),
    };
    let read: Vec<rbc_wire::LeaderboardRow> =
        serde_json::from_value(serde_json::to_value(vec![row]).unwrap()).unwrap();
    assert_eq!(
        (read[0].conservative, read[0].last_change),
        (900.0, Some(-12.5))
    );
    let metrics = rbc_ai::ratings::ModelMetrics {
        model: "fixture".into(),
        turns: 3,
        errors: 1,
        average_latency_ms: 250.0,
        plies: 4,
        clean_plies: 2,
        legal_rate: Some(0.5),
        ..Default::default()
    };
    let read: Vec<rbc_wire::ModelMetrics> =
        serde_json::from_value(serde_json::to_value(vec![metrics]).unwrap()).unwrap();
    assert_eq!(
        (
            read[0].turns,
            read[0].errors,
            read[0].plies,
            read[0].legal_rate
        ),
        (3, 1, 4, Some(0.5))
    );
}

// --- the runner, against a fake model endpoint ------------------------------

/// A fake OpenAI-compatible endpoint. Every model plays the fool's mate
/// (1. f3 e5 2. g4 Qh4#, so Black wins in four plies) where it can and the
/// first legal move otherwise, except `illegal`, which only answers an
/// impossible move, and `broken`, whose key is refused. Each answer reports
/// 44 tokens and comes `delay` ms late.
#[derive(Clone)]
struct Fake {
    delay: Arc<AtomicU64>,
}

async fn fake_chat(State(fake): State<Fake>, Json(body): Json<Value>) -> Response {
    tokio::time::sleep(Duration::from_millis(fake.delay.load(Ordering::Relaxed))).await;
    let model = body["model"].as_str().unwrap_or_default().to_owned();
    if model == "broken" {
        let refused = json!({"error": {"message": "bad key", "type": "authentication_error"}});
        return (StatusCode::UNAUTHORIZED, Json(refused)).into_response();
    }
    let system = body["messages"][0]["content"].as_str().unwrap_or_default();
    let field = |name: &str| {
        system
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let legal = field("Legal moves:");
    let legal: Vec<&str> = legal.split_whitespace().collect();
    let fen = field("FEN:");
    let fools = match (fen.split_whitespace().last(), field("Your side:").as_str()) {
        (Some("1"), "white") => "f3",
        (Some("1"), "black") => "e5",
        (Some("2"), "white") => "g4",
        (Some("2"), "black") => "Qh4#",
        _ => "",
    };
    let answer = if model == "illegal" {
        "Qh9"
    } else if legal.contains(&fools) {
        fools
    } else {
        legal.first().copied().unwrap_or("e4")
    };
    Json(json!({
        "id": "c1", "object": "chat.completion", "model": model,
        "choices": [{"index": 0, "message": {"role": "assistant", "content": answer}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 40, "completion_tokens": 4, "total_tokens": 44}
    }))
    .into_response()
}

/// A state whose default model is the fake, and the fake's delay.
async fn with_fake(state: AppState) -> (AppState, Arc<AtomicU64>) {
    let delay = Arc::new(AtomicU64::new(0));
    let app = axum::Router::new()
        .route("/v1/chat/completions", axum::routing::post(fake_chat))
        .with_state(Fake {
            delay: delay.clone(),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        AppState {
            model_url: Some(url),
            ..state
        },
        delay,
    )
}

async fn round_robin(state: &AppState, white: &str, black: &str, cap: Option<u64>) -> String {
    let created = create_from(
        state,
        json!({
            "name": "Runner cup",
            "format": "double-round-robin",
            "competitors": [seat(white), seat(black)],
            "concurrency": 1,
            "max_tokens": cap,
        }),
    )
    .await
    .unwrap();
    created["id"].as_str().unwrap().to_owned()
}

/// The tournament once its status is `status`, waiting up to ten seconds.
async fn reaches(state: &AppState, id: &str, status: &str) -> Value {
    for _ in 0..500 {
        let now = detail(state, id).await;
        if now["tournament"]["status"] == status {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{id} never became {status}: {}", detail(state, id).await);
}

/// The plies match `id` has, once it has at least `least`, waiting up to five
/// seconds.
async fn plies_once(state: &AppState, id: &str, least: usize) -> usize {
    for _ in 0..500 {
        if state.db.ai_match(id).unwrap().is_some() && plies(state, id) >= least {
            return plies(state, id);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{id} never had {least} plies");
}

fn plies(state: &AppState, id: &str) -> usize {
    let row = state.db.ai_match(id).unwrap().unwrap();
    let game: rbc_ai::game::MatchSnapshot = serde_json::from_str(&row.state_json).unwrap();
    game.moves.len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_plays_a_tournament_to_the_end_and_rates_every_round() {
    let (state, _) = with_fake(state()).await;
    let id = round_robin(&state, "Ann", "Bob", None).await;
    let started = act(&state, &id, "resume").await.unwrap();
    assert_eq!(started["status"], "running");

    let done = reaches(&state, &id, "Finished").await;
    let games: Vec<&Value> = done["tournament"]["schedule"]["rounds"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|round| round["games"].as_array().unwrap())
        .collect();
    assert_eq!(games.len(), 2);
    assert!(games.iter().all(|game| game["outcome"] == "Black"));
    assert_eq!(done["matches"][1][0]["termination"], "checkmate");
    assert_eq!(done["tournament"]["budget"]["spent_tokens"], 2 * 4 * 44);
    for standing in done["standings"].as_array().unwrap() {
        assert_eq!(standing["points"], 1.0, "{standing}");
    }

    // Each round closed a period of its own, and the leaderboard shows both.
    let ledger = state.db.rating_ledger().unwrap();
    let periods: std::collections::BTreeSet<i64> = ledger.iter().map(|row| row.period).collect();
    assert_eq!(periods.len(), 2, "{ledger:?}");
    let (status, board) = common::call(&state, "GET", "/api/ai/ratings", None).await;
    assert_eq!(status, StatusCode::OK);
    let board: Vec<rbc_wire::LeaderboardRow> = serde_json::from_value(board).unwrap();
    let mut rated: Vec<(String, i64)> = board
        .iter()
        .map(|row| (row.competitor.clone(), row.games))
        .collect();
    rated.sort();
    assert_eq!(
        rated,
        [
            ("llm:fixture:Ann".to_string(), 2),
            ("llm:fixture:Bob".to_string(), 2)
        ]
    );
    let (status, rebuilt) = common::call(&state, "POST", "/api/ai/ratings/rebuild", None).await;
    assert_eq!(status, StatusCode::OK);
    let rebuilt: Vec<rbc_wire::LeaderboardRow> = serde_json::from_value(rebuilt).unwrap();
    assert_eq!(
        rebuilt.iter().map(|r| r.rating).collect::<Vec<_>>(),
        board.iter().map(|r| r.rating).collect::<Vec<_>>(),
        "a rebuild agrees with the periods as they closed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_stops_the_run_and_step_then_advances_by_hand() {
    let (state, delay) = with_fake(state()).await;
    delay.store(100, Ordering::Relaxed);
    let id = round_robin(&state, "Ann", "Bob", None).await;
    act(&state, &id, "resume").await.unwrap();
    assert!(
        matches!(act(&state, &id, "step").await, Err(ApiError::Conflict(_))),
        "Step waits for Pause"
    );
    let first = format!("{id}-r1-b1");
    plies_once(&state, &first, 1).await;
    let paused = act(&state, &id, "pause").await.unwrap();
    assert_eq!(paused["status"], "paused");
    let at_pause = plies(&state, &first);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(plies(&state, &first), at_pause, "nothing moves once paused");
    assert!(at_pause < 4, "the game did not finish first");

    let stepped = step(&state, &id).await;
    assert_eq!(stepped["advanced"], 1);
    assert_eq!(plies(&state, &first), at_pause + 1);

    delay.store(0, Ordering::Relaxed);
    act(&state, &id, "resume").await.unwrap();
    reaches(&state, &id, "Finished").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_that_cannot_move_loses_and_a_failed_provider_forfeits_unrated() {
    let (state, _) = with_fake(state()).await;
    // Round 1: `broken` has White and its provider refuses the key. Round 2:
    // `illegal` has White and never gives a legal move.
    let id = round_robin(&state, "broken", "illegal", None).await;
    act(&state, &id, "resume").await.unwrap();
    let done = reaches(&state, &id, "Finished").await;
    let rounds = done["tournament"]["schedule"]["rounds"].as_array().unwrap();
    assert_eq!(rounds[0]["games"][0]["white"], "llm:fixture:broken");
    assert_eq!(rounds[0]["games"][0]["outcome"], "Black");
    assert_eq!(done["matches"][0][0]["termination"], "provider failure");
    assert_eq!(rounds[1]["games"][0]["outcome"], "Black");
    assert_eq!(done["matches"][1][0]["termination"], "illegal move");
    assert_eq!(
        done["tournament"]["budget"]["spent_tokens"],
        3 * 44,
        "the three illegal attempts"
    );

    // Only the game a model lost at the board is rated.
    let ledger = state.db.rating_ledger().unwrap();
    assert_eq!(ledger.len(), 2, "{ledger:?}");
    let won = ledger
        .iter()
        .find(|row| row.competitor == "llm:fixture:broken")
        .unwrap();
    assert_eq!(won.score, 1.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_budget_pauses_at_its_cap_and_refuses_another_run() {
    let (state, _) = with_fake(state()).await;
    let id = round_robin(&state, "Ann", "Bob", Some(100)).await;
    act(&state, &id, "resume").await.unwrap();
    let paused = reaches(&state, &id, "Paused").await;
    assert_eq!(paused["tournament"]["budget"]["spent_tokens"], 4 * 44);
    let decided = paused["tournament"]["schedule"]["rounds"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|round| round["games"].as_array().unwrap())
        .filter(|game| !game["outcome"].is_null())
        .count();
    assert_eq!(decided, 1, "the game that crossed the cap finished");
    assert!(matches!(
        act(&state, &id, "resume").await,
        Err(ApiError::Conflict(_))
    ));
    let stepped = step(&state, &id).await;
    assert!(stepped["started"].as_array().unwrap().is_empty());
    assert_eq!(stepped["errors"][0], "the token budget is spent");

    // Raising the cap lets it go on; clearing it lets it finish.
    let budget = format!("/api/ai/tournaments/{id}/budget");
    let (status, _) = common::call(&state, "PUT", &budget, Some(json!({"max_tokens": 0}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, raised) =
        common::call(&state, "PUT", &budget, Some(json!({"max_tokens": 1000}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(raised["budget"]["max_tokens"], 1000);
    let (status, cleared) = common::call(&state, "PUT", &budget, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared["budget"]["max_tokens"], Value::Null);
    act(&state, &id, "resume").await.unwrap();
    let done = reaches(&state, &id, "Finished").await;
    assert_eq!(done["tournament"]["budget"]["spent_tokens"], 2 * 4 * 44);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn step_lets_go_of_the_tournament_lock_while_a_model_thinks() {
    let (state, delay) = with_fake(state()).await;
    let id = round_robin(&state, "Ann", "Bob", None).await;
    // Another name: two tournaments named alike in one millisecond share an id.
    let other = create_from(
        &state,
        json!({"name": "Other cup", "format": "double-round-robin",
               "competitors": [seat("Cy"), seat("Di")]}),
    )
    .await
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(id, other);
    step(&state, &id).await;
    delay.store(1500, Ordering::Relaxed);
    let stepping = tokio::spawn({
        let (state, id) = (state.clone(), id.clone());
        async move { step(&state, &id).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let paused = tokio::time::timeout(Duration::from_millis(700), act(&state, &other, "pause"))
        .await
        .expect("another tournament's Pause waits for no model");
    assert_eq!(paused.unwrap()["status"], "paused");
    let stepped = stepping.await.unwrap();
    assert_eq!(stepped["advanced"], 1, "{stepped}");
    assert_eq!(plies(&state, &format!("{id}-r1-b1")), 1);
}

/// Four models, two games a round, both played at once.
async fn two_boards(state: &AppState) -> String {
    let created = create_from(
        state,
        json!({
            "name": "Quad cup",
            "format": "double-round-robin",
            "competitors": [seat("Ann"), seat("Bob"), seat("Cy"), seat("Di")],
            "concurrency": 2,
        }),
    )
    .await
    .unwrap();
    created["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_plays_its_games_at_once() {
    let (state, delay) = with_fake(state()).await;
    let id = two_boards(&state).await;
    assert_eq!(
        step(&state, &id).await["started"].as_array().unwrap().len(),
        2
    );
    delay.store(800, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let stepped = step(&state, &id).await;
    let took = started.elapsed();
    eprintln!("a step of two games at 800 ms a ply took {took:?}");
    assert_eq!(stepped["advanced"], 2, "{stepped}");
    assert!(
        took < Duration::from_millis(1400),
        "the games took turns: {took:?}"
    );
    for board in ["b1", "b2"] {
        assert_eq!(plies(&state, &format!("{id}-r1-{board}")), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_stops_a_step_in_flight() {
    let (state, delay) = with_fake(state()).await;
    let id = two_boards(&state).await;
    step(&state, &id).await;
    delay.store(5000, Ordering::Relaxed);
    let stepping = tokio::spawn({
        let (state, id) = (state.clone(), id.clone());
        async move { step(&state, &id).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let paused = act(&state, &id, "pause").await.unwrap();
    assert_eq!(paused["status"], "paused");
    let stepped = tokio::time::timeout(Duration::from_millis(2000), stepping)
        .await
        .expect("the step stopped at Pause")
        .unwrap();
    assert_eq!(stepped["advanced"], 0, "{stepped}");
    for board in ["b1", "b2"] {
        assert_eq!(plies(&state, &format!("{id}-r1-{board}")), 0);
    }

    delay.store(0, Ordering::Relaxed);
    assert_eq!(step(&state, &id).await["advanced"], 2, "a later step plays");
}

#[tokio::test]
async fn a_tournament_stored_running_with_nothing_playing_it_reads_as_paused() {
    let state = state();
    let id = create(&state).await;
    let mut running = rbc_ai::tournament_store::load(&state.db, &id)
        .unwrap()
        .unwrap();
    running.resume();
    rbc_ai::tournament_store::save(&state.db, &running).unwrap();
    let Json(list) = domain_api::list_tournaments(State(state.clone()))
        .await
        .unwrap();
    assert_eq!(list[0].status, rbc_ai::tournament::Status::Paused);
    assert_eq!(detail(&state, &id).await["tournament"]["status"], "Paused");
    assert_eq!(
        step(&state, &id).await["started"].as_array().unwrap().len(),
        1
    );
}

async fn open_database(state: &AppState, create: bool, name: &str) {
    let body = Json(serde_json::from_value(json!({ "name": name })).unwrap());
    let answer = if create {
        rusty_brick_chess::api::create_database(State(state.clone()), body).await
    } else {
        rusty_brick_chess::api::switch_database(State(state.clone()), body).await
    };
    assert!(answer.is_ok(), "{name}: {:?}", answer.err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_stops_without_writing_when_another_database_opens() {
    let dir = std::env::temp_dir().join(format!("rbc-tournament-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = rbc_db::Db::open(dir.join("first.db").to_str().unwrap()).unwrap();
    let (state, delay) = with_fake(AppState::new(db, dir.clone(), dir.clone())).await;
    delay.store(100, Ordering::Relaxed);
    let id = round_robin(&state, "Ann", "Bob", None).await;
    act(&state, &id, "resume").await.unwrap();
    let first = format!("{id}-r1-b1");
    plies_once(&state, &first, 1).await;

    open_database(&state, true, "second").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        state.db.ai_matches(10).unwrap().is_empty(),
        "nothing of the run reached the other database"
    );

    open_database(&state, false, "first").await;
    let at_switch = plies(&state, &first);
    assert!(at_switch < 4, "the game did not finish first");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(plies(&state, &first), at_switch, "the run stopped");
    assert_eq!(detail(&state, &id).await["tournament"]["status"], "Paused");

    delay.store(0, Ordering::Relaxed);
    act(&state, &id, "resume").await.unwrap();
    reaches(&state, &id, "Finished").await;
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tournaments of one name made at once each keep their own id; none
/// overwrites another made in the same millisecond.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tournaments_made_at_once_with_one_name_are_all_kept() {
    let state = state();
    let made: Vec<_> = (0..20)
        .map(|_| {
            let state = state.clone();
            tokio::spawn(async move { create(&state).await })
        })
        .collect();
    let mut ids = std::collections::BTreeSet::new();
    for made in made {
        ids.insert(made.await.unwrap());
    }
    assert_eq!(ids.len(), 20, "{ids:?}");
    let stored = state.db.tournaments().unwrap();
    assert_eq!(stored.len(), 20);
}
