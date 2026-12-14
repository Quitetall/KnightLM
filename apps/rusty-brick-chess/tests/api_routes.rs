//! How the API answers a request it cannot serve: a 4xx with a readable
//! `{"error"}` for the caller's mistakes, never a 500 that carries internal
//! text. None of these reach the network or an engine.

mod common;

use axum::http::StatusCode;
use common::{call, state};
use serde_json::{Value, json};

#[tokio::test]
async fn a_database_name_that_leaves_the_folder_is_refused() {
    let state = state();
    for (path, name) in [
        ("/api/databases", "../x"),
        ("/api/databases/switch", "games.db"),
    ] {
        let (status, body) = call(&state, "POST", path, Some(json!({ "name": name }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {name}: {body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("database names may use"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn an_unknown_provider_or_username_is_the_callers_mistake() {
    let state = state();
    for (path, body) in [
        (
            "/api/accounts/link",
            json!({"provider": "fide", "username": "someone"}),
        ),
        ("/api/accounts/import", json!({"provider": "fide"})),
        ("/api/import/lichess", json!({"username": "bad user!"})),
        ("/api/import/chesscom", json!({"username": "../x"})),
    ] {
        let (status, reply) = call(&state, "POST", path, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {reply}");
    }
}

#[tokio::test]
async fn a_refused_setting_saves_nothing() {
    let state = state();
    for body in [
        json!({"depth": 9, "engine_path": "/a", "ui_look": "nope"}),
        json!({"depth": 9, "engine_path": "/a", "keybinds": "not json"}),
    ] {
        let (status, reply) = call(&state, "PUT", "/api/settings", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    }
    let (_, settings) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(settings["depth"], 15, "{settings}");
    assert_eq!(settings["engine_path"], Value::Null, "{settings}");

    let (status, saved) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"depth": 9, "ui_look": " hall ", "sound_volume": 400})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["depth"], 9);
    assert_eq!(saved["ui_look"], "hall");
    assert_eq!(saved["sound_volume"], 100);
}

/// The board puts the piece set's name into markup: a value that could leave
/// its attribute is refused, and one a database file brings is not used.
#[tokio::test]
async fn a_crafted_piece_set_is_refused_and_a_stored_one_ignored() {
    let state = state();
    let crafted = r#"custom:a"><img src=x onerror=alert(1)>"#;
    let (status, reply) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"pieces": crafted})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    state.db.set_setting("pieces", crafted).unwrap();
    let (_, settings) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(settings["pieces"], "cburnett", "{settings}");
    for good in ["merida", "custom:parity-long"] {
        let (status, saved) = call(
            &state,
            "PUT",
            "/api/settings",
            Some(json!({"pieces": good})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["pieces"], good);
    }
}

/// A database file can name no program and no model server: the engines and
/// the model URL are this install's, kept when another database is opened.
#[tokio::test]
async fn engine_and_model_settings_belong_to_the_install() {
    let state = state();
    for (key, value) in [
        ("engine_path", "/tmp/from-the-file"),
        ("variant_engine_path", "/tmp/from-the-file"),
        ("model_url", "http://203.0.113.9/v1/chat/completions"),
        (
            "engines",
            r#"[{"name":"File","path":"/tmp/from-the-file","options":{}}]"#,
        ),
    ] {
        state.db.set_setting(key, value).unwrap();
    }
    let (_, settings) = call(&state, "GET", "/api/settings", None).await;
    assert!(
        !settings.to_string().contains("from-the-file"),
        "{settings}"
    );
    assert!(!settings.to_string().contains("203.0.113.9"), "{settings}");

    let (status, saved) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"engine_path": "/opt/engine", "model_url": "http://127.0.0.1:8020/v1"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["engine_path"], "/opt/engine");
    let opened = rusty_brick_chess::api::AppState {
        db: rbc_db::Db::open_memory().unwrap(),
        ..state.clone()
    };
    let (_, settings) = call(&opened, "GET", "/api/settings", None).await;
    assert_eq!(settings["engine_path"], "/opt/engine", "{settings}");
    assert_eq!(
        settings["model_url"], "http://127.0.0.1:8020/v1",
        "{settings}"
    );
    // The file's own rows are left as they were.
    assert_eq!(
        state.db.setting("engine_path").unwrap().as_deref(),
        Some("/tmp/from-the-file")
    );
}

/// Settings sends every field on each save. When the install's config does
/// not read, a save that changes only the look still goes through; one that
/// changes the engine is refused and leaves the config as it was.
#[tokio::test]
async fn a_config_that_does_not_read_blocks_only_an_authority_change() {
    let state = state();
    let config = state.data_dir.join("app-config.json");
    std::fs::write(&config, "not json").unwrap();
    let (status, mut settings) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    settings["theme"] = json!("wood");
    let (status, saved) = call(&state, "PUT", "/api/settings", Some(settings.clone())).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["theme"], "wood");

    settings["engine_path"] = json!("/opt/engine");
    let (status, _) = call(&state, "PUT", "/api/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "not json");
}

/// The settings page sends null for a setting it leaves alone and "" for one
/// the person cleared.
#[tokio::test]
async fn a_null_setting_is_kept_and_an_empty_one_is_unset() {
    let state = state();
    let names = [
        "engine_path",
        "model_url",
        "syzygy_path",
        "variant_engine_path",
        "profile_player",
    ];
    let every = |value: fn(&str) -> Value| {
        Value::Object(
            names
                .iter()
                .map(|&name| (name.into(), value(name)))
                .collect(),
        )
    };
    let (status, saved) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(every(|name| json!(name))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let (status, kept) = call(&state, "PUT", "/api/settings", Some(every(|_| Value::Null))).await;
    assert_eq!(status, StatusCode::OK, "{kept}");
    let (status, unset) = call(&state, "PUT", "/api/settings", Some(every(|_| json!("")))).await;
    assert_eq!(status, StatusCode::OK, "{unset}");
    for name in names {
        assert_eq!(kept[name], name, "{kept}");
        assert_eq!(unset[name], Value::Null, "{unset}");
    }
}

#[tokio::test]
async fn a_settings_read_that_fails_is_an_error_not_the_defaults() {
    let state = state();
    state
        .db
        .connection_for_test()
        .execute_batch("DROP TABLE settings")
        .unwrap();
    let (status, reply) = call(&state, "GET", "/api/settings", None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{reply}");
}

#[tokio::test]
async fn an_annotation_goes_on_the_game_in_the_path() {
    let state = state();
    let ids = state
        .db
        .import_pgn("[White \"A\"]\n[Black \"B\"]\n\n1. e4 e5 *\n", None)
        .unwrap();
    let path = format!("/api/games/{}/annotations", ids[0]);
    let note = json!({"ply": 1, "path": "0", "comment": "fine", "nag": 1});
    let (status, reply) = call(&state, "POST", &path, Some(note.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let (_, rows) = call(&state, "GET", &path, None).await;
    assert_eq!(rows[0]["comment"], "fine", "{rows}");

    let missing = format!("/api/games/{}/annotations", ids[0] + 1);
    let (status, _) = call(&state, "POST", &missing, Some(note)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_unknown_api_path_is_a_json_404_for_any_method() {
    let state = state();
    for (method, path) in [
        ("GET", "/api/nope"),
        ("GET", "/api/games/1/nope"),
        ("POST", "/api/games/1/nope"),
    ] {
        let (status, body) = call(&state, method, path, Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}: {body}");
        assert_eq!(body["error"], "not found", "{method} {path}");
    }
    let (status, _) = call(&state, "GET", "/api/analyze", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _) = call(&state, "GET", "/", None).await;
    assert_eq!(status, StatusCode::OK);
}

/// A body is refused by size only past what its route can use, and then in
/// the API's error shape.
#[tokio::test]
async fn upload_routes_take_what_their_handlers_accept() {
    let state = state();
    let (status, body) = call(
        &state,
        "POST",
        "/api/vision/recognize",
        Some(json!({ "image": "@".repeat(3 << 20) })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "The image could not be read.");

    let (status, body) = call(
        &state,
        "POST",
        "/api/vision/recognize",
        Some(json!({ "image": "A".repeat(13 << 20) })),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        body["error"].as_str().unwrap().contains("too large"),
        "{body}"
    );

    // A saved session is JSON in a JSON string: its quotes double on the wire.
    let client = "client-0123456789";
    let payload = serde_json::to_string(&vec!["\"q\""; 230_000]).unwrap();
    assert!(payload.len() < 2_000_000);
    let (status, body) = call(
        &state,
        "PUT",
        "/api/session",
        Some(json!({ "client": client, "payload": payload })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &state,
        "PUT",
        "/api/session",
        Some(json!({ "client": client, "payload": "x".repeat(2_000_001) })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = call(
        &state,
        "POST",
        "/api/games",
        Some(json!({ "pgn": " ".repeat(rusty_brick_chess::api::PGN_IMPORT_LIMIT) })),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        body["error"].as_str().unwrap().contains("too large"),
        "{body}"
    );
}

#[tokio::test]
async fn recognition_without_the_model_is_unavailable() {
    let mut state = state();
    state.data_dir = std::path::PathBuf::from("/nonexistent/rbc-vision-test");
    let (status, body) = call(
        &state,
        "POST",
        "/api/vision/recognize",
        Some(json!({ "image": "data:image/png;base64,AAEC" })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

/// Every way of asking the engines checks the position before it starts an
/// engine; the configured engine here does not exist, so reaching it would
/// answer with its error instead.
#[tokio::test]
async fn every_way_of_asking_refuses_a_bad_position_first() {
    let mut state = state();
    state.engine_path = Some("/nonexistent/engine".into());
    let (status, body) = call(
        &state,
        "POST",
        "/api/analyze",
        Some(json!({"fen": "not a position", "engines": {"named": "Stockfish"}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"].as_str().unwrap().contains("not a valid FEN"));
    let (status, body) = call(
        &state,
        "POST",
        "/api/analyze",
        Some(json!({"fen": "8/8/8/8/8/8/8/K6k w - - 0 1\nquit", "engines": "all"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[tokio::test]
async fn a_variant_needs_only_the_variant_engine() {
    let state = state();
    let (status, _) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"variant_engine_path": "/nonexistent/fairy"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(
        &state,
        "POST",
        "/api/analyze",
        Some(json!({"fen": START, "variant": "atomic", "depth": 1, "engines": "all"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let engines = &body["engines"];
    assert_eq!(engines[0]["name"], "Variant engine", "{body}");
    assert_eq!(engines[0]["path"], "/nonexistent/fairy", "{body}");
    assert!(engines[0]["error"].is_string(), "{body}");
}

/// No engine to ask is the server's state, not the caller's mistake; an
/// engine that fails is its own entry's error.
#[tokio::test]
async fn without_an_engine_the_answer_says_so() {
    let state = state();
    for (variant, engines) in [
        ("standard", json!("default")),
        ("standard", json!("all")),
        ("atomic", json!("default")),
    ] {
        let (status, body) = call(
            &state,
            "POST",
            "/api/analyze",
            Some(json!({"fen": START, "variant": variant, "engines": engines})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{variant} {engines}: {body}"
        );
    }
    let state = rusty_brick_chess::api::AppState {
        engine_path: Some("/nonexistent/engine".into()),
        ..state
    };
    let (status, body) = call(
        &state,
        "POST",
        "/api/analyze",
        Some(json!({"fen": START, "depth": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["engines"][0]["path"], "/nonexistent/engine", "{body}");
    assert_eq!(body["engines"][0]["lines"], json!([]), "{body}");
    assert!(body["engines"][0]["error"].is_string(), "{body}");
}

#[tokio::test]
async fn a_tablebase_probe_checks_the_position_first() {
    let state = state();
    let (status, _) = call(
        &state,
        "PUT",
        "/api/settings",
        Some(json!({"syzygy_path": "/nonexistent/syzygy"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR%20w%20KQkq%20-%200%201";
    for fen in ["garbage", start] {
        let (status, body) = call(&state, "GET", &format!("/api/tablebase?fen={fen}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{fen}: {body}");
    }
    let (status, body) = call(
        &state,
        "GET",
        "/api/tablebase?fen=8/8/8/8/8/8/8/K6k%20w%20-%20-%200%201",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

/// Mistakes the database refuses keep their status and text through the API,
/// and never show SQLite's text or a path on disk.
#[tokio::test]
async fn database_refusals_reach_the_caller_as_4xx() {
    let state = state();
    let ids = state
        .db
        .import_pgn("[White \"A\"]\n[Black \"B\"]\n\n1. e4 *\n", None)
        .unwrap();
    let (status, _) = call(
        &state,
        "POST",
        "/api/collections",
        Some(json!({"name": "Club"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let data_dir = state.data_dir.display().to_string();
    let game = format!("/api/games/{}", ids[0]);
    for (method, path, body, expected) in [
        (
            "POST",
            "/api/collections",
            Some(json!({"name": " Club "})),
            StatusCode::CONFLICT,
        ),
        (
            "POST",
            "/api/collections/999/games/999",
            None,
            StatusCode::NOT_FOUND,
        ),
        (
            "POST",
            "/api/repertoires/review",
            Some(json!({"card_id": 999999, "correct": true})),
            StatusCode::NOT_FOUND,
        ),
        (
            "GET",
            "/api/pieces/nosuch/K.svg",
            None,
            StatusCode::NOT_FOUND,
        ),
        (
            "PATCH",
            game.as_str(),
            Some(json!({"result": "abc"})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "PUT",
            &format!("{game}/tree"),
            Some(json!({"pgn": "1. e5 *"})),
            StatusCode::BAD_REQUEST,
        ),
        ("GET", "/api/positions?fen=x", None, StatusCode::BAD_REQUEST),
    ] {
        let (status, reply) = call(&state, method, path, body).await;
        assert_eq!(status, expected, "{method} {path}: {reply}");
        let text = reply.to_string();
        assert!(
            !text.contains("UNIQUE") && !text.contains(&data_dir),
            "{path}: {text}"
        );
    }
}

#[tokio::test]
async fn a_model_that_cannot_be_reached_is_a_bad_gateway() {
    let mut state = state();
    state.model_url = Some("http://127.0.0.1:1/v1/chat/completions".into());
    let (status, body) = call(&state, "POST", "/api/chat", Some(json!({"message": "hi"}))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
}
