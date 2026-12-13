//! The built-in test bot (`local:rbc-test-bot`): the whole play, chat and watch path with no
//! Python, no model, no GPU and no network. It is a test bot, and says so.

mod common;

use axum::http::StatusCode;
use common::{call, new_match};
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};

const BOT: &str = "local:rbc-test-bot";

/// The bot's seed for this whole program. Unset, the bot follows the clock,
/// and a game that went wrong could not be played again.
const SEED: &str = "20261213";

fn state() -> AppState {
    static SEEDED: std::sync::Once = std::sync::Once::new();
    // SAFETY: written once, before the first provider of this program reads
    // it; nothing else here writes the environment.
    SEEDED.call_once(|| unsafe { std::env::set_var("RBC_TEST_BOT_SEED", SEED) });
    common::state()
}

fn bot_seat() -> Value {
    json!({"kind": "model", "provider": BOT, "model": "rbc-test-bot"})
}

async fn plies(state: &rusty_brick_chess::api::AppState, id: &str) -> usize {
    let (_, game) = call(state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    game["moves"].as_array().map_or(0, Vec::len)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_test_bot_plays_and_talks_with_chat_off_and_on() {
    let state = state();
    let human = json!({"kind": "human", "name": "You"});
    let game = new_match(&state, json!({"white": human, "black": bot_seat()})).await;
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/move"),
        Some(json!({"mv": "e2e4"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Chat off: a legal move, labelled as the bot's own (no fallback).
    let (status, turn) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/model-move"),
        Some(json!({"chat": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{turn}");
    assert_eq!(turn["match"]["turn"], "white", "{turn}");
    assert_eq!(turn["tools"]["fallback"], false);
    assert_eq!(plies(&state, &game).await, 2);

    // Chat on: the reply is honest, the board mark is drawn, and the move is legal.
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/move"),
        Some(json!({"mv": "g1f3"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, turn) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/model-move"),
        Some(json!({"chat": true, "history": [{"role": "user", "text": "Are you strong?"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{turn}");
    let reply = turn["tools"]["reply"].as_str().unwrap();
    assert!(reply.contains("test bot"), "{reply}");
    assert!(reply.contains("random"), "{reply}");
    assert!(!reply.contains("Provisional"), "{reply}");
    assert_eq!(
        turn["tools"]["marks"].as_array().unwrap().len(),
        1,
        "{turn}"
    );
    assert_eq!(plies(&state, &game).await, 4);

    // Free chat: a reply, and no move.
    let (status, chat) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/chat"),
        Some(json!({"message": "Why that move?"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{chat}");
    let reply = chat["reply"].as_str().unwrap();
    assert!(
        reply.contains("test bot") && reply.contains("Why that move?"),
        "{reply}"
    );
    assert_eq!(plies(&state, &game).await, 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_test_bots_play_a_watched_game_of_legal_moves() {
    let state = state();
    let game = new_match(&state, json!({"white": bot_seat(), "black": bot_seat()})).await;
    let (status, run) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/watch/step"),
        Some(json!({"plies": 12})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{run}");
    // Random play can end the game before ply 12; then the game says how.
    let steps = run["steps"].as_array().unwrap().len();
    assert_eq!(plies(&state, &game).await, steps, "seed {SEED}: {run}");
    assert!(
        steps == 12 || !run["match"]["result"].is_null(),
        "seed {SEED}: the run stopped at ply {steps} with no result: {run}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_competitive_game_refuses_test_bot_chat() {
    let state = state();
    let (status, body) = call(
        &state,
        "POST",
        "/api/ai/matches",
        Some(json!({"config": {
            "start_fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "white": {"kind": "human", "name": "You"}, "black": bot_seat(),
            "max_plies": 300, "rated": true
        }})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let game = body["id"].as_str().unwrap();
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/chat"),
        Some(json!({"message": "hi"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_finished_rated_watched_game_rates_both_models_once() {
    let state = state();
    let seat = |model: &str| json!({"kind": "model", "provider": BOT, "model": model});
    let game = new_match(
        &state,
        json!({"white": seat("bot-a"), "black": seat("bot-b"), "rated": true, "max_plies": 4}),
    )
    .await;
    for _ in 0..2 {
        let (status, run) = call(
            &state,
            "POST",
            &format!("/api/ai/matches/{game}/watch/step"),
            Some(json!({"plies": 4})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{run}");
    }
    let (status, ratings) = call(&state, "GET", "/api/ai/ratings", None).await;
    assert_eq!(status, StatusCode::OK, "{ratings}");
    let rows = ratings.as_array().unwrap();
    assert_eq!(rows.len(), 2, "{ratings}");
    assert!(rows.iter().all(|row| row["games"] == 1), "{ratings}");
}
