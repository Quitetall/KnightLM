//! Board and study routes: a stale or missing board is a conflict or a 404
//! rather than a bad request, and a study body of the wrong shape is refused
//! instead of being read as empty.

mod common;

use axum::http::StatusCode;
use common::{call, state};
use serde_json::json;

#[tokio::test]
async fn a_stale_board_write_is_a_conflict_and_a_missing_board_is_not_found() {
    let state = state();
    let workspace = state.db.create_workspace("W", "analysis").unwrap();
    let board = state
        .db
        .create_board(
            "workspace",
            &workspace.id,
            "analysis",
            "B",
            knightlm_core::state::START_FEN,
            "{}",
        )
        .unwrap();
    let path = format!("/api/boards/{}", board.id);
    let write = |revision: i64| json!({"expected_revision": revision, "content_json": "{}"});

    let (status, body) = call(&state, "PUT", &path, Some(write(board.revision))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&state, "PUT", &path, Some(write(board.revision))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("revision conflict")
    );
    let (status, _) = call(&state, "PUT", "/api/boards/no-such-board", Some(write(1))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_study_body_of_the_wrong_shape_is_refused() {
    let state = state();
    let study = state.db.create_study("Openings", "").unwrap();
    let path = format!("/api/studies/{}", study.id);

    let (status, _) = call(&state, "PUT", &path, Some(json!({"title": 5}))).await;
    assert!(status.is_client_error(), "{status}");
    let reorder = format!("{path}/chapters/reorder");
    let (status, _) = call(&state, "POST", &reorder, Some(json!({}))).await;
    assert!(status.is_client_error(), "{status}");

    let (status, body) = call(&state, "PUT", &path, Some(json!({"title": "Endgames"}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        state.db.study(&study.id).unwrap().unwrap().title,
        "Endgames"
    );
}

/// `/api/compare` answers rbc-wire's comparison document, or the same
/// comparison as Markdown when asked for it.
#[tokio::test]
async fn a_comparison_is_the_wire_document_or_its_markdown() {
    let state = state();
    let left = state.db.create_study("Left", "").unwrap();
    let right = state.db.create_study("Right", "").unwrap();
    let path = format!("/api/compare?left={}&right={}&user=you", left.id, right.id);

    let (status, body) = call(&state, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let report: rbc_wire::DiffReport = serde_json::from_value(body).unwrap();
    assert_eq!(
        (report.left.title.as_str(), report.right.title.as_str()),
        ("Left", "Right")
    );
    assert!(!report.identical);

    let (status, body) = call(&state, "GET", &format!("{path}&format=markdown"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let reply: rbc_wire::CompareMarkdown = serde_json::from_value(body).unwrap();
    assert!(
        reply.markdown.starts_with("# Left ↔ Right"),
        "{}",
        reply.markdown
    );
}

/// Each import route stores the study it reads: a chapter per game or per
/// bundle chapter, each board holding its moves.
#[tokio::test]
async fn a_study_import_stores_every_chapter_with_its_moves() {
    let state = state();
    let pgn = "[Event \"Italian\"]\n\n1. e4 e5 2. Nf3 *\n\n[Event \"?\"]\n\n1. d4 *\n";
    let (status, body) = call(
        &state,
        "POST",
        "/api/studies/import-pgn",
        Some(json!({ "pgn": pgn })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["title"], "Imported study");
    assert_eq!(body["chapters"], 2);
    let id = body["study_id"].as_str().unwrap().to_owned();
    let chapters = state.db.chapters(&id).unwrap();
    let titles: Vec<_> = chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["Italian", "Chapter 2"]);
    let moves = |board: &rbc_db::Board| {
        let content: serde_json::Value = serde_json::from_str(&board.content_json).unwrap();
        content["moves"].clone()
    };
    let boards = state.db.chapter_boards(&chapters[0]).unwrap();
    assert_eq!(boards.len(), 1);
    assert_eq!(moves(&boards[0]), json!(["e4", "e5", "Nf3"]));

    let (status, bundle) = call(&state, "GET", &format!("/api/studies/{id}/bundle"), None).await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    let (status, body) = call(&state, "POST", "/api/studies/import", Some(bundle)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["chapters"].clone(), body["boards"].clone()),
        (json!(2), json!(2))
    );
    let copy = state
        .db
        .chapters(body["study_id"].as_str().unwrap())
        .unwrap();
    let imported: Vec<_> = state
        .db
        .chapter_boards(&copy[0])
        .unwrap()
        .into_iter()
        .filter(|board| board.title == "Imported")
        .collect();
    assert_eq!(imported.len(), 1);
    assert_eq!(moves(&imported[0]), json!(["e4", "e5", "Nf3"]));
}

/// The scope Compare and the assistant read stops naming a study once it is
/// deleted, whichever side it was on.
#[tokio::test]
async fn deleting_a_study_ends_a_comparison_that_names_it() {
    let state = state();
    let [left, right] = ["Old", "New"].map(|title| state.db.create_study(title, "").unwrap().id);
    let scope = json!({"left": left, "right": right});
    let (status, body) = call(&state, "PUT", "/api/compare/scope", Some(scope)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let path = format!("/api/studies/{right}");
    let (status, body) = call(&state, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&state, "GET", "/api/compare/scope", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"active": false}));
}

/// A comparison of a study with itself is the caller's mistake, and one with a
/// study that does not exist names nothing.
#[tokio::test]
async fn a_comparison_needs_two_studies_that_exist() {
    let state = state();
    let study = state.db.create_study("Only", "").unwrap().id;
    let put = |right: &str| json!({"left": study, "right": right});

    let (status, body) = call(&state, "PUT", "/api/compare/scope", Some(put(&study))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "a study cannot be compared with itself");
    let (status, body) = call(&state, "PUT", "/api/compare/scope", Some(put("gone"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not found");
    let (_, body) = call(&state, "GET", "/api/compare/scope", None).await;
    assert_eq!(body, json!({"active": false}));
}
