//! Match routes for two people at one board: a draw by agreement or by a
//! claimed repetition (`/draw`) and losing on time (`/tick`).

mod common;

use axum::http::StatusCode;
use common::{call, new_match, state};
use serde_json::{Value, json};

fn person(name: &str) -> Value {
    json!({"kind": "human", "name": name})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_people_can_agree_a_draw_once() {
    let state = state();
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black")}),
    )
    .await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "1/2-1/2");
    assert_eq!(game["result"]["termination"], "agreement");
    let (status, body) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threefold_repetition_is_claimed_through_draw() {
    let state = state();
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black")}),
    )
    .await;
    let mut game = Value::Null;
    for (ply, mv) in ["g1f3", "g8f6", "f3g1", "f6g8"]
        .iter()
        .cycle()
        .take(8)
        .enumerate()
    {
        let path = format!("/api/ai/matches/{id}/move");
        let (status, body) = call(&state, "POST", &path, Some(json!({"mv": mv}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // The start position stands again after ply 4 and ply 8.
        assert_eq!(
            body["can_claim_draw"],
            ply == 7,
            "after ply {}: {body}",
            ply + 1
        );
        game = body;
    }
    assert!(
        game["result"].is_null(),
        "a person's game is not ended by a threefold"
    );
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "1/2-1/2");
    assert_eq!(game["result"]["termination"], "threefold repetition");
    assert_eq!(game["can_claim_draw"], false);
    let stored = state.db.ai_match(&id).unwrap().unwrap();
    assert_eq!(stored.termination.as_deref(), Some("threefold repetition"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_finished_game_cannot_be_resigned() {
    let state = state();
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black")}),
    )
    .await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    let resign = Some(json!({"color": "white"}));
    let path = format!("/api/ai/matches/{id}/resign");
    let (status, body) = call(&state, "POST", &path, resign.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (_, game) = call(&state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    assert_eq!(game["result"]["termination"], "agreement", "{game}");
    let stored = state.db.ai_match(&id).unwrap().unwrap();
    assert_eq!(stored.termination.as_deref(), Some("agreement"));

    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black")}),
    )
    .await;
    let path = format!("/api/ai/matches/{id}/resign");
    let (status, game) = call(&state, "POST", &path, resign.clone()).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "0-1");
    let (status, body) = call(&state, "POST", &path, resign).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_match_with_a_bad_start_or_another_ruleset_is_refused() {
    let state = state();
    let config = |fen: &str, ruleset: &str| {
        json!({"config": {
            "start_fen": fen, "ruleset": ruleset,
            "white": person("White"), "black": person("Black"),
            "max_plies": 300, "rated": false,
        }})
    };
    let start = knightlm_core::state::START_FEN;
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(config("not a fen", "standard-v1")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("invalid start FEN"), "{body}");
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(config(start, "atomic-v1")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(config(start, "standard-v1")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chess960_game_is_for_people_and_engines_and_castles_its_way() {
    let state = state();
    let fen = "4k3/8/8/8/8/8/8/RK6 w Q - 0 1";
    let create = |white: Value, rated: bool| {
        json!({"config": {
            "start_fen": fen, "ruleset": "chess960-v1",
            "white": white, "black": person("Black"),
            "max_plies": 300, "rated": rated,
        }})
    };
    let model = json!({"kind": "model", "provider": "local:rbc-test-bot", "model": "rbc-test-bot"});
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(create(model, false)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body.to_string().contains("models play standard chess only"),
        "{body}"
    );
    let engine = json!({"kind": "engine", "elo": 1500});
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(create(engine, true)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("not rated"), "{body}");

    let (status, game) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(create(person("White"), false)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["ruleset"], "chess960-v1");
    let path = format!("/api/ai/matches/{}/move", game["id"].as_str().unwrap());
    let (status, game) = call(&state, "POST", &path, Some(json!({"mv": "b1a1"}))).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["moves"][0]["san"], "O-O-O", "{game}");
    assert!(
        game["fen"]
            .as_str()
            .unwrap()
            .starts_with("4k3/8/8/8/8/8/8/2KR4 b"),
        "{game}"
    );
    assert!(
        game["pgn"]
            .as_str()
            .unwrap()
            .contains("[Variant \"Chess960\"]"),
        "{game}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draw_cannot_be_agreed_with_an_engine() {
    let state = state();
    let engine = json!({"kind": "engine", "elo": 1500});
    let id = new_match(&state, json!({"white": person("You"), "black": engine})).await;
    let (status, body) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("two people"), "{body}");
    let (_, game) = call(&state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    assert!(game["result"].is_null(), "{game}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tick_ends_the_game_when_the_side_to_move_runs_out_of_time() {
    let state = state();
    let tiny = json!({"initial_ms": 30, "increment_ms": 0});
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black"), "time_control": tiny}),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "0-1", "{game}");
    assert_eq!(game["result"]["termination"], "timeout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tick_leaves_a_game_with_time_left_running() {
    let state = state();
    let minutes = json!({"initial_ms": 300_000, "increment_ms": 0});
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black"), "time_control": minutes}),
    )
    .await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert!(game["result"].is_null(), "{game}");
    assert!(game["clock"]["white_ms"].as_u64().unwrap() <= 300_000);
    // An untimed game has nothing to tick.
    let id = new_match(
        &state,
        json!({"white": person("White"), "black": person("Black")}),
    )
    .await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert!(game["result"].is_null(), "{game}");
}

fn test_bot(model: &str) -> Value {
    json!({"kind": "model", "provider": rbc_wire::TEST_BOT_PROVIDER, "model": model})
}

/// What Play's "Two models" sends: two different seats, rated, White's reasoning
/// kept and Black's not. The row keeps what the rating pool reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watched_game_keeps_both_seats_its_reasoning_and_its_result() {
    let state = state();
    let id = new_match(
        &state,
        json!({
            "white": test_bot("bot-a"), "black": test_bot("bot-b"),
            "rated": true, "max_plies": 4,
            "watch": {"white_reasoning": true, "black_reasoning": false},
        }),
    )
    .await;
    let path = format!("/api/ai/matches/{id}/watch/step");
    let (status, stepped) = call(&state, "POST", &path, Some(json!({"plies": 4}))).await;
    assert_eq!(status, StatusCode::OK, "{stepped}");
    let game = &stepped["match"];
    assert_eq!(game["white"]["model"], "bot-a");
    assert_eq!(game["black"]["model"], "bot-b");
    let moves = game["moves"].as_array().unwrap();
    assert!(
        moves[0]["comment"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "{game}"
    );
    assert!(moves[1]["comment"].is_null(), "{game}");
    assert!(game["result"]["termination"].is_string(), "{game}");

    let row = state.db.ai_match(&id).unwrap().unwrap();
    let config = row.config.expect("stored config");
    assert!(config.rated);
    assert_eq!(row.white, Some(config.white.clone()));
    assert_eq!(row.black, Some(config.black.clone()));
    assert!(row.ended.is_some());
    assert_eq!(
        row.termination.as_deref(),
        game["result"]["termination"].as_str()
    );
    assert!(row.result_json.is_some());
}

/// A competitive game against a model: moves only while it runs, and the
/// model's reasoning, kept all along, shown once it is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_competitive_game_refuses_takeback_and_chat_and_shows_reasoning_after() {
    let state = state();
    let id = new_match(
        &state,
        json!({"white": person("You"), "black": test_bot(rbc_wire::TEST_BOT_MODEL), "competitive": true}),
    )
    .await;
    let path = |action: &str| format!("/api/ai/matches/{id}/{action}");
    let (status, game) = call(&state, "POST", &path("move"), Some(json!({"mv": "e2e4"}))).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["competitive"], true);
    let (status, turn) = call(
        &state,
        "POST",
        &path("model-move"),
        Some(json!({"chat": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{turn}");
    assert_eq!(turn["chat_on"], false, "{turn}");
    assert!(turn["reasoning"].is_null(), "{turn}");
    let (_, game) = call(&state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    assert!(game["moves"][1]["comment"].is_null(), "{game}");
    assert!(!game["pgn"].as_str().unwrap().contains('{'), "{game}");
    let stored = state.db.ai_match(&id).unwrap().unwrap();
    assert!(
        stored.state_json.contains("Test bot"),
        "the reasoning is kept"
    );

    for (action, body) in [
        ("takeback", None),
        ("chat", Some(json!({"message": "hint?"}))),
    ] {
        let (status, refusal) = call(&state, "POST", &path(action), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}: {refusal}");
        assert!(
            refusal.to_string().contains("competitive"),
            "{action}: {refusal}"
        );
    }

    let (status, game) = call(
        &state,
        "POST",
        &path("resign"),
        Some(json!({"color": "white"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game}");
    let reasoning = game["moves"][1]["comment"].as_str().unwrap_or_default();
    assert!(reasoning.contains("Test bot"), "{game}");
    assert!(
        game["pgn"].as_str().unwrap().contains("{Test bot"),
        "{game}"
    );
}
