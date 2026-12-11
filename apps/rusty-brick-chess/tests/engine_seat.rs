//! The engine seat: a UCI engine plays one side of a match through
//! `POST /api/ai/matches/{id}/engine-move`, at a chosen strength.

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

async fn new_match(state: &rusty_brick_chess::api::AppState, white: Value, black: Value) -> String {
    let (status, body) = call(
        state,
        "POST",
        "/api/ai/matches",
        Some(json!({"config": {
            "start_fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "white": white, "black": black, "max_plies": 300, "rated": false
        }})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_str().unwrap().to_string()
}

fn you() -> Value {
    json!({"kind": "human", "name": "You"})
}

fn engine(elo: u32) -> Value {
    json!({"kind": "engine", "engine": "", "elo": elo})
}

/// The engine to play with. With `RBC_REQUIRE_STOCKFISH=1`, as in CI, a
/// missing one fails the test instead of skipping it.
fn stockfish() -> Option<String> {
    let found = std::env::var("STOCKFISH_PATH")
        .ok()
        .filter(|path| !path.trim().is_empty() && std::path::Path::new(path).exists());
    let required = std::env::var("RBC_REQUIRE_STOCKFISH").is_ok_and(|v| v == "1");
    assert!(
        found.is_some() || !required,
        "RBC_REQUIRE_STOCKFISH=1 but STOCKFISH_PATH names no engine"
    );
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn engine_move_is_refused_when_the_side_to_move_is_not_an_engine() {
    let state = state(None);
    let id = new_match(&state, you(), json!({"kind": "human", "name": "Friend"})).await;
    let (status, body) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("not an engine"), "{body}");

    // White is a person here, so the engine on black has to wait its turn.
    let id = new_match(&state, you(), engine(1500)).await;
    let (status, body) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn engine_seat_without_an_engine_says_how_to_get_one() {
    let state = state(None);
    let id = new_match(&state, engine(1500), you()).await;
    let (status, body) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.to_string().contains("Stockfish"), "{body}");
    // The refused request changed nothing.
    let (_, game) = call(&state, "GET", &format!("/api/ai/matches/{id}"), None).await;
    assert_eq!(game["moves"].as_array().map(Vec::len), Some(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn engine_seat_plays_its_move_and_is_named_in_the_pgn() {
    let Some(path) = stockfish() else {
        eprintln!("SKIP: STOCKFISH_PATH not set to an existing engine");
        return;
    };
    let state = state(Some(path));
    let id = new_match(&state, engine(1500), you()).await;
    let (status, game) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["moves"].as_array().map(Vec::len), Some(1), "{game}");
    assert_eq!(game["turn"], "black");
    assert_eq!(game["white"]["kind"], "engine");
    assert!(
        game["pgn"]
            .as_str()
            .unwrap()
            .contains("[White \"Engine (Elo 1500)\"]"),
        "{game}"
    );

    // Now it is the person's turn, so a second engine move is refused.
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The person replies, and the engine answers again.
    let legal = game["legal_moves"][0].as_str().unwrap().to_string();
    let (status, body) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/move"),
        Some(json!({"mv": legal})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, game) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{id}/engine-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game}");
    assert_eq!(game["moves"].as_array().map(Vec::len), Some(3), "{game}");
}
