//! Library PGN import: a downloaded collection imports whatever games it can,
//! however large, and says which ones it skipped and why.

mod common;

use axum::http::StatusCode;
use common::{call, state};
use serde_json::json;

fn game(white: &str, moves: &str) -> String {
    // Padding makes a few thousand games weigh megabytes, as real annotated ones do.
    let note = "a long annotation ".repeat(50);
    format!("[White \"{white}\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 {{{note}}} {moves} *\n\n")
}

#[tokio::test]
async fn a_large_collection_with_one_illegal_game_imports_the_rest() {
    let state = state();
    let mut pgn = String::new();
    let mut good = 0;
    while pgn.len() < 3 << 20 {
        if good == 1500 {
            pgn.push_str(&game("Broken", "e4"));
        }
        pgn.push_str(&game(&format!("P{good}"), "e5"));
        good += 1;
    }
    let (status, body) = call(&state, "POST", "/api/games", Some(json!({ "pgn": pgn }))).await;
    assert_eq!(status, StatusCode::CREATED, "{}", body.to_string().len());
    assert_eq!(body["imported"].as_array().unwrap().len(), good);
    assert_eq!(body["skipped"], 1);
    let problem = body["problems"][0].as_str().unwrap();
    assert!(problem.starts_with("game 1501 (Broken - B): "), "{problem}");
    let (_, list) = call(&state, "GET", "/api/games?limit=1", None).await;
    assert_eq!(list["total"], good);
}

#[tokio::test]
async fn a_pgn_with_no_game_to_store_is_refused_with_the_reason() {
    let state = state();
    let pgn = game("Only", "e4");
    let (status, body) = call(&state, "POST", "/api/games", Some(json!({ "pgn": pgn }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.starts_with("game 1 (Only - B): "), "{error}");
    let (_, list) = call(&state, "GET", "/api/games?limit=1", None).await;
    assert_eq!(list["total"], 0);
}
