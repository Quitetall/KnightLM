//! Progress: per user, per chapter, and separate from the study's content.

use rbc_db::Db;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn study_with_two_chapters(db: &Db) -> (String, String, String) {
    let study = db.create_study("Openings", "").expect("study");
    let (one, _) = db.add_chapter(&study.id, "One", START, "").expect("one");
    let (two, _) = db.add_chapter(&study.id, "Two", START, "").expect("two");
    (study.id, one.id, two.id)
}

#[test]
fn progress_is_per_user_and_does_not_leak_between_them() {
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);

    db.set_study_progress(&study, &one, "", "alex", true, Some(1), None, Some(0), None)
        .expect("alex");
    db.set_study_progress(
        &study,
        &one,
        "",
        "sam",
        false,
        Some(3),
        Some(0.5),
        Some(1),
        Some(0.2),
    )
    .expect("sam");

    let alex = db.study_progress(&study, "alex").expect("alex rows");
    let sam = db.study_progress(&study, "sam").expect("sam rows");
    let nobody = db.study_progress(&study, "nobody").expect("none");

    assert_eq!(alex.len(), 1);
    assert!(alex[0].completed, "alex finished it");
    assert_eq!(alex[0].attempts, 1);

    assert_eq!(sam.len(), 1);
    assert!(!sam[0].completed, "sam has not");
    assert_eq!(sam[0].attempts, 3, "and has his own attempt count");
    assert_eq!(sam[0].score, Some(0.5));

    assert!(
        nobody.is_empty(),
        "a user who has never opened it sees no progress"
    );
}

#[test]
fn deleting_a_chapter_deletes_its_progress_and_only_its_progress() {
    let db = Db::open_memory().expect("db");
    let (study, one, two) = study_with_two_chapters(&db);
    for chapter in [&one, &two] {
        db.set_study_progress(
            &study,
            chapter,
            "",
            "you",
            true,
            Some(1),
            None,
            Some(0),
            None,
        )
        .expect("ticked");
    }
    assert!(db.delete_chapter(&study, &one).expect("deleted"));
    // Counted in the table itself: study_progress() already hides the rows of a
    // chapter that is gone.
    let stored = |chapter: &str| -> i64 {
        db.connection_for_test()
            .query_row(
                "SELECT COUNT(*) FROM study_progress WHERE study_id = ?1 AND chapter_id = ?2",
                [study.as_str(), chapter],
                |row| row.get(0),
            )
            .expect("count")
    };
    assert_eq!(stored(&one), 0);
    assert_eq!(stored(&two), 1);
}

#[test]
fn progress_keeps_the_reserved_fields_for_later() {
    // Score, hints and mastery are recorded now and unused by the UI: a schema
    // that records them cannot be retrofitted without a migration.
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);
    db.set_study_progress(
        &study,
        &one,
        "",
        "you",
        false,
        Some(4),
        Some(0.75),
        Some(2),
        Some(0.4),
    )
    .expect("progress");
    let rows = db.study_progress(&study, "you").expect("rows");
    assert_eq!(rows[0].attempts, 4);
    assert_eq!(rows[0].score, Some(0.75));
    assert_eq!(rows[0].hints, 2);
    assert_eq!(rows[0].mastery, Some(0.4));
}

#[test]
fn progress_changes_nothing_about_the_study_or_its_versions() {
    // Progress is a reader's state, not the document: a published bundle must not
    // change because someone ticked a chapter.
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);
    db.publish_study(&study, 1).expect("publish");
    let before = db.study(&study).expect("study").expect("present");
    let bundle_before = db
        .study_versions(&study)
        .expect("versions")
        .into_iter()
        .next()
        .expect("a version")
        .bundle_json;

    db.set_study_progress(&study, &one, "", "you", true, Some(1), None, Some(0), None)
        .expect("progress");

    let after = db.study(&study).expect("study").expect("present");
    let bundle_after = db
        .study_versions(&study)
        .expect("versions")
        .into_iter()
        .next()
        .expect("a version")
        .bundle_json;
    assert_eq!(before.updated, after.updated, "the study was not touched");
    assert_eq!(
        before.current_version, after.current_version,
        "and no version was made"
    );
    assert_eq!(
        bundle_before, bundle_after,
        "a published bundle is not affected by reading"
    );
    assert!(
        !bundle_after.contains("completed"),
        "progress is not part of the document"
    );
}

#[test]
fn progress_is_per_study_even_for_the_same_chapter_title() {
    let db = Db::open_memory().expect("db");
    let first = study_with_two_chapters(&db);
    let second = study_with_two_chapters(&db);
    db.set_study_progress(
        &first.0,
        &first.1,
        "",
        "you",
        true,
        Some(1),
        None,
        Some(0),
        None,
    )
    .expect("first");
    let other = db.study_progress(&second.0, "you").expect("second");
    assert!(
        other.is_empty(),
        "one study's progress says nothing about another's"
    );
}

fn run(chapter: &str, board: &str, moves: u32, missed: u32, hints: u32) -> rbc_wire::PracticeRun {
    rbc_wire::PracticeRun {
        chapter_id: chapter.into(),
        board_id: board.into(),
        user: "you".into(),
        moves,
        missed,
        hints,
    }
}

#[test]
fn a_practice_run_records_attempts_hints_and_the_first_try_score() {
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);
    let board = db.chapters(&study).expect("chapters")[0]
        .primary_board_id
        .clone();

    let first = db
        .record_practice(&study, &run(&one, &board, 4, 1, 2))
        .expect("run");
    assert!(first.completed);
    assert_eq!(
        (first.attempts, first.score, first.hints),
        (1, Some(0.75), 2)
    );

    // Ticking the chapter off and on again keeps what practice recorded.
    for completed in [false, true] {
        db.set_study_progress(
            &study, &one, &board, "you", completed, None, None, None, None,
        )
        .expect("ticked");
    }
    let kept = db.study_progress(&study, "you").expect("rows").remove(0);
    assert_eq!((kept.attempts, kept.score, kept.hints), (1, Some(0.75), 2));

    let again = db
        .record_practice(&study, &run(&one, &board, 4, 0, 0))
        .expect("run");
    assert_eq!(
        (again.attempts, again.score, again.hints),
        (2, Some(1.0), 0)
    );
}

#[test]
fn ticking_a_chapter_keeps_which_board_was_practised_last() {
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);
    let first = db.chapters(&study).expect("chapters")[0]
        .primary_board_id
        .clone();
    let second = db
        .add_board_to_chapter(&study, &one, "Line", START, "{}")
        .expect("board")
        .id;

    db.record_practice(&study, &run(&one, &first, 4, 2, 0))
        .expect("first run");
    db.record_practice(&study, &run(&one, &second, 4, 0, 0))
        .expect("second run");
    let practised = |db: &Db, board: &str| {
        db.study_progress(&study, "you")
            .expect("rows")
            .into_iter()
            .find(|row| row.board_id == board)
            .expect("row")
            .last_seen
    };
    let before = practised(&db, &first);
    // `last_seen` counts seconds: wait one out so a rewrite would show.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for completed in [false, true] {
        db.set_study_progress(
            &study, &one, &first, "you", completed, None, None, None, None,
        )
        .expect("ticked");
    }
    assert_eq!(practised(&db, &first), before);
    assert!(practised(&db, &second) >= practised(&db, &first));
}

#[test]
fn a_practice_run_that_cannot_be_is_refused() {
    let db = Db::open_memory().expect("db");
    let (study, one, _) = study_with_two_chapters(&db);
    let chapters = db.chapters(&study).expect("chapters");
    let board = &chapters[0].primary_board_id;
    let other_board = &chapters[1].primary_board_id;
    let kind = |run: rbc_wire::PracticeRun| match db
        .record_practice(&study, &run)
        .unwrap_err()
        .downcast_ref()
    {
        Some(rbc_db::Refusal::Invalid(_)) => "invalid",
        Some(rbc_db::Refusal::NotFound(_)) => "not found",
        other => panic!("{other:?}"),
    };
    assert_eq!(
        kind(run(&one, board, 2, 3, 0)),
        "invalid",
        "more missed than moves"
    );
    assert_eq!(
        kind(run(&one, other_board, 2, 0, 0)),
        "invalid",
        "another chapter's board"
    );
    assert_eq!(kind(run("nosuch", board, 2, 0, 0)), "not found");
    assert!(db.study_progress(&study, "you").expect("rows").is_empty());
}
