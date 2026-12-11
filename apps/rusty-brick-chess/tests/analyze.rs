//! Engine analysis against a scripted engine that logs what it is sent: which
//! engine answers, how deep and how many lines, and what it answers with.
#![cfg(unix)]

mod common;

use axum::http::StatusCode;
use common::call;
use rusty_brick_chess::api::AppState;
use serde_json::json;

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

/// A state whose default engine is the scripted one, configured as `name`.
async fn state_with_engine(dir: &std::path::Path, name: &str) -> AppState {
    let path = scripted_engine(dir);
    let state = AppState {
        engine_path: Some(path.clone()),
        ..common::state()
    };
    let (status, body) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"engines": [{"name": name, "path": path}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    state
}

/// An engine match plays the engine's own `bestmove`, not the first move of
/// the line it printed: a strength-limited engine prints its best line and
/// plays a weaker move.
#[tokio::test(flavor = "multi_thread")]
async fn one_line_is_the_engines_own_move() {
    let _turn = ENGINE_TESTS.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = state_with_engine(dir.path(), "Weak").await;
    let (status, body) = call(
        &state,
        "POST",
        "/api/analyze/engine",
        Some(json!({"fen": START, "engine": "Weak", "depth": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["best_move"], "c2c4", "{body}");
}
