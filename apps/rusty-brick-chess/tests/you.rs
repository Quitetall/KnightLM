//! `/api/you`: your record, openings and mistakes, from your own games only.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn state() -> rusty_brick_chess::api::AppState {
    rusty_brick_chess::api::AppState {
        tournament_actions: Default::default(),
        db: rbc_db::Db::open_memory().expect("memory database"),
        db_dir: std::env::temp_dir(),
        data_dir: std::env::temp_dir(),
        engine_path: None,
        model_url: None,
        default_depth: 8,
        console: Default::default(),
        turn_cancels: Default::default(),
        lamu_child: Default::default(),
    }
}

async fn you(state: &rusty_brick_chess::api::AppState) -> Value {
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(Request::get("/api/you").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(response.status().is_success());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn add(
    state: &rusty_brick_chess::api::AppState,
    white: &str,
    black: &str,
    result: &str,
    moves: &str,
) -> i64 {
    let pgn = format!(
        "[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"{result}\"]\n\n{moves} {result}\n"
    );
    state.db.import_pgn(&pgn, None).unwrap()[0]
}

/// A report for `1. f3 e5 2. g4 Qh4#` where every move is labelled a blunder.
fn report() -> String {
    let moves: Vec<Value> = [
        ("f3", "f2f3", "e2e4"),
        ("e5", "e7e5", "d7d5"),
        ("g4", "g2g4", "e2e4"),
        ("Qh4#", "d8h4", "d8h4"),
    ]
    .iter()
    .enumerate()
    .map(|(ply, (san, uci, best))| {
        json!({"ply": ply, "san": san, "uci": uci, "lichess": "blunder",
            "expected_points": "blunder", "win_before": 50.0, "win_after": 10.0,
            "ep_before": 0.5, "ep_after": 0.1, "accuracy": 20.0, "best_move": best})
    })
    .collect();
    let counts =
        json!({"best": 0, "excellent": 0, "good": 0, "inaccuracy": 0, "mistake": 0, "blunder": 0});
    json!({"moves": moves, "white_accuracy": 40.0, "black_accuracy": 90.0,
        "lichess_counts": counts, "expected_points_counts": counts,
        "white_counts": {"best": 0, "excellent": 0, "good": 0, "inaccuracy": 0, "mistake": 0, "blunder": 2},
        "black_counts": {"best": 1, "excellent": 0, "good": 0, "inaccuracy": 0, "mistake": 1, "blunder": 0}})
    .to_string()
}

#[tokio::test]
async fn an_empty_library_has_nothing_of_yours() {
    let state = state();
    add(&state, "Ann", "Bob", "1-0", "1. e4 e5");
    let got = you(&state).await;
    assert_eq!(got["recent"], json!([]));
    assert_eq!(
        (&got["wins"], &got["losses"], &got["openings"]),
        (&json!(0), &json!(0), &json!([]))
    );
}

#[tokio::test]
async fn your_record_and_openings_count_your_side() {
    let state = state();
    add(&state, "Ann", "Bob", "1-0", "1. e4 c5");
    add(&state, "You", "Stockfish", "1-0", "1. e4 c5 2. Nf3 d6");
    add(&state, "Stockfish", "You", "1-0", "1. e4 c5 2. Nf3 d6");
    add(&state, "You", "Stockfish", "*", "1. e4 c5");
    // A chosen account is also you; a game between your own names is not counted.
    state.db.set_setting("profile_player", "Mia").unwrap();
    add(&state, "Mia", "Zed", "1/2-1/2", "1. e4 c5 2. Nf3 Nc6");
    add(&state, "Mia", "You", "1-0", "1. d4 d5");
    let got = you(&state).await;
    assert_eq!(
        (&got["wins"], &got["draws"], &got["losses"]),
        (&json!(1), &json!(1), &json!(1))
    );
    let outcomes: Vec<&str> = got["recent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, ["drawn", "unfinished", "lost", "won"]);
    assert_eq!(got["openings"][0]["name"], "Sicilian Defense");
    assert_eq!(got["openings"][0]["as_white"], true);
    assert_eq!(
        (&got["openings"][0]["wins"], &got["openings"][0]["draws"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(got["openings"][1]["as_white"], false);
    assert_eq!(got["openings"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn mistakes_are_your_moves_from_kept_reviews() {
    let state = state();
    let moves = "1. f3 e5 2. g4 Qh4#";
    let white = add(&state, "You", "Bob", "0-1", moves);
    let black = add(&state, "Bob", "You", "0-1", moves);
    let stale = add(&state, "You", "Bob", "0-1", "1. e4 e5");
    for id in [white, black, stale] {
        state.db.save_review(id, 8, &report()).unwrap();
    }
    let got = you(&state).await;
    let found: Vec<(i64, &str, &str)> = got["mistakes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["game_id"].as_i64().unwrap(),
                m["played"].as_str().unwrap(),
                m["best"].as_str().unwrap(),
            )
        })
        .collect();
    // Qh4# was the engine's move too, and the review of `stale` is about other moves.
    assert_eq!(
        found,
        [
            (black, "e5", "d7d5"),
            (white, "f3", "e2e4"),
            (white, "g4", "e2e4")
        ]
    );
    assert!(
        got["mistakes"][2]["fen"]
            .as_str()
            .unwrap()
            .starts_with("rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w")
    );
    assert_eq!(got["recent"][0]["accuracy"], Value::Null);
    assert_eq!(got["recent"][1]["accuracy"], 90.0);
    assert_eq!(got["recent"][2]["accuracy"], 40.0);
    assert_eq!(got["recent"][2]["their_accuracy"], 90.0);
    // Your own moves' labels, from the side you played; none for an unkept review.
    assert_eq!(got["recent"][0]["counts"], Value::Null);
    assert_eq!(got["recent"][1]["counts"]["mistake"], 1);
    assert_eq!(got["recent"][2]["counts"]["blunder"], 2);
    // The final position, for the Home picture.
    assert!(
        got["recent"][2]["fen"]
            .as_str()
            .unwrap()
            .starts_with("rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w")
    );
}

/// Openings and recent games come from your newest games, but the record
/// counts every one.
#[tokio::test]
async fn your_record_counts_every_game() {
    let state = state();
    let game = |result: &str| {
        format!("[White \"You\"]\n[Black \"Bob\"]\n[Result \"{result}\"]\n\n1. e4 e5 {result}\n\n")
    };
    let pgn = game("1-0").repeat(400) + &game("0-1").repeat(200);
    assert_eq!(state.db.import_pgn(&pgn, None).unwrap().len(), 600);
    let got = you(&state).await;
    assert_eq!(
        (&got["wins"], &got["draws"], &got["losses"]),
        (&json!(400), &json!(0), &json!(200))
    );
}
