//! Match routes for two people at one board: a draw by agreement
//! (`/draw`) and losing on time (`/tick`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn state(engine_path: Option<String>) -> rusty_brick_chess::api::AppState {
    rusty_brick_chess::api::AppState {
        tournament_actions: Default::default(),
        db: rbc_db::Db::open_memory().expect("memory database"),
        db_dir: std::env::temp_dir(),
        data_dir: std::env::temp_dir(),
        engine_path,
        model_url: None,
        default_depth: 8,
        console: Default::default(),
        turn_cancels: Default::default(),
        lamu_child: Default::default(),
    }
}

async fn call(
    state: &rusty_brick_chess::api::AppState,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    let request = match body {
        Some(json) => {
            request = request.header("content-type", "application/json");
            request.body(Body::from(json.to_string())).unwrap()
        }
        None => request.body(Body::empty()).unwrap(),
    };
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request)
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

async fn new_match(
    state: &rusty_brick_chess::api::AppState,
    white: Value,
    black: Value,
    time_control: Option<Value>,
) -> String {
    let (status, body) = call(
        state,
        "POST",
        "/api/ai/matches",
        Some(json!({"config": {
            "start_fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "white": white, "black": black, "max_plies": 300, "rated": false,
            "time_control": time_control
        }})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_str().unwrap().to_string()
}

fn person(name: &str) -> Value {
    json!({"kind": "human", "name": name})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_people_can_agree_a_draw_once() {
    let state = state(None);
    let id = new_match(&state, person("White"), person("Black"), None).await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "1/2-1/2");
    assert_eq!(game["result"]["termination"], "agreement");
    let (status, body) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_finished_game_cannot_be_resigned() {
    let state = state(None);
    let id = new_match(&state, person("White"), person("Black"), None).await;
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

    let id = new_match(&state, person("White"), person("Black"), None).await;
    let path = format!("/api/ai/matches/{id}/resign");
    let (status, game) = call(&state, "POST", &path, resign.clone()).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "0-1");
    let (status, body) = call(&state, "POST", &path, resign).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_match_with_a_bad_start_or_another_ruleset_is_refused() {
    let state = state(None);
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
        Some(config(start, "chess960-v1")),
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
async fn a_draw_cannot_be_agreed_with_an_engine() {
    let state = state(None);
    let engine = json!({"kind": "engine", "elo": 1500});
    let id = new_match(&state, person("You"), engine, None).await;
    let (status, body) = call(&state, "POST", &format!("/api/ai/matches/{id}/draw"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("two people"), "{body}");
    let (_, game) = call(&state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    assert!(game["result"].is_null(), "{game}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tick_ends_the_game_when_the_side_to_move_runs_out_of_time() {
    let state = state(None);
    let tiny = json!({"initial_ms": 30, "increment_ms": 0});
    let id = new_match(&state, person("White"), person("Black"), Some(tiny)).await;
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["result"]["score"], "0-1", "{game}");
    assert_eq!(game["result"]["termination"], "timeout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tick_leaves_a_game_with_time_left_running() {
    let state = state(None);
    let minutes = json!({"initial_ms": 300_000, "increment_ms": 0});
    let id = new_match(&state, person("White"), person("Black"), Some(minutes)).await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert!(game["result"].is_null(), "{game}");
    assert!(game["clock"]["white_ms"].as_u64().unwrap() <= 300_000);
    // An untimed game has nothing to tick.
    let id = new_match(&state, person("White"), person("Black"), None).await;
    let (status, game) = call(&state, "POST", &format!("/api/ai/matches/{id}/tick"), None).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert!(game["result"].is_null(), "{game}");
}
