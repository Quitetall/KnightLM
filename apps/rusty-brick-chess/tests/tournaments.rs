mod common;

use axum::{
    Json,
    extract::{Path, State},
};
use common::state;
use rusty_brick_chess::{api::AppState, domain_api};

async fn create(state: &AppState) -> String {
    let body = serde_json::from_value(serde_json::json!({
        "name": "Retry fixture",
        "format": "double-round-robin",
        "competitors": ["llm:fixture:One:v1", "llm:fixture:Two:v1"],
    }))
    .unwrap();
    domain_api::create_tournament(State(state.clone()), Json(body))
        .await
        .unwrap()
        .0
        .id
}

async fn create_with(
    state: &AppState,
    competitors: usize,
    concurrency: u32,
) -> Result<rbc_ai::tournament::Running, rusty_brick_chess::api::ApiError> {
    let competitors: Vec<String> = (0..competitors)
        .map(|i| format!("llm:fixture:M{i}:v1"))
        .collect();
    let body = serde_json::from_value(serde_json::json!({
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
        Err(rusty_brick_chess::api::ApiError::BadRequest(_))
    ));
    assert!(create_with(&state, 64, 1).await.is_ok());
    let running = create_with(&state, 2, 1000).await.unwrap();
    assert_eq!(running.concurrency, 8);
}

async fn step(state: &AppState, id: &str) -> serde_json::Value {
    domain_api::tournament_action(State(state.clone()), Path((id.to_string(), "step".into())))
        .await
        .unwrap()
        .0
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

/// The Play page reads these answers as rbc-wire's types, so a field renamed
/// on the server fails here rather than as an empty tournament screen.
#[tokio::test]
async fn the_tournament_answers_read_as_the_frontend_reads_them() {
    let state = state();
    let id = create(&state).await;
    let stepped: rbc_wire::TournamentStep =
        serde_json::from_value(step(&state, &id).await).unwrap();
    assert_eq!(stepped.started.len(), 1);
    let Json(list) = domain_api::list_tournaments(State(state.clone()))
        .await
        .unwrap();
    let rows: Vec<rbc_wire::TournamentRow> =
        serde_json::from_value(serde_json::to_value(list).unwrap()).unwrap();
    assert_eq!(rows[0].id, id);
    let Json(detail) = domain_api::get_tournament(State(state.clone()), Path(id))
        .await
        .unwrap();
    let detail: rbc_wire::TournamentDetail = serde_json::from_value(detail).unwrap();
    let first = &detail.tournament.schedule.rounds[0].games[0];
    assert_eq!(first.white, stepped.started[0].white);
    assert_eq!(first.outcome, None);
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
        last_change: None,
    };
    let read: Vec<rbc_wire::LeaderboardRow> =
        serde_json::from_value(serde_json::to_value(vec![row]).unwrap()).unwrap();
    assert_eq!(read[0].conservative, 900.0);
    let metrics = rbc_ai::ratings::ModelMetrics {
        model: "fixture".into(),
        turns: 3,
        legal_rate: Some(0.5),
        ..Default::default()
    };
    let read: Vec<rbc_wire::ModelMetrics> =
        serde_json::from_value(serde_json::to_value(vec![metrics]).unwrap()).unwrap();
    assert_eq!((read[0].turns, read[0].legal_rate), (3, Some(0.5)));
}
