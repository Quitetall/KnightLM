//! Publish, branch, lock and provenance: the rules that make a version worth
//! citing.

use rbc_db::{Db, Refusal};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn study_with_a_chapter(db: &Db) -> String {
    let study = db.create_study("Openings", "a study").expect("study");
    db.add_chapter(&study.id, "Italian", START, "## notes")
        .expect("chapter");
    study.id
}

#[test]
fn publishing_freezes_the_content_it_published() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);

    let version = db.publish_study(&id, 1).expect("publish");
    let frozen: rbc_db::StudyVersion = db
        .study_versions(&id)
        .expect("versions")
        .into_iter()
        .find(|v| v.version == version.version)
        .expect("the version exists");
    let bundle: serde_json::Value = serde_json::from_str(&frozen.bundle_json).expect("bundle");
    assert_eq!(bundle["schema"], serde_json::json!("rbc-study/1"));
    assert_eq!(bundle["chapters"].as_array().expect("chapters").len(), 1);

    let edit = db
        .add_chapter(&id, "Berlin", START, "")
        .expect_err("published study is read-only");
    assert!(edit.to_string().contains("branch a draft"));
    let stored_again = db.study_versions(&id).expect("versions").remove(0);
    assert_eq!(stored_again.bundle_json, frozen.bundle_json);
    let again: serde_json::Value = serde_json::from_str(&stored_again.bundle_json).expect("bundle");
    assert_eq!(
        again["chapters"].as_array().expect("chapters").len(),
        1,
        "the version still describes one chapter"
    );
    let now = db.study(&id).expect("study").expect("present");
    assert_eq!(db.chapters(&id).expect("chapters").len(), 1);
    assert_eq!(
        now.current_version, version.version,
        "publishing is the only bump"
    );
}

#[test]
fn a_branch_records_where_it_came_from() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    db.publish_study(&id, 1).expect("publish");

    let branch = db.branch_study_from_version(&id, 1).expect("branch");
    assert_ne!(branch.id, id, "a branch is its own study");
    assert_eq!(branch.lifecycle, "draft", "a branch starts editable");
    // Adding the copied chapter bumps the draft's counter, exactly as it would
    // for any study; what matters is that it starts from no published version of
    // its own.
    assert_eq!(
        db.study_versions(&branch.id).expect("versions").len(),
        0,
        "a branch has published nothing yet"
    );
    let metadata: serde_json::Value =
        serde_json::from_str(&branch.metadata_json).expect("metadata");
    assert_eq!(metadata["branched_from"]["study_id"], serde_json::json!(id));
    assert_eq!(metadata["branched_from"]["version"], serde_json::json!(1));

    // The chapters came with it, and the branch is editable while the original
    // is still published.
    let chapters = db.chapters(&branch.id).expect("chapters");
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].title, "Italian");
    db.add_chapter(&branch.id, "A new idea", START, "")
        .expect("the branch takes new chapters");
    assert_eq!(
        db.chapters(&id).expect("chapters").len(),
        1,
        "and the original did not grow"
    );
}

#[test]
fn a_branch_takes_the_description_and_tags_its_version_froze() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    db.update_study(&id, None, None, Some(&["open".to_string()]))
        .expect("tag");
    db.publish_study(&id, 1).expect("publish");
    db.reopen_study(&id).expect("reopen");
    db.update_study(&id, None, Some("rewritten"), Some(&["closed".to_string()]))
        .expect("retag");

    let branch = db.branch_study_from_version(&id, 1).expect("branch");
    assert_eq!(branch.tags_json, r#"["open"]"#);
    assert_eq!(branch.description_md, "a study");
}

#[test]
fn a_lock_refuses_writes_without_publishing_anything() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);

    let before = db.study(&id).expect("study").expect("present");
    let locked = db.lock_study(&id, true).expect("lock");
    assert!(locked.locked);
    assert_eq!(locked.lifecycle, "draft", "a lock is not a publish");
    assert_eq!(
        locked.current_version, before.current_version,
        "and locking makes no version"
    );
    assert_eq!(
        db.study_versions(&id).expect("versions").len(),
        0,
        "nothing was published"
    );

    for refused in [
        db.add_chapter(&id, "Berlin", START, "").map(drop),
        db.update_study(&id, Some("Renamed"), None, None).map(drop),
        db.publish_study(&id, 1).map(drop),
    ] {
        let error = refused.expect_err("a locked study takes no edits");
        assert!(
            matches!(error.downcast_ref(), Some(Refusal::Invalid(why)) if why.contains("locked")),
            "{error}"
        );
    }

    let unlocked = db.lock_study(&id, false).expect("unlock");
    assert!(!unlocked.locked);
    db.add_chapter(&id, "Berlin", START, "")
        .expect("an unlocked study takes edits again");
}

#[test]
fn reordering_with_a_partial_list_keeps_every_chapter_in_one_order() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    db.add_chapter(&id, "Berlin", START, "").expect("two");
    db.add_chapter(&id, "Sicilian", START, "").expect("three");
    let order = || -> Vec<(i64, String)> {
        let chapters = db.chapters(&id).expect("chapters").into_iter();
        chapters.map(|c| (c.ordinal, c.title)).collect()
    };
    let ids: Vec<String> = db
        .chapters(&id)
        .expect("chapters")
        .into_iter()
        .map(|c| c.id)
        .collect();

    db.reorder_chapters(&id, std::slice::from_ref(&ids[2]))
        .expect("one chapter to the front");
    let moved = [(1, "Sicilian"), (2, "Italian"), (3, "Berlin")].map(|(n, t)| (n, t.to_owned()));
    assert_eq!(order(), moved);

    for wrong in [
        [ids[0].clone(), ids[0].clone()],
        [ids[0].clone(), "nosuch".to_owned()],
    ] {
        let error = db.reorder_chapters(&id, &wrong).expect_err("refused");
        assert!(matches!(error.downcast_ref(), Some(Refusal::Invalid(_))));
        assert_eq!(order(), moved, "a refused order changed nothing");
    }
}

/// The counter on a study compares these rows with the chapters it has.
#[test]
fn progress_belongs_to_a_chapter_the_study_has() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let (berlin, _) = db.add_chapter(&id, "Berlin", START, "").expect("two");
    let other = study_with_a_chapter(&db);
    let elsewhere = db.chapters(&other).expect("chapters").remove(0).id;
    let tick = |chapter: &str| {
        db.set_study_progress(&id, chapter, "", "you", true, Some(1), None, Some(0), None)
    };

    tick(&db.chapters(&id).expect("chapters")[0].id).expect("one");
    tick(&berlin.id).expect("two");
    for unknown in ["nosuch", elsewhere.as_str()] {
        let error = tick(unknown).expect_err("not a chapter of this study");
        assert!(matches!(error.downcast_ref(), Some(Refusal::NotFound(_))));
    }
    assert_eq!(db.study_progress(&id, "you").expect("rows").len(), 2);

    assert!(db.delete_chapter(&id, &berlin.id).expect("delete"));
    assert_eq!(
        db.study_progress(&id, "you").expect("rows").len(),
        1,
        "a deleted chapter is not counted"
    );
}

/// The server answers 404, 400 or 409 by the kind, so a caller's mistake must
/// not come back as a database failure.
#[test]
fn a_refused_request_says_what_kind_it_is() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let chapter = db.chapters(&id).expect("chapters").remove(0).id;
    let kind = |error: anyhow::Error| match error.downcast_ref::<Refusal>() {
        Some(Refusal::NotFound(_)) => "not found",
        Some(Refusal::Conflict(_)) => "conflict",
        Some(Refusal::Invalid(_)) => "invalid",
        None => panic!("not a refusal: {error}"),
    };

    for error in [
        db.copy_study("nosuch").map(drop).unwrap_err(),
        db.branch_study_from_version(&id, 9).map(drop).unwrap_err(),
        db.lock_study("nosuch", true).map(drop).unwrap_err(),
        db.update_chapter(&id, "nosuch", Some("x"), None)
            .map(drop)
            .unwrap_err(),
        db.copy_board("nosuch", None, None, None)
            .map(drop)
            .unwrap_err(),
        db.rename_ai_session("nosuch", "x").map(drop).unwrap_err(),
    ] {
        assert_eq!(kind(error), "not found");
    }
    let stale = db.publish_study(&id, 7).map(drop).unwrap_err();
    assert_eq!(kind(stale), "conflict");
    let elsewhere = db
        .set_chapter_primary_board(&id, &chapter, "nosuch")
        .map(drop)
        .unwrap_err();
    assert_eq!(kind(elsewhere), "invalid");
}

#[test]
fn branching_from_a_version_that_does_not_exist_is_refused() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let failure = db
        .branch_study_from_version(&id, 9)
        .expect_err("no such version");
    assert!(
        format!("{failure}").contains('9'),
        "the refusal names the version: {failure}"
    );
}

/// The published boards are read-only, so a branch that pointed at them (or
/// came with empty ones) could not continue the work it branched from.
#[test]
fn a_branch_and_a_copy_hold_editable_copies_of_every_board() {
    let db = Db::open_memory().expect("db");
    let study = db.create_study("Endgames", "").expect("study").id;
    let fen = "4k3/8/4K3/4P3/8/8/8/8 w - - 0 1";
    let (chapter, primary) = db.add_chapter(&study, "Opposition", fen, "").expect("one");
    db.update_board_content(&primary.id, 1, r#"{"moves":["Kd6"]}"#, None)
        .expect("moves");
    db.add_board_to_chapter(&study, &chapter.id, "Line", START, r#"{"moves":["e4"]}"#)
        .expect("a second board");
    // This chapter shows the first one's boards.
    db.duplicate_chapter(&study, &chapter.id).expect("again");
    db.publish_study(&study, 1).expect("publish");

    let branch = db.branch_study_from_version(&study, 1).expect("branch");
    let copy = db.copy_study(&study).expect("copy");
    for made in [branch, copy] {
        let chapters = db.chapters(&made.id).expect("chapters");
        let titles: Vec<&str> = chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Opposition", "Opposition (copy)"]);
        for chapter in &chapters {
            let boards = db.boards("study_chapter", &chapter.id).expect("boards");
            let ids: Vec<&str> = boards.iter().map(|board| board.id.as_str()).collect();
            assert_eq!(chapter.board_ids_json, serde_json::json!(ids).to_string());
            assert_eq!(boards.len(), 2, "{} in {}", chapter.title, made.title);
            assert_eq!(boards[1].content_json, r#"{"moves":["e4"]}"#);
            let board = db.board(&chapter.primary_board_id).unwrap().expect("board");
            assert_ne!(board.id, primary.id, "not the published board");
            assert_eq!(board.start_fen, fen);
            assert_eq!(board.content_json, r#"{"moves":["Kd6"]}"#);
            db.update_board_content(&board.id, board.revision, "{}", None)
                .expect("the new draft is editable");
        }
    }
}

/// The boards a duplicated chapter shows belong to the original chapter, so a
/// version must hold them even when that chapter is gone.
#[test]
fn a_version_holds_the_boards_of_a_chapter_that_outlived_its_original() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let original = db.chapters(&id).expect("chapters").remove(0).id;
    db.add_board_to_chapter(&id, &original, "Line", START, r#"{"moves":["e4"]}"#)
        .expect("a second board");
    db.duplicate_chapter(&id, &original).expect("again");
    assert!(db.delete_chapter(&id, &original).expect("delete"));
    db.publish_study(&id, 1).expect("publish");
    let branched = || {
        let branch = db.branch_study_from_version(&id, 1).expect("branch");
        let chapter = db.chapters(&branch.id).expect("chapters").remove(0).id;
        let boards = db.boards("study_chapter", &chapter).expect("boards");
        let moves = boards.into_iter().map(|board| board.content_json);
        moves.collect::<Vec<_>>()
    };

    let bundle = db.study_versions(&id).expect("versions").remove(0);
    let mut bundle: serde_json::Value = serde_json::from_str(&bundle.bundle_json).expect("bundle");
    let boards = bundle["chapters"][0]["boards"].as_array_mut();
    let boards = boards.expect("boards");
    assert_eq!(boards.len(), 2, "the version is complete on its own");
    assert_eq!(branched(), ["{}", r#"{"moves":["e4"]}"#]);

    // Versions published before they held these boards are still branched whole.
    boards.clear();
    db.connection_for_test()
        .execute(
            "UPDATE study_versions SET bundle_json = ?1",
            [bundle.to_string()],
        )
        .unwrap();
    assert_eq!(branched(), ["{}", r#"{"moves":["e4"]}"#]);
}

/// A copy that fails part-way leaves no half-built study behind.
#[test]
fn a_failed_branch_or_copy_leaves_nothing() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    db.publish_study(&id, 1).expect("publish");
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON study_chapters
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.copy_study(&id).is_err());
    assert!(db.branch_study_from_version(&id, 1).is_err());
    assert_eq!(db.studies().expect("studies").len(), 1);
}

#[test]
fn a_copy_keeps_provenance_of_what_it_came_from() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let copy = db.copy_study(&id).expect("copy");
    assert_ne!(copy.id, id);
    assert_eq!(copy.lifecycle, "draft");
    assert_eq!(db.chapters(&copy.id).expect("chapters").len(), 1);
}

#[test]
fn a_study_is_published_as_v1_then_again_as_v2_and_v3() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);

    let first = db.publish_study(&id, 1).expect("publish");
    assert_eq!(first.version, 1, "the first version is 1");
    assert!(db.add_chapter(&id, "Berlin", START, "").is_err());

    let reopened = db.reopen_study(&id).expect("reopen");
    assert_eq!(
        (reopened.lifecycle.as_str(), reopened.current_version),
        ("draft", 1)
    );
    db.add_chapter(&id, "Berlin", START, "")
        .expect("a reopened study takes edits");
    let stale = db.publish_study(&id, 0).map(drop).unwrap_err();
    assert!(matches!(stale.downcast_ref(), Some(Refusal::Conflict(_))));
    assert_eq!(db.publish_study(&id, 1).expect("again").version, 2);
    db.reopen_study(&id).expect("reopen");
    assert_eq!(db.publish_study(&id, 2).expect("again").version, 3);

    let versions = db.study_version_list(&id).expect("versions");
    let numbers: Vec<i64> = versions.iter().map(|version| version.version).collect();
    assert_eq!(numbers, [1, 2, 3]);
    let first = db.study_versions(&id).expect("versions").remove(0);
    let first: serde_json::Value = serde_json::from_str(&first.bundle_json).expect("bundle");
    assert_eq!(
        first["chapters"].as_array().expect("chapters").len(),
        1,
        "version 1 still holds what it published"
    );

    db.lock_study(&id, true).expect("lock");
    let locked = db.reopen_study(&id).map(drop).unwrap_err();
    assert!(
        matches!(locked.downcast_ref(), Some(Refusal::Invalid(why)) if why.contains("locked")),
        "{locked}"
    );
}

/// Version numbers already stored are never renumbered: a study an older
/// build published as version 2 publishes 3 next.
#[test]
fn a_version_stored_by_an_older_build_keeps_its_number() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    db.publish_study(&id, 1).expect("publish");
    db.connection_for_test()
        .execute_batch(
            "UPDATE study_versions SET version = 2; UPDATE studies SET current_version = 2;",
        )
        .unwrap();
    db.reopen_study(&id).expect("reopen");
    assert_eq!(db.publish_study(&id, 2).expect("publish").version, 3);
    let versions = db.study_version_list(&id).expect("versions");
    let numbers: Vec<i64> = versions.iter().map(|version| version.version).collect();
    assert_eq!(numbers, [2, 3]);
}

fn board_rows(db: &Db, id: &str) -> (i64, i64) {
    let conn = db.connection_for_test();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [id], |row| row.get(0)).unwrap() };
    (
        count("SELECT COUNT(*) FROM boards WHERE id = ?1"),
        count("SELECT COUNT(*) FROM board_revisions WHERE board_id = ?1"),
    )
}

/// A person deletes a study, published or not: its boards go with it, but a
/// board another study holds or names stays.
#[test]
fn deleting_a_study_removes_its_own_boards_and_keeps_shared_ones() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let original = db.chapters(&id).expect("chapters").remove(0);
    let line = db
        .add_board_to_chapter(&id, &original.id, "Line", START, "{}")
        .expect("board");
    db.update_board_content(&line.id, line.revision, r#"{"moves":["e4"]}"#, None)
        .expect("revision");
    // The copy shows the original's boards, which outlive the original.
    let copy = db.duplicate_chapter(&id, &original.id).expect("copy");
    assert!(db.delete_chapter(&id, &original.id).expect("delete"));
    let named = db
        .add_board_to_chapter(&id, &copy.id, "Named", START, "{}")
        .expect("board");
    let moved = db
        .add_board_to_chapter(&id, &copy.id, "Moved", START, "{}")
        .expect("board");

    let other = study_with_a_chapter(&db);
    let elsewhere = db.chapters(&other).expect("chapters").remove(0);
    db.reparent_board(&moved.id, "study_chapter", &elsewhere.id, moved.revision)
        .expect("moved to the other study");
    db.connection_for_test()
        .execute(
            "UPDATE study_chapters SET board_ids_json = ?1 WHERE id = ?2",
            [
                serde_json::json!([elsewhere.primary_board_id, named.id]).to_string(),
                elsewhere.id.clone(),
            ],
        )
        .unwrap();
    db.publish_study(&id, 1).expect("published");

    assert!(db.delete_study(&id).expect("deleted"));
    assert!(db.study(&id).expect("study").is_none());
    assert!(db.study_version_list(&id).expect("versions").is_empty());
    for gone in [&original.primary_board_id, &line.id] {
        assert_eq!(
            board_rows(&db, gone),
            (0, 0),
            "its own board and revisions go"
        );
    }
    assert_eq!(board_rows(&db, &moved.id).0, 1, "held by the other study");
    assert_eq!(board_rows(&db, &named.id).0, 1, "named by the other study");
    assert_eq!(board_rows(&db, &elsewhere.primary_board_id).0, 1);
    assert!(
        !db.delete_study(&id).expect("again"),
        "nothing left to delete"
    );
}

#[test]
fn a_locked_study_is_not_deleted() {
    let db = Db::open_memory().expect("db");
    let id = study_with_a_chapter(&db);
    let board = db
        .chapters(&id)
        .expect("chapters")
        .remove(0)
        .primary_board_id;
    db.lock_study(&id, true).expect("lock");
    let refused = db.delete_study(&id).map(drop).unwrap_err();
    assert!(
        matches!(refused.downcast_ref(), Some(Refusal::Invalid(why)) if why.contains("unlock")),
        "{refused}"
    );
    assert!(db.study(&id).expect("study").is_some());
    assert_eq!(board_rows(&db, &board).0, 1);
    db.lock_study(&id, false).expect("unlock");
    assert!(db.delete_study(&id).expect("deleted"));
}
