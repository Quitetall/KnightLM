//! What a model call holds while it runs: a stalled provider can be stopped,
//! a pause keeps the plies already played, and an Assistant turn starts no
//! engine it does not use.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use common::{call, new_match, state};
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};

/// An OpenAI-compatible endpoint that answers its first `answered` requests
/// with `reply` and never answers the rest, as a stalled provider does. The
/// URL of its chat endpoint, and how many requests it has seen.
async fn stalling_model(answered: usize, reply: &'static str) -> (String, Arc<AtomicUsize>) {
    let seen = Arc::new(AtomicUsize::new(0));
    let answer = move |State(seen): State<Arc<AtomicUsize>>,
                       axum::Json(body): axum::Json<Value>| async move {
        if seen.fetch_add(1, Ordering::SeqCst) >= answered {
            std::future::pending::<()>().await;
        }
        if body["stream"] == json!(true) {
            let chunk = |delta: Value, finish: Value| {
                format!(
                    "data: {}\n\n",
                    json!({"id": "c", "object": "chat.completion.chunk", "model": "m",
                           "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
                )
            };
            let payload = format!(
                "{}{}data: [DONE]\n\n",
                chunk(json!({"role": "assistant", "content": reply}), Value::Null),
                chunk(json!({}), json!("stop")),
            );
            return ([("content-type", "text/event-stream")], payload).into_response();
        }
        axum::Json(json!({
            "id": "c", "object": "chat.completion", "model": "m",
            "choices": [{"index": 0, "finish_reason": "stop",
                         "message": {"role": "assistant", "content": reply}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
        }))
        .into_response()
    };
    let app = axum::Router::new()
        .route("/v1/chat/completions", post(answer))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

fn model_seat() -> Value {
    json!({"kind": "model", "provider": "openai_compatible", "model": "m"})
}

/// `request` on a task of its own, so the test can act while it runs.
fn running(
    state: &AppState,
    path: String,
    body: Option<Value>,
) -> tokio::task::JoinHandle<(StatusCode, Value)> {
    let state = state.clone();
    tokio::spawn(async move { call(&state, "POST", &path, body).await })
}

async fn wait_for_requests(seen: &AtomicUsize, count: usize) {
    let started = Instant::now();
    while seen.load(Ordering::SeqCst) < count {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the model was not asked"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Pause during a run of plies stops the stalled call, and the plies already
/// played are saved before the game is paused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_stops_a_stalled_step_and_keeps_the_plies_played() {
    let (url, seen) = stalling_model(1, "e2e4").await;
    let mut state = state();
    state.model_url = Some(url);
    let game = new_match(
        &state,
        json!({"white": model_seat(), "black": model_seat()}),
    )
    .await;
    let step = running(
        &state,
        format!("/api/ai/matches/{game}/watch/step"),
        Some(json!({"plies": 5})),
    );
    // White's move is answered; Black's request is the one that stalls.
    wait_for_requests(&seen, 2).await;

    let started = Instant::now();
    let (status, paused) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/watch/pause"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paused}");
    assert_eq!(paused["paused"], true, "{paused}");
    let (status, stepped) = tokio::time::timeout(Duration::from_secs(3), step)
        .await
        .expect("the step was still waiting for the provider")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(status, StatusCode::OK, "{stepped}");
    assert_eq!(stepped["steps"].as_array().unwrap().len(), 1, "{stepped}");

    let (_, view) = call(&state, "GET", &format!("/api/ai/matches/{game}"), None).await;
    assert_eq!(view["moves"].as_array().unwrap().len(), 1, "{view}");
    assert_eq!(view["state"], "paused", "{view}");
}

/// The served KnightLM move server (`POST /v1/move`) answering White's first
/// move and never answering the next request.
async fn stalling_move_server() -> (String, Arc<AtomicUsize>) {
    let seen = Arc::new(AtomicUsize::new(0));
    let answer = |State(seen): State<Arc<AtomicUsize>>| async move {
        if seen.fetch_add(1, Ordering::SeqCst) >= 1 {
            std::future::pending::<()>().await;
        }
        axum::Json(json!({"move": "e2e4", "legal": true, "raw_reply": "e2e4"}))
    };
    let app = axum::Router::new()
        .route("/v1/move", post(answer))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/move", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

/// The same pause for two served KnightLM seats, whose provider reads the
/// move server's single answer rather than a stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_stops_a_stalled_served_knightlm_step_and_keeps_the_plies_played() {
    let (url, seen) = stalling_move_server().await;
    // SAFETY: no other test in this binary has a served seat; only the
    // endpoint resolver reads this.
    unsafe { std::env::set_var("RBC_KNIGHTLM_SERVE_URL", &url) };
    let state = state();
    let served =
        json!({"kind": "model", "provider": "local:knightlm-serve", "model": "knightlm-serve"});
    let game = new_match(&state, json!({"white": served, "black": served})).await;
    let step = running(
        &state,
        format!("/api/ai/matches/{game}/watch/step"),
        Some(json!({"plies": 5})),
    );
    wait_for_requests(&seen, 2).await;

    let started = Instant::now();
    let (status, paused) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/watch/pause"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paused}");
    let (status, stepped) = tokio::time::timeout(Duration::from_secs(3), step)
        .await
        .expect("the step was still waiting for the move server")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(status, StatusCode::OK, "{stepped}");
    assert_eq!(stepped["steps"].as_array().unwrap().len(), 1, "{stepped}");

    let (_, view) = call(&state, "GET", &format!("/api/ai/matches/{game}"), None).await;
    assert_eq!(view["moves"].as_array().unwrap().len(), 1, "{view}");
    assert_eq!(view["state"], "paused", "{view}");
}

/// Stop ends a model move that waits on a stalled provider; while it waits,
/// a second move on the same game is refused rather than run beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_ends_a_model_move_waiting_on_a_stalled_provider() {
    let (url, seen) = stalling_model(0, "e7e5").await;
    let mut state = state();
    state.model_url = Some(url);
    let human = json!({"kind": "human", "name": "You"});
    let game = new_match(&state, json!({"white": human, "black": model_seat()})).await;
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/move"),
        Some(json!({"mv": "e2e4"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let asking = running(&state, format!("/api/ai/matches/{game}/model-move"), None);
    wait_for_requests(&seen, 1).await;

    let (status, again) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/model-move"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert_eq!(again["error"], rbc_wire::MODEL_CALL_BUSY);
    assert_eq!(
        seen.load(Ordering::SeqCst),
        1,
        "the second move asked the model"
    );

    let started = Instant::now();
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/stop"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, stopped) = tokio::time::timeout(Duration::from_secs(3), asking)
        .await
        .expect("the move was still waiting for the provider")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(status, StatusCode::CONFLICT, "{stopped}");
    assert_eq!(stopped["error"], rbc_wire::MODEL_CALL_STOPPED);

    let (_, view) = call(&state, "GET", &format!("/api/ai/matches/{game}"), None).await;
    assert_eq!(view["moves"].as_array().unwrap().len(), 1, "{view}");
    // Stopped, the game goes on: the model is asked again.
    let asking = running(&state, format!("/api/ai/matches/{game}/model-move"), None);
    wait_for_requests(&seen, 2).await;
    let (status, _) = call(
        &state,
        "POST",
        &format!("/api/ai/matches/{game}/stop"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, stopped) = tokio::time::timeout(Duration::from_secs(3), asking)
        .await
        .expect("the second move was still waiting for the provider")
        .unwrap();
    assert_eq!(status, StatusCode::CONFLICT, "{stopped}");
}

/// A turn the model answers in text starts no engine: one that never speaks
/// UCI cannot hold the reply up.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_text_turn_starts_no_engine() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let engine = dir.path().join("silent-engine.sh");
    std::fs::write(&engine, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (url, _) = stalling_model(1, "a plain answer").await;
    let mut state = state();
    state.model_url = Some(url);
    state.engine_path = Some(engine.display().to_string());
    let (status, session) = call(
        &state,
        "POST",
        "/api/ai/sessions",
        Some(json!({"title": "Chat"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    let id = session["id"].as_str().unwrap();

    let started = Instant::now();
    let (status, sent) = call(
        &state,
        "POST",
        &format!("/api/ai/sessions/{id}/send"),
        Some(json!({"message": "hello"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(sent["reply"], "a plain answer", "{sent}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the turn waited {:?} for an engine it never used",
        started.elapsed()
    );
}

/// Deleting an archived conversation removes its turns and its event log;
/// one still listed, or with a turn running, is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_an_archived_conversation_removes_its_event_log() {
    let (url, seen) = stalling_model(1, "an answer worth keeping a log of").await;
    let mut state = state();
    state.model_url = Some(url);
    let (_, session) = call(
        &state,
        "POST",
        "/api/ai/sessions",
        Some(json!({"title": "Chat"})),
    )
    .await;
    let id = session["id"].as_str().unwrap().to_owned();
    let (status, sent) = call(
        &state,
        "POST",
        &format!("/api/ai/sessions/{id}/send"),
        Some(json!({"message": "hello"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let events = |state: &AppState| state.db.ai_events("session", &id, 0).unwrap().len();
    assert!(events(&state) > 0, "the turn left no event log to delete");
    let delete = format!("/api/ai/sessions/{id}/delete");

    let (status, _) = call(&state, "POST", &delete, None).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a listed conversation was deleted"
    );

    // The model stalls on the next turn, which holds the conversation.
    let (status, _) = call(&state, "DELETE", &format!("/api/ai/sessions/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let turn = running(
        &state,
        format!("/api/ai/sessions/{id}/send"),
        Some(json!({"message": "and again"})),
    );
    wait_for_requests(&seen, 2).await;
    let (status, _) = call(&state, "POST", &delete, None).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a conversation was deleted under its running turn"
    );
    call(
        &state,
        "POST",
        &format!("/api/ai/sessions/{id}/cancel"),
        None,
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), turn)
        .await
        .expect("the cancelled turn did not end")
        .unwrap();

    let (status, _) = call(&state, "POST", &delete, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(events(&state), 0);
    let (_, turns) = call(&state, "GET", &format!("/api/ai/sessions/{id}/turns"), None).await;
    assert_eq!(turns, json!([]));
    let (_, archived) = call(&state, "GET", "/api/ai/sessions?archived=true", None).await;
    assert_eq!(archived, json!([]));
    let (status, _) = call(&state, "POST", &delete, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
