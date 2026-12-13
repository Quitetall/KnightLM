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

/// A PGN import stores a chapter per game, each board holding its moves.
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
}

/// A Lichess study comes in with its commentary, move marks, arrows and
/// circles, and each variation as another board of its chapter.
#[tokio::test]
async fn a_lichess_study_keeps_its_comments_marks_shapes_and_variations() {
    let state = state();
    let pgn = r#"[Event "Openings: Italian"]
[Site "https://lichess.org/study/abcd1234/efgh5678"]
[Result "*"]
[Variant "Standard"]
[StudyName "Openings"]
[ChapterName "Italian"]

{ The Italian Game. [%csl Ge4] } 1. e4 e5 2. Nf3 Nc6 3. Bc4 $1 { Eyes f7. [%cal Gc4f7,Rd1h5] } 3... Bc5 (3... Nf6 $5 { The Two Knights. }) *

[Event "Openings: Fischer random"]
[Variant "Chess960"]
[FEN "qnrbkrbn/pppppppp/8/8/8/8/PPPPPPPP/QNRBKRBN w FCfc - 0 1"]
[ChapterName "Fischer random"]

1. h3 h6 2. Bh2 Bh7 3. O-O *
"#;
    let (status, body) = call(
        &state,
        "POST",
        "/api/studies/import-pgn",
        Some(json!({ "pgn": pgn })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let imported: rbc_wire::StudyImported = serde_json::from_value(body).unwrap();
    assert_eq!(
        (imported.title.as_str(), imported.chapters, imported.boards),
        ("Openings", 2, 3)
    );
    let chapters = state.db.chapters(&imported.study_id).unwrap();
    assert_eq!(chapters[0].title, "Italian");
    let boards = state.db.chapter_boards(&chapters[0]).unwrap();
    assert_eq!(chapters[0].primary_board_id, boards[0].id);
    let content = |board: &rbc_db::Board| -> serde_json::Value {
        serde_json::from_str(&board.content_json).unwrap()
    };
    let main = content(&boards[0]);
    assert_eq!(
        main["moves"],
        json!(["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5"])
    );
    assert_eq!(
        main["annotations"],
        json!([{"ply": 4, "nag": "!", "comment": "Eyes f7."}])
    );
    assert_eq!(
        main["ply_shapes"],
        json!({
            "0": [{"kind": "circle", "square": "e4", "color": "green"}],
            "5": [
                {"kind": "arrow", "from": "c4", "to": "f7", "color": "green"},
                {"kind": "arrow", "from": "d1", "to": "h5", "color": "red"},
            ],
        })
    );
    assert_eq!(main["notes_md"], "The Italian Game.");
    assert_eq!(boards[1].title, "3...Nf6 (var.)");
    assert_eq!(
        content(&boards[1]),
        json!({"moves": ["Nf6"], "annotations": [{"ply": 0, "nag": "!?", "comment": "The Two Knights."}]})
    );
    let fischer = state.db.chapter_boards(&chapters[1]).unwrap();
    assert_eq!(fischer[0].variant, "chess960");

    let (status, body) = call(
        &state,
        "POST",
        "/api/studies/import-pgn",
        Some(json!({ "pgn": "1. e4 e5 2. Ke3 *" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "game 1: move 3 (Ke3) is not legal");
}

/// A bundle without its ids, the primary named by its place in the chapter:
/// what an import must give back.
fn without_ids(mut bundle: serde_json::Value) -> serde_json::Value {
    bundle.as_object_mut().unwrap().remove("id");
    for chapter in bundle["chapters"].as_array_mut().unwrap() {
        let primary = chapter["primary_board_id"].clone();
        let boards = chapter["boards"].as_array_mut().unwrap();
        let index = boards.iter().position(|board| board["id"] == primary);
        for board in boards.iter_mut() {
            board.as_object_mut().unwrap().remove("id");
        }
        let chapter = chapter.as_object_mut().unwrap();
        chapter.remove("id");
        chapter.insert("primary_board_id".into(), json!(index));
    }
    bundle
}

/// Export then import through the routes gives the same study back: chapters,
/// boards and which is primary, titles, variants, start positions, moves,
/// comments, marks, shapes, metadata, notes, tags and lineage.
#[tokio::test]
async fn a_study_survives_export_and_import_through_the_routes() {
    let state = state();
    let db = &state.db;
    let start = knightlm_core::state::START_FEN;
    let original = db.create_study("Ruy Lopez", "the main lines").unwrap();
    let (chapter, main) = db
        .add_chapter(&original.id, "Morphy", start, "## notes")
        .unwrap();
    db.update_board_content(
        &main.id,
        1,
        &json!({
            "moves": ["e4", "e5", "Nf3", "Nc6", "Bb5"],
            "annotations": [{"ply": 4, "nag": "!", "comment": "the Spanish"}],
            "ply_shapes": {"5": [{"kind": "arrow", "from": "b5", "to": "c6", "color": "red"}]},
            "arrows": [{"from": "e2", "to": "e4", "color": "green"}],
            "notes_md": "board notes",
            "metadata": {"source": "book"},
        })
        .to_string(),
        Some("test"),
    )
    .unwrap();
    let line = db
        .add_board_to_chapter(
            &original.id,
            &chapter.id,
            "Steinitz",
            start,
            r#"{"moves":["e4","d6"]}"#,
        )
        .unwrap();
    db.set_chapter_primary_board(&original.id, &chapter.id, &line.id)
        .unwrap();
    let chess960 = "qnrbkrbn/pppppppp/8/8/8/8/PPPPPPPP/QNRBKRBN w FCfc - 0 1";
    db.add_chapter(&original.id, "Fischer random", chess960, "")
        .unwrap();
    db.update_study(&original.id, None, None, Some(&["open".into()]))
        .unwrap();
    db.publish_study(&original.id, 1).unwrap();
    let version = db.study_versions(&original.id).unwrap()[0].version;
    let study = db.branch_study_from_version(&original.id, version).unwrap();

    let (status, bundle) = call(
        &state,
        "GET",
        &format!("/api/studies/{}/bundle", study.id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    assert_eq!(bundle["tags"], json!(["open"]));
    assert_eq!(bundle["chapters"][1]["boards"][0]["variant"], "chess960");
    let (status, body) = call(&state, "POST", "/api/studies/import", Some(bundle.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let imported: rbc_wire::StudyImported = serde_json::from_value(body).unwrap();
    assert_eq!((imported.chapters, imported.boards), (2, 3));
    let path = format!("/api/studies/{}/bundle", imported.study_id);
    let (status, again) = call(&state, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(without_ids(again), without_ids(bundle));

    let chapters = db.chapters(&imported.study_id).unwrap();
    let boards = db.chapter_boards(&chapters[0]).unwrap();
    assert_eq!(boards.len(), 2, "no empty board beside the bundle's two");
    let primary = boards
        .iter()
        .find(|board| board.id == chapters[0].primary_board_id);
    assert_eq!(primary.map(|board| board.title.as_str()), Some("Steinitz"));
    assert_eq!(
        state.db.chapter_boards(&chapters[1]).unwrap()[0].variant,
        "chess960"
    );
}

/// A bundle the import cannot read is the caller's mistake, and stores nothing.
#[tokio::test]
async fn a_bundle_that_cannot_be_read_is_refused() {
    let state = state();
    for bundle in [
        json!({"hello": "world"}),
        json!({"schema": "rbc-study/1", "title": "T", "chapters": [
            {"title": "C", "boards": [{"pgn": "1. e4 e5 2. Ke3 *"}]}
        ]}),
    ] {
        let (status, body) = call(&state, "POST", "/api/studies/import", Some(bundle)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(state.db.studies().unwrap().is_empty());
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

/// Versions are numbered from 1, a study is published again after it is
/// reopened, a branch takes the latest version, and a draft that never was
/// published has none to branch from.
#[tokio::test]
async fn study_versions_publish_reopen_and_branch_through_the_routes() {
    let state = state();
    let id = state.db.create_study("Openings", "").unwrap().id;
    let route = |tail: &str| format!("/api/studies/{id}/{tail}");

    let (status, body) = call(&state, "POST", &route("branch"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("copy it instead"),
        "{body}"
    );

    let publish = |expected: i64| json!({"expected_version": expected});
    let (status, body) = call(&state, "POST", &route("publish"), Some(publish(1))).await;
    assert_eq!(
        (status, body["version"].clone()),
        (StatusCode::OK, json!(1)),
        "{body}"
    );
    let (status, body) = call(&state, "POST", &route("reopen"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["lifecycle"], "draft");
    let (status, body) = call(&state, "POST", &route("publish"), Some(publish(1))).await;
    assert_eq!(
        (status, body["version"].clone()),
        (StatusCode::OK, json!(2)),
        "{body}"
    );

    let (status, body) = call(&state, "GET", &route("versions"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let versions: Vec<rbc_wire::StudyVersionSummary> = serde_json::from_value(body).unwrap();
    let numbers: Vec<i64> = versions.iter().map(|version| version.version).collect();
    assert_eq!(numbers, [1, 2]);

    let (status, body) = call(&state, "POST", &route("branch"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let branch: rbc_wire::Study = serde_json::from_value(body).unwrap();
    let metadata: serde_json::Value = serde_json::from_str(&branch.metadata_json).unwrap();
    assert_eq!(metadata["branched_from"]["version"], 2);
}

/// Deleting a locked study is refused until it is unlocked; a published one is
/// deleted when asked.
#[tokio::test]
async fn a_locked_study_is_deleted_only_once_unlocked() {
    let state = state();
    let id = state.db.create_study("Openings", "").unwrap().id;
    state.db.publish_study(&id, 1).unwrap();
    let path = format!("/api/studies/{id}");
    let lock = |locked: bool| json!({ "locked": locked });

    let (status, _) = call(&state, "POST", &format!("{path}/lock"), Some(lock(true))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&state, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "study is locked; unlock it to delete it");
    let (status, _) = call(&state, "POST", &format!("{path}/lock"), Some(lock(false))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&state, "DELETE", &path, None).await;
    assert_eq!((status, body), (StatusCode::OK, json!({"removed": true})));
    assert!(state.db.study(&id).unwrap().is_none());
}

/// A finished practice run is recorded with the chapter's progress, so
/// Compare shows a score; ticking the chapter afterwards keeps it.
#[tokio::test]
async fn a_practice_run_gives_compare_a_score() {
    let state = state();
    let start = knightlm_core::state::START_FEN;
    let [left, right] = ["Before", "After"].map(|title| {
        let id = state.db.create_study(title, "").unwrap().id;
        state.db.add_chapter(&id, "One", start, "").unwrap();
        id
    });
    let chapter = state.db.chapters(&right).unwrap().remove(0);
    let practice = json!({
        "chapter_id": chapter.id, "board_id": chapter.primary_board_id,
        "user": "you", "moves": 5, "missed": 1, "hints": 1,
    });
    let path = format!("/api/studies/{right}/practice");
    let (status, body) = call(&state, "POST", &path, Some(practice)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row: rbc_wire::StudyProgress = serde_json::from_value(body).unwrap();
    assert_eq!(
        (row.completed, row.attempts, row.score, row.hints),
        (true, 1, Some(0.8), 1)
    );

    let tick = json!({"chapter_id": chapter.id, "board_id": chapter.primary_board_id, "user": "you", "completed": true});
    let path = format!("/api/studies/{right}/progress");
    let (status, body) = call(&state, "PUT", &path, Some(tick)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let path = format!("/api/compare?left={left}&right={right}&user=you");
    let (status, body) = call(&state, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let report: rbc_wire::DiffReport = serde_json::from_value(body).unwrap();
    let progress = report.chapters[0].progress.clone().unwrap();
    assert_eq!(
        (progress.left_score, progress.right_score),
        (None, Some(0.8))
    );

    let wrong = json!({"chapter_id": chapter.id, "board_id": chapter.primary_board_id, "moves": 1, "missed": 2});
    let path = format!("/api/studies/{right}/practice");
    let (status, body) = call(&state, "POST", &path, Some(wrong)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

/// A study exports as PGN, one game per chapter board with its commentary,
/// and that PGN imports again with the commentary on its boards.
#[tokio::test]
async fn a_study_exports_as_pgn_that_imports_again() {
    let state = state();
    let start = knightlm_core::state::START_FEN;
    let id = state.db.create_study("Openings", "").unwrap().id;
    let (chapter, main) = state.db.add_chapter(&id, "Italian", start, "").unwrap();
    let content = json!({
        "moves": ["e4", "e5", "Nf3"],
        "annotations": [{"ply": 2, "nag": "!", "comment": "Develops."}],
        "ply_shapes": {"3": [{"kind": "arrow", "from": "f3", "to": "e5", "color": "red"}]},
    });
    state
        .db
        .update_board_content(&main.id, 1, &content.to_string(), None)
        .unwrap();
    state
        .db
        .add_board_to_chapter(
            &id,
            &chapter.id,
            "Petrov",
            start,
            r#"{"moves":["e4","e5","Nf3","Nf6"]}"#,
        )
        .unwrap();
    state.db.add_chapter(&id, "Empty", start, "").unwrap();

    let (status, body) = call(&state, "GET", &format!("/api/studies/{id}/pgn"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let pgn = body.as_str().unwrap().to_owned();
    assert!(pgn.contains("[Event \"Openings: Italian\"]"), "{pgn}");
    assert!(pgn.contains("[ChapterName \"Italian: Petrov\"]"), "{pgn}");
    assert!(
        pgn.contains("1. e4 e5 2. Nf3 $1 {Develops. [%cal Rf3e5]} *"),
        "{pgn}"
    );

    let (status, body) = call(
        &state,
        "POST",
        "/api/studies/import-pgn",
        Some(json!({ "pgn": pgn })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let imported: rbc_wire::StudyImported = serde_json::from_value(body).unwrap();
    assert_eq!(
        (imported.title.as_str(), imported.chapters),
        ("Openings", 3)
    );
    let chapters = state.db.chapters(&imported.study_id).unwrap();
    let titles: Vec<&str> = chapters
        .iter()
        .map(|chapter| chapter.title.as_str())
        .collect();
    assert_eq!(titles, ["Italian", "Italian: Petrov", "Empty"]);
    let board = &state.db.chapter_boards(&chapters[0]).unwrap()[0];
    let read: serde_json::Value = serde_json::from_str(&board.content_json).unwrap();
    assert_eq!(read, content);

    let (status, _) = call(&state, "GET", "/api/studies/gone/pgn", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_chapter_or_board_from_a_bad_position_is_refused() {
    let state = state();
    let study = state.db.create_study("Positions", "").unwrap();
    let chapters = format!("/api/studies/{}/chapters", study.id);
    let (status, body) = call(
        &state,
        "POST",
        &chapters,
        Some(json!({"title": "Bad", "start_fen": "rnbqkbnr/pppppppp w"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("not a valid position")
    );

    let (status, body) = call(&state, "POST", &chapters, Some(json!({"title": "Good"}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let chapter = body["chapter"]["id"].as_str().unwrap().to_owned();
    let boards = format!("{chapters}/{chapter}/boards");
    let (status, body) = call(&state, "POST", &boards, Some(json!({"fen": "junk"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(state.db.chapters(&study.id).unwrap().len(), 1);
}
