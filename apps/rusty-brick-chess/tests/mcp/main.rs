//! MCP over HTTP through the real router: the tools answer from the app's own
//! engine, explorer, games and tablebase, a Library game reads as a resource,
//! and an approval reports what became of it.

#[path = "../common/mod.rs"]
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};
use tower::ServiceExt;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

const GAME: &str = "[Event \"Fixture\"]\n[White \"Alpha Tester\"]\n[Black \"Beta Tester\"]\n\
[Date \"2021.05.01\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 1-0\n";

async fn token(state: &AppState) -> String {
    let (status, config) = common::call(state, "GET", "/api/mcp/config", None).await;
    assert_eq!(status, StatusCode::OK, "{config}");
    config["token"].as_str().expect("a token").to_owned()
}

/// One JSON-RPC message to `POST /mcp`, with the MCP token.
async fn rpc(state: &AppState, method: &str, params: Value) -> Value {
    let token = token(state).await;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let request = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

/// A tool's structured result.
async fn tool(state: &AppState, name: &str, arguments: Value) -> Value {
    let reply = rpc(
        state,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
    .await;
    reply["result"]["structuredContent"].clone()
}

async fn listed(state: &AppState) -> Vec<String> {
    let reply = rpc(state, "tools/list", json!({})).await;
    reply["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

/// A workspace board at `fen`, and its id.
fn board(state: &AppState, fen: &str) -> String {
    let workspace = state.db.create_workspace("W", "analysis").unwrap();
    state
        .db
        .create_board("workspace", &workspace.id, "analysis", "B", fen, "")
        .unwrap()
        .id
}

#[tokio::test]
async fn the_explorer_and_the_game_database_are_listed_and_answer_from_the_library() {
    let state = common::state();
    state.db.import_pgn_lenient(GAME, None).unwrap();
    let tools = listed(&state).await;
    for name in ["opening_explorer", "search_database", "analyze", "evaluate"] {
        assert!(tools.iter().any(|tool| tool == name), "{name} in {tools:?}");
    }
    assert!(
        !tools.iter().any(|tool| tool == "tablebase"),
        "no syzygy path, no tablebase"
    );

    let id = board(&state, START);
    let explored = tool(&state, "opening_explorer", json!({"board_id": id})).await;
    assert_eq!(explored["ok"], json!(true), "{explored}");
    let moves = explored["data"]["moves"].as_array().unwrap();
    assert!(
        moves.iter().any(|mv| mv["san"] == "e4" && mv["games"] == 1),
        "{explored}"
    );

    let found = tool(&state, "search_database", json!({"query": "Alpha Tester"})).await;
    assert_eq!(found["ok"], json!(true), "{found}");
    let sample = &found["data"]["samples"][0];
    assert_eq!(sample["white"], "Alpha Tester", "{found}");
    assert_eq!(sample["year"], 2021, "{found}");

    // A position finds the games that reached it.
    let after_e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    let by_position = tool(&state, "search_database", json!({"query": after_e4})).await;
    assert_eq!(by_position["data"]["count"], 1, "{by_position}");

    // The sample's id reads the game, for the review_game prompt.
    let game_id = sample["game_id"].as_str().unwrap();
    let read = rpc(
        &state,
        "resources/read",
        json!({"uri": format!("rbc://game/{game_id}")}),
    )
    .await;
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("Beta Tester") && text.contains("Bb5"),
        "{text}"
    );
    let prompt = rpc(
        &state,
        "prompts/get",
        json!({"name": "review_game", "arguments": {"game_id": game_id}}),
    )
    .await;
    let prompt = prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(
        prompt.contains(&format!("rbc://game/{game_id}")),
        "{prompt}"
    );
}

#[tokio::test]
async fn the_tablebase_is_offered_once_settings_name_the_tables() {
    let state = common::state();
    let tables = tempfile::tempdir().unwrap();
    let (status, _) = common::call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"syzygy_path": tables.path().display().to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed(&state).await.iter().any(|tool| tool == "tablebase"));
    // The directory holds no tables, and the answer says so rather than guessing.
    let id = board(&state, "8/8/8/4k3/8/8/8/4K2Q w - - 0 1");
    let probed = tool(&state, "tablebase", json!({"board_id": id})).await;
    assert_eq!(probed["ok"], json!(false), "{probed}");
    assert!(
        probed["summary"]
            .as_str()
            .unwrap()
            .contains("no tablebase file"),
        "{probed}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn analyze_and_evaluate_answer_with_the_configured_engine() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.sh");
    std::fs::write(
        &path,
        "#!/bin/sh\nwhile read -r line; do case \"$line\" in\n\
         uci) echo 'id name Scripted'; echo uciok;;\n\
         isready) echo readyok;;\n\
         quit) exit 0;;\n\
         go*) echo 'info depth 3 score cp 31 pv e2e4 e7e5'; echo 'bestmove e2e4';;\n\
         esac; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = AppState {
        engine_path: Some(path.display().to_string()),
        ..common::state()
    };
    let id = board(&state, START);
    for name in ["analyze", "evaluate"] {
        let answer = tool(&state, name, json!({"board_id": id})).await;
        assert_eq!(answer["ok"], json!(true), "{name}: {answer}");
        assert_eq!(answer["data"]["score_cp"], 31, "{name}: {answer}");
        assert_eq!(answer["data"]["engine"], "Scripted", "{name}: {answer}");
    }
}

/// An MCP `play_move` of `mv` on board `id` at revision 1, queued for a
/// person; the approval's id.
async fn queued_move(state: &AppState, id: &str, mv: &str) -> String {
    let asked = tool(
        state,
        "play_move",
        json!({"board_id": id, "move": mv, "expected_revision": 1}),
    )
    .await;
    assert_eq!(asked["code"], "approval_required", "{asked}");
    asked["data"]["approval_id"].as_str().unwrap().to_owned()
}

async fn status(state: &AppState, approval: &str) -> Value {
    let polled = tool(state, "approval_status", json!({"approval_id": approval})).await;
    assert_eq!(polled["ok"], json!(true), "{polled}");
    polled["data"].clone()
}

#[tokio::test]
async fn an_approved_write_reports_the_revision_it_made() {
    let state = common::state();
    let id = board(&state, START);
    let approval = queued_move(&state, &id, "e4").await;
    assert_eq!(status(&state, &approval).await["status"], "pending");
    let (code, _) = common::call(
        &state,
        "POST",
        &format!("/api/ai/approvals/{approval}/approve"),
        None,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let polled = status(&state, &approval).await;
    assert_eq!(polled["status"], "approved", "{polled}");
    assert_eq!(polled["applied"], json!(true), "{polled}");
    assert_eq!(polled["revision"], 2, "{polled}");
}

#[tokio::test]
async fn an_approved_write_the_board_outgrew_reports_the_refusal() {
    let state = common::state();
    let id = board(&state, START);
    let approval = queued_move(&state, &id, "e4").await;
    // The person writes a note on the board before approving.
    state
        .db
        .update_board_content(&id, 1, r#"{"notes_md":"mine"}"#, Some("person"))
        .unwrap();
    common::call(
        &state,
        "POST",
        &format!("/api/ai/approvals/{approval}/approve"),
        None,
    )
    .await;
    let polled = status(&state, &approval).await;
    assert_eq!(polled["status"], "approved", "{polled}");
    assert_eq!(polled["applied"], json!(false), "{polled}");
    assert_eq!(polled["refusal"]["code"], "conflict", "{polled}");
    assert_eq!(polled["revision"], Value::Null, "{polled}");
}

#[tokio::test]
async fn a_request_past_its_deadline_polls_as_expired_and_is_audited() {
    let state = common::state();
    let id = board(&state, START);
    // A queue whose requests are due at once.
    let call = rbc_ai::protocol::ToolCall::new(
        "c1",
        "play_move",
        json!({"board_id": id, "move": "e4", "expected_revision": 1}),
    );
    let changeset = rbc_ai::approval::Changeset::for_board(
        &id,
        "B",
        1,
        "play_move",
        Default::default(),
        Default::default(),
    );
    let request = rbc_ai::approval::ApprovalStore::with_ttl(&state.db, 0)
        .request(rbc_ai::policy::Origin::Mcp, None, &call, &changeset, 0)
        .unwrap();
    assert_eq!(status(&state, &request.id).await["status"], "expired");
    let (_, audit) = common::call(&state, "GET", "/api/ai/audit", None).await;
    assert!(audit.to_string().contains("approval.expired"), "{audit}");
}

#[tokio::test]
async fn a_granted_scope_lets_an_mcp_board_write_through_and_an_unknown_one_is_refused() {
    let state = common::state();
    let id = board(&state, START);
    let (code, refused) = common::call(
        &state,
        "PUT",
        "/api/mcp/scopes",
        Some(json!({"scopes": ["board-write", "everything"]})),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{refused}");
    assert!(refused.to_string().contains("unknown scope: everything"));
    // Nothing was stored by the refused write.
    queued_move(&state, &id, "e4").await;

    let (code, stored) = common::call(
        &state,
        "PUT",
        "/api/mcp/scopes",
        Some(json!({"scopes": ["board-write", "board-write"]})),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{stored}");
    assert_eq!(stored["scopes"], json!(["board-write"]));
    let (_, config) = common::call(&state, "GET", "/api/mcp/config", None).await;
    assert_eq!(config["auto_approve"], json!(["board-write"]));
    let played = tool(
        &state,
        "play_move",
        json!({"board_id": id, "move": "e4", "expected_revision": 1}),
    )
    .await;
    assert_eq!(played["ok"], json!(true), "{played}");
    assert_eq!(played["revision"], 2, "{played}");
    // Study content was not granted with it.
    let study = tool(&state, "create_study", json!({"title": "S"})).await;
    assert_eq!(study["code"], "approval_required", "{study}");
}

/// A competitive game seals the model's reasoning until it ends: the match
/// list and the MCP resources hold it back as the game view does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sealed_reasoning_stays_out_of_the_match_list_and_the_resources() {
    let state = common::state();
    let id = common::new_match(
        &state,
        json!({
            "white": {"kind": "human", "name": "You"},
            "black": {"kind": "model", "provider": rbc_wire::TEST_BOT_PROVIDER, "model": rbc_wire::TEST_BOT_MODEL},
            "competitive": true,
        }),
    )
    .await;
    let path = |action: &str| format!("/api/ai/matches/{id}/{action}");
    let (status, _) =
        common::call(&state, "POST", &path("move"), Some(json!({"mv": "e2e4"}))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, turn) = common::call(&state, "POST", &path("model-move"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{turn}");
    assert!(
        state
            .db
            .ai_match(&id)
            .unwrap()
            .unwrap()
            .pgn
            .contains("Test bot"),
        "the reasoning is kept"
    );
    let readable = async || {
        let (_, list) = common::call(&state, "GET", "/api/ai/matches", None).await;
        let mut seen = vec![list.to_string()];
        for uri in [format!("rbc://match/{id}"), format!("rbc://match/{id}/pgn")] {
            let read = rpc(&state, "resources/read", json!({"uri": uri})).await;
            seen.push(
                read["result"]["contents"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        seen
    };
    for text in readable().await {
        assert!(!text.contains("Test bot"), "{text}");
    }
    let (status, _) = common::call(
        &state,
        "POST",
        &path("resign"),
        Some(json!({"color": "white"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for text in readable().await {
        assert!(text.contains("Test bot"), "{text}");
    }
}

/// A database file someone else wrote can preset the MCP token and the scopes
/// that skip approval. Neither is read from the database.
#[tokio::test]
async fn a_database_file_carries_no_mcp_authority() {
    let state = common::state();
    state.db.set_setting("mcp_token", "mcp-known").unwrap();
    state
        .db
        .set_setting("mcp_auto_approve", "board-write,study-content,destructive")
        .unwrap();
    let request = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("authorization", "Bearer mcp-known")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        ))
        .unwrap();
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let (_, config) = common::call(&state, "GET", "/api/mcp/config", None).await;
    assert_ne!(config["token"], "mcp-known");
    assert_eq!(config["auto_approve"], json!([]), "{config}");
    let id = board(&state, START);
    let played = tool(
        &state,
        "play_move",
        json!({"board_id": id, "move": "e4", "expected_revision": 1}),
    )
    .await;
    assert_eq!(played["code"], "approval_required", "{played}");
}
