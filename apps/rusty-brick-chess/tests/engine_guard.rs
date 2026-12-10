//! Positions are checked before any engine sees them: a FEN carrying a line
//! break (which would be a second UCI command) or nonsense is a 400, and a
//! finished game says so instead of failing inside the engine. No engine is
//! needed: the check comes first.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

fn state() -> rusty_brick_chess::api::AppState {
    rusty_brick_chess::api::AppState {
        tournament_actions: Default::default(),
        db: rbc_db::Db::open_memory().expect("memory database"),
        db_dir: std::env::temp_dir(),
        data_dir: std::env::temp_dir(),
        // A path that must never be started: the check refuses first.
        engine_path: Some("/nonexistent/engine".into()),
        model_url: None,
        default_depth: 8,
        console: Default::default(),
        turn_cancels: Default::default(),
        lamu_child: Default::default(),
    }
}

async fn analyze(fen: &str) -> (StatusCode, String) {
    let body = json!({ "fen": fen }).to_string();
    let response = rusty_brick_chess::router(state())
        .oneshot(
            Request::post("/api/analyze")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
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

#[tokio::test]
async fn a_finished_game_says_so() {
    // Fool's mate: White is checkmated.
    let mated = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
    let (status, body) = analyze(mated).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains("checkmate"), "{body}");
}

#[tokio::test]
async fn the_lines_endpoint_is_guarded_too() {
    let response = rusty_brick_chess::router(state())
        .oneshot(
            Request::get("/api/analyze/lines?fen=8/8/8/8/8/8/8/K6k%20w%20-%20-%200%201%0Aquit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
