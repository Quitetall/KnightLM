//! Engine analysis against a scripted engine that logs what it is sent: which
//! engine answers, how deep and how many lines, and what it answers with.
#![cfg(unix)]

mod common;

use axum::http::StatusCode;
use common::call;
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The tests write and start engine scripts: one at a time, so no test starts
/// a script while another still holds its file open for writing.
static ENGINE_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// An engine at `dir/engine.sh` that logs each command to `dir/engine.log`
/// and answers every search with three lines and a `bestmove` that is none of
/// their first moves, as a strength-limited engine does.
fn scripted_engine(dir: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("engine.sh");
    let log = dir.join("engine.log");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nwhile read -r line; do echo \"$line\" >> '{}'; case \"$line\" in\n\
             uci) echo uciok;;\n\
             isready) echo readyok;;\n\
             quit) exit 0;;\n\
             go*) echo 'info depth 1 multipv 1 score cp 20 pv e2e4 e7e5'; \
             echo 'info depth 1 multipv 2 score cp 10 pv d2d4'; \
             echo 'info depth 1 multipv 3 score cp 5 pv g1f3'; \
             echo 'bestmove c2c4';;\n\
             esac; done\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

/// A state whose default engine is the scripted one, configured as each of
/// `names`.
async fn state_with_engine(dir: &std::path::Path, names: &[&str]) -> AppState {
    let path = scripted_engine(dir);
    let state = AppState {
        engine_path: Some(path.clone()),
        ..common::state()
    };
    let entries: Vec<_> = names
        .iter()
        .map(|name| json!({"name": name, "path": path}))
        .collect();
    let (status, body) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({ "engines": entries })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    state
}

async fn analyze(state: &AppState, body: Value) -> (StatusCode, Value) {
    call(state, "POST", "/api/analyze", Some(body)).await
}

/// The last command the engine in `dir` was sent that starts with `prefix`.
fn last_sent(dir: &std::path::Path, prefix: &str) -> String {
    std::fs::read_to_string(dir.join("engine.log"))
        .unwrap()
        .lines()
        .rfind(|line| line.starts_with(prefix))
        .unwrap_or_default()
        .to_owned()
}

/// The first line's move is the engine's own `bestmove`, not the first move of
/// the line it printed: a strength-limited engine prints its best line and
/// plays a weaker move, and an engine match must get the weaker one.
#[tokio::test(flavor = "multi_thread")]
async fn one_line_is_the_engines_own_move() {
    let _turn = ENGINE_TESTS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = state_with_engine(dir.path(), &["Weak"]).await;
    for engines in [json!("default"), json!({"named": "Weak"})] {
        let (status, body) = analyze(
            &state,
            json!({"fen": START, "depth": 1, "engines": engines}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let lines = &body["engines"][0]["lines"];
        assert_eq!(lines.as_array().map(Vec::len), Some(1), "{body}");
        assert_eq!(lines[0]["best_move"], "c2c4", "{body}");
    }
}

/// Each way of asking names the engines that answered, in the settings'
/// order; two entries for one program keep their own names.
#[tokio::test(flavor = "multi_thread")]
async fn each_way_of_asking_names_its_engines() {
    let _turn = ENGINE_TESTS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = state_with_engine(dir.path(), &["First", "Second"]).await;
    let path = state.engine_path.clone().unwrap();
    for (engines, names) in [
        (json!("default"), vec!["First"]),
        (json!({"named": "Second"}), vec!["Second"]),
        (json!({"named": path}), vec!["First"]),
        (json!("all"), vec!["First", "Second"]),
    ] {
        let (status, body) = analyze(
            &state,
            json!({"fen": START, "depth": 1, "lines": 3, "engines": engines}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{engines}: {body}");
        assert_eq!(body["game_over"], Value::Null, "{body}");
        let answered: Vec<_> = body["engines"].as_array().unwrap().iter().collect();
        let answered_names: Vec<_> = answered.iter().map(|e| e["name"].clone()).collect();
        assert_eq!(answered_names, names, "{engines}: {body}");
        for engine in answered {
            assert_eq!(engine["path"], path.as_str(), "{body}");
            assert_eq!(engine["error"], Value::Null, "{body}");
            let moves: Vec<_> = engine["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|line| line["best_move"].clone())
                .collect();
            assert_eq!(moves, ["c2c4", "d2d4", "g1f3"], "{body}");
        }
    }
    let (status, body) = analyze(
        &state,
        json!({"fen": START, "engines": {"named": "Nobody"}}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "unknown engine Nobody");
}

/// Depth is the one asked for, else the saved one, within 1 to 30; lines are
/// one unless asked, within 1 to 8.
#[tokio::test(flavor = "multi_thread")]
async fn depth_and_lines_are_clamped() {
    let _turn = ENGINE_TESTS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = state_with_engine(dir.path(), &["Engine"]).await;
    let (status, _) = call(&state, "PUT", "/api/settings", Some(json!({"depth": 7}))).await;
    assert_eq!(status, StatusCode::OK);
    for (asked, depth, multipv) in [
        (json!({}), "go depth 7", "setoption name MultiPV value 1"),
        (
            json!({"depth": 99, "lines": 99}),
            "go depth 30",
            "setoption name MultiPV value 8",
        ),
        (
            json!({"depth": 0, "lines": 0}),
            "go depth 1",
            "setoption name MultiPV value 1",
        ),
    ] {
        let mut body = json!({ "fen": START });
        body.as_object_mut()
            .unwrap()
            .extend(asked.as_object().unwrap().clone());
        let (status, reply) = analyze(&state, body).await;
        assert_eq!(status, StatusCode::OK, "{asked}: {reply}");
        assert_eq!(last_sent(dir.path(), "go "), depth, "{asked}");
        assert_eq!(
            last_sent(dir.path(), "setoption name MultiPV"),
            multipv,
            "{asked}"
        );
    }
}

/// Too little material to mate ends the game, and Analysis still shows what
/// the engine says.
#[tokio::test(flavor = "multi_thread")]
async fn too_little_material_still_gets_its_lines() {
    let _turn = ENGINE_TESTS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = state_with_engine(dir.path(), &["Engine"]).await;
    let (status, body) = analyze(&state, json!({"fen": "8/8/8/8/8/8/8/K6k w - - 0 1"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["game_over"], "insufficient material", "{body}");
    assert_eq!(
        body["engines"][0]["lines"][0]["best_move"], "c2c4",
        "{body}"
    );
}
