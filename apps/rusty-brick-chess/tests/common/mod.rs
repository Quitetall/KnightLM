//! What the route tests share: a state over a memory database, one request
//! through the router, a new match, and the Python the fake KnightLM server
//! runs on.

// Each test program uses some of these, and warns about the rest otherwise.
#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};
use tower::ServiceExt;

thread_local! {
    /// The data folders of this thread's states. Each test runs on a thread of
    /// its own, so they are removed when it ends.
    static DATA_DIRS: std::cell::RefCell<Vec<tempfile::TempDir>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

/// A state over a new in-memory database, with no engine and no model, and a
/// data folder of its own: the install's config lives there, and a shared one
/// would carry one test's MCP token or engine into another.
pub fn state() -> AppState {
    let data = tempfile::Builder::new()
        .prefix("rbc-data-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("data folder");
    let path = data.path().to_owned();
    DATA_DIRS.with(|dirs| dirs.borrow_mut().push(data));
    AppState::new(
        rbc_db::Db::open_memory().expect("memory database"),
        std::env::temp_dir(),
        path,
    )
}

/// One request through the router, as the app's pages make it: the status, and the answer as JSON, or as
/// a JSON string when it is not JSON.
pub async fn call(
    state: &AppState,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    // As the app's own pages send it (see origin_guard).
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-rbc", "1");
    let request = match body {
        Some(json) => request
            .header("content-type", "application/json")
            .body(Body::from(json.to_string())),
        None => request.body(Body::empty()),
    };
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request.unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// A new match, and its id. `config` names the seats and anything else that
/// differs from a casual game from the start position, at most 300 plies.
pub async fn new_match(state: &AppState, config: Value) -> String {
    let mut full = json!({
        "start_fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "max_plies": 300,
        "rated": false,
    });
    if let (Some(full), Value::Object(config)) = (full.as_object_mut(), config) {
        full.extend(config);
    }
    let (status, body) = call(
        state,
        "POST",
        "/api/ai/matches",
        Some(json!({ "config": full })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_str().unwrap().to_string()
}

/// The Python that runs the fake KnightLM server: `KNIGHTLM_FAKE_SERVER_PYTHON`,
/// else `python3`.
pub fn fake_server_python() -> String {
    std::env::var("KNIGHTLM_FAKE_SERVER_PYTHON").unwrap_or_else(|_| "python3".into())
}

/// Whether that Python imports `modules` (as an `import` line lists them).
/// Without them a test skips, unless `RBC_REQUIRE_FAKE_SERVER=1` (CI sets it).
pub fn fake_server_ready(modules: &str) -> bool {
    let python = fake_server_python();
    let ready = std::process::Command::new(&python)
        .args(["-c", &format!("import {modules}")])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !ready {
        assert!(
            std::env::var("RBC_REQUIRE_FAKE_SERVER").map_or(true, |v| v != "1"),
            "RBC_REQUIRE_FAKE_SERVER=1 but `{python}` lacks {modules}"
        );
        eprintln!("skipped: `{python}` lacks {modules}");
    }
    ready
}
