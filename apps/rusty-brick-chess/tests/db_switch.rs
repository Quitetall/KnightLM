//! A database switch from one window must not send another window's game edits,
//! or a running Assistant turn, into the file opened instead.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};
use tower::ServiceExt;

const HEADER: &str = "x-rbc-database";

/// A state over `a.db` in a new folder that also holds `b.db`, each with one
/// game: game 1 is "Alpha" in a.db and "Bravo" in b.db. b.db is open.
async fn two_files() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.db");
    let db = rbc_db::Db::open(a.to_str().unwrap()).unwrap();
    let state = AppState::new(db, dir.path().to_path_buf(), dir.path().to_path_buf());
    import(&state, "Alpha").await;
    let (status, body) = send(&state, "POST", "/api/databases", None, json!({"name": "b"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    import(&state, "Bravo").await;
    (dir, state)
}

async fn import(state: &AppState, white: &str) {
    let pgn = format!("[White \"{white}\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 *\n");
    let (status, body) = send(state, "POST", "/api/games", None, json!({"pgn": pgn})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["imported"], json!([1]), "{body}");
}

/// The header value a page sends for the file at `path`: the canonical path,
/// percent-encoded as the frontend's `api::encode` does.
fn naming(path: &std::path::Path) -> String {
    let path = std::fs::canonicalize(path).unwrap().display().to_string();
    let mut out = String::new();
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

async fn send(
    state: &AppState,
    method: &str,
    path: &str,
    database: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(database) = database {
        request = request.header(HEADER, database);
    }
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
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

async fn white_of_game_1(state: &AppState) -> Value {
    let (status, game) = send(state, "GET", "/api/games/1", None, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{game}");
    game["white"].clone()
}

#[tokio::test]
async fn an_edit_for_a_game_of_the_file_switched_away_from_is_refused() {
    let (dir, state) = two_files().await;
    let a = naming(&dir.path().join("a.db"));
    let (status, collection) = send(
        &state,
        "POST",
        "/api/collections",
        None,
        json!({"name": "C"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{collection}");
    let to_collection = format!("/api/collections/{}/games/1", collection["id"]);
    let edits = [
        (
            "POST",
            "/api/games/1/annotations",
            json!({"ply": 1, "comment": "for a.db"}),
        ),
        ("POST", to_collection.as_str(), Value::Null),
        ("PATCH", "/api/games/1", json!({"white": "Edited"})),
        ("PUT", "/api/games/1/tree", json!({"pgn": "1. d4 *"})),
        (
            "POST",
            "/api/games/1/tree/add",
            json!({"parent": "", "san": "d4"}),
        ),
        ("POST", "/api/games/1/tree/delete", json!({"path": "1"})),
        ("POST", "/api/games/1/tree/promote", json!({"path": "1"})),
        ("POST", "/api/games/1/moves/truncate", json!({"ply": 0})),
        ("DELETE", "/api/games/1", Value::Null),
    ];
    for (method, path, body) in edits {
        let (status, reply) = send(&state, method, path, Some(&a), body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {path}: {reply}");
        assert!(
            reply["error"]
                .as_str()
                .unwrap()
                .contains("another database"),
            "{reply}"
        );
    }
    let (_, game) = send(&state, "GET", "/api/games/1", None, Value::Null).await;
    assert_eq!(game["white"], "Bravo", "{game}");
    assert_eq!(game["moves"], "e4 e5", "{game}");
    let (_, notes) = send(&state, "GET", "/api/games/1/annotations", None, Value::Null).await;
    assert_eq!(notes, json!([]));
    let listed = format!("/api/games?collection_id={}", collection["id"]);
    let (_, listed) = send(&state, "GET", &listed, None, Value::Null).await;
    assert_eq!(listed["total"], 0, "{listed}");
}

/// A page whose edit never finishes sending its body holds no switch off, and
/// so no other window's edits either.
#[tokio::test]
async fn a_stalled_edit_upload_does_not_hold_a_switch_off() {
    let (dir, state) = two_files().await;
    let b = naming(&dir.path().join("b.db"));
    let stalled = Request::builder()
        .method("PATCH")
        .uri("/api/games/1")
        .header("content-type", "application/json")
        .header(HEADER, b)
        .body(Body::from_stream(tokio_stream::pending::<
            Result<axum::body::Bytes, std::io::Error>,
        >()))
        .unwrap();
    let upload = tokio::spawn(rusty_brick_chess::router(state.clone()).oneshot(stalled));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let switched = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        send(
            &state,
            "POST",
            "/api/databases/switch",
            None,
            json!({"name": "a"}),
        ),
    )
    .await
    .expect("the switch waited for a stalled upload");
    assert_eq!(switched.0, StatusCode::OK, "{}", switched.1);
    assert_eq!(white_of_game_1(&state).await, "Alpha");
    upload.abort();
}

#[tokio::test]
async fn an_edit_naming_the_open_file_or_none_goes_through() {
    let (dir, state) = two_files().await;
    let b = naming(&dir.path().join("b.db"));
    let (status, reply) = send(
        &state,
        "PATCH",
        "/api/games/1",
        Some(&b),
        json!({"white": "Named"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(white_of_game_1(&state).await, "Named");
    let (status, reply) = send(
        &state,
        "PATCH",
        "/api/games/1",
        None,
        json!({"white": "Unnamed"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(white_of_game_1(&state).await, "Unnamed");
    // Back on a.db, a page that still names it edits its own game.
    let (status, reply) = send(
        &state,
        "POST",
        "/api/databases/switch",
        None,
        json!({"name": "a"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let a = naming(&dir.path().join("a.db"));
    let (status, reply) = send(
        &state,
        "PATCH",
        "/api/games/1",
        Some(&a),
        json!({"white": "Again"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(white_of_game_1(&state).await, "Again");
}

#[tokio::test]
async fn a_switch_is_refused_while_a_turn_runs() {
    let (dir, state) = two_files().await;
    let running = rbc_ai::provider::Cancellation::new();
    state
        .turn_cancels
        .lock()
        .unwrap()
        .insert("s1".into(), running);
    for (path, name) in [("/api/databases/switch", "a"), ("/api/databases", "c")] {
        let (status, reply) = send(&state, "POST", path, None, json!({"name": name})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {reply}");
        assert!(
            reply["error"].as_str().unwrap().contains("Assistant"),
            "{reply}"
        );
    }
    assert!(!dir.path().join("c.db").exists());
    assert_eq!(white_of_game_1(&state).await, "Bravo");
    state.turn_cancels.lock().unwrap().clear();
    let (status, reply) = send(
        &state,
        "POST",
        "/api/databases/switch",
        None,
        json!({"name": "a"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(white_of_game_1(&state).await, "Alpha");
}
