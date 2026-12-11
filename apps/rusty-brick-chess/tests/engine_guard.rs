//! Positions are checked before any engine sees them: a FEN carrying a line
//! break (which would be a second UCI command) or nonsense is a 400, and a
//! finished game is answered with why instead of failing inside the engine.
//! No engine is needed: the check comes first.

mod common;

use axum::http::StatusCode;
use serde_json::json;

fn state() -> rusty_brick_chess::api::AppState {
    rusty_brick_chess::api::AppState {
        // A path that must never be started: the check refuses first.
        engine_path: Some("/nonexistent/engine".into()),
        ..common::state()
    }
}

async fn analyze(fen: &str) -> (StatusCode, String) {
    let (status, body) = common::call(
        &state(),
        "POST",
        "/api/analyze",
        Some(json!({ "fen": fen })),
    )
    .await;
    (status, body.to_string())
}

#[tokio::test]
async fn a_fen_with_a_line_break_never_reaches_the_engine() {
    let injected =
        "8/8/8/8/8/8/8/K6k w - - 0 1\nsetoption name Debug Log File value /tmp/rbc-pwned";
    let (status, body) = analyze(injected).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains("not a valid FEN"), "{body}");
}

#[tokio::test]
async fn nonsense_is_a_bad_request() {
    let (status, _) = analyze("not a position").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// However the engines are asked, a game with no move left is answered with
/// why, and no engine is started (this one would fail).
#[tokio::test]
async fn a_finished_game_says_why() {
    // Fool's mate: White is checkmated. Then a stalemate.
    let mated = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
    let stalemated = "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1";
    for engines in [
        json!("default"),
        json!("all"),
        json!({"named": "Stockfish"}),
    ] {
        for (fen, reason) in [(mated, "checkmate"), (stalemated, "stalemate")] {
            let (status, body) = common::call(
                &state(),
                "POST",
                "/api/analyze",
                Some(json!({ "fen": fen, "engines": engines })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{engines} {body}");
            assert_eq!(
                body,
                json!({ "game_over": reason, "engines": [] }),
                "{engines}"
            );
        }
    }
}

#[tokio::test]
async fn many_lines_are_guarded_too() {
    let (status, _) = common::call(
        &state(),
        "POST",
        "/api/analyze",
        Some(json!({ "fen": "8/8/8/8/8/8/8/K6k w - - 0 1\nquit", "lines": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
