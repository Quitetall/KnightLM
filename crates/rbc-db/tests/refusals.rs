//! A request the database turns down is the caller's mistake and says so; a
//! database that fails is an error, never an empty answer.
#![allow(clippy::unwrap_used)]

use rbc_db::{Db, GameTags, Refusal};

fn kind(error: &anyhow::Error) -> &'static str {
    match error.downcast_ref() {
        Some(Refusal::Invalid(_)) => "invalid",
        Some(Refusal::NotFound(_)) => "not found",
        Some(Refusal::Conflict(_)) => "conflict",
        None => "internal",
    }
}

fn one_game(db: &Db) -> i64 {
    db.import_pgn("[Result \"*\"]\n\n1. e4 e5 *\n", None)
        .unwrap()[0]
}

#[test]
fn bad_positions_and_pgn_are_invalid_input() {
    let db = Db::open_memory().unwrap();
    let cases = [
        (db.search_position("x").err(), "FEN needs 4 or 6 fields"),
        (db.search_position("x x x x").err(), "invalid FEN"),
        (db.explore("x").err(), "FEN needs 4 or 6 fields"),
        (
            db.search_position_variant("x", "atomic").err(),
            "invalid FEN",
        ),
        (
            db.search_position_partial("8/8/8/8/8/8/8/8").err(),
            "partial search needs at least one piece",
        ),
        (db.import_pgn("", None).err(), "no games in PGN"),
        (db.import_pgn("1. e4 Ke3 *", None).err(), "invalid game"),
    ];
    for (error, text) in cases {
        let error = error.expect(text);
        assert_eq!(
            (kind(&error), error.to_string().as_str()),
            ("invalid", text)
        );
    }
}

#[test]
fn collection_names_are_trimmed_present_and_unique() {
    let db = Db::open_memory().unwrap();
    let padded = db.create_collection("  Padded  ", None).unwrap();
    assert_eq!(padded.name, "Padded");
    let other = db.create_collection("Other", None).unwrap();

    assert_eq!(
        kind(&db.create_collection(" ", None).unwrap_err()),
        "invalid"
    );
    assert_eq!(
        kind(&db.rename_collection(other.id, "").unwrap_err()),
        "invalid"
    );
    let taken = db.create_collection("Padded ", None).unwrap_err();
    assert_eq!(kind(&taken), "conflict");
    assert!(taken.to_string().contains("Padded"), "{taken}");
    assert_eq!(
        kind(&db.rename_collection(other.id, "Padded").unwrap_err()),
        "conflict"
    );
    assert!(db.rename_collection(other.id, "Other").unwrap());

    let game = one_game(&db);
    db.add_to_collection(other.id, game).unwrap();
    db.add_to_collection(other.id, game).unwrap();
    for (collection, game) in [(999, game), (other.id, 999)] {
        let error = db.add_to_collection(collection, game).unwrap_err();
        assert_eq!(kind(&error), "not found");
    }
}

#[test]
fn a_game_result_is_one_a_pgn_can_end_with() {
    let db = Db::open_memory().unwrap();
    let id = one_game(&db);
    let set = |result: &str| {
        db.update_tags(
            id,
            &GameTags {
                result: Some(result.into()),
                ..Default::default()
            },
        )
    };
    assert_eq!(kind(&set("abc").unwrap_err()), "invalid");
    assert_eq!(db.get(id).unwrap().unwrap().result, "*");
    assert!(set("1/2-1/2").unwrap());
}

/// An engine run takes seconds. What it found about moves that have since
/// changed, or a game that is gone, is not stored.
#[test]
fn a_report_for_a_game_that_changed_is_not_kept() {
    let db = Db::open_memory().unwrap();
    let id = one_game(&db);
    let read = db.get(id).unwrap().unwrap();
    let evals = [(0, Some(10), None)];
    db.truncate_mainline(id, 1).unwrap();
    assert!(!db.save_report_if(&read, 8, &evals, "{}").unwrap());
    assert!(db.evals(id, 8).unwrap().is_empty());
    assert!(db.review(id).unwrap().is_none());

    let read = db.get(id).unwrap().unwrap();
    assert!(db.save_report_if(&read, 8, &evals, "{}").unwrap());
    assert_eq!(db.evals_latest(id).unwrap().len(), 1);
    assert_eq!(db.review(id).unwrap().as_deref(), Some("{}"));

    db.delete_game(id).unwrap();
    assert!(!db.save_report_if(&read, 8, &evals, "{}").unwrap());
    assert!(db.evals(id, 8).unwrap().is_empty(), "orphan evals");
}

/// The saved tabs and the MCP token are written again when they are absent, so a
/// read that failed must not look like one.
#[test]
fn a_read_that_fails_is_not_an_absent_row() {
    let db = Db::open_memory().unwrap();
    assert_eq!(db.load_session("client").unwrap(), None);
    assert_eq!(db.setting("key").unwrap(), None);
    assert_eq!(db.cached_explorer("masters", "fen").unwrap(), None);
    assert!(db.evals_latest(1).unwrap().is_empty());
    db.connection_for_test()
        .execute_batch(
            "DROP TABLE sessions; DROP TABLE settings; DROP TABLE explorer_cache;
             DROP TABLE evals; DROP TABLE schema_meta;",
        )
        .unwrap();
    assert!(db.load_session("client").is_err());
    assert!(db.setting("key").is_err());
    assert!(db.cached_explorer("masters", "fen").is_err());
    assert!(db.evals_latest(1).is_err());
    assert!(db.schema_version().is_err());
}

#[test]
fn a_study_board_cannot_start_from_a_position_that_does_not_read() {
    let db = Db::open_memory().unwrap();
    let study = db.create_study("S", "").unwrap();
    let start = knightlm_core::state::START_FEN;
    let error = db
        .add_chapter(&study.id, "Bad", "not a fen", "")
        .unwrap_err();
    assert_eq!(kind(&error), "invalid", "{error}");
    assert!(
        db.chapters(&study.id).unwrap().is_empty(),
        "the chapter was stored"
    );

    let (chapter, _) = db.add_chapter(&study.id, "Good", start, "").unwrap();
    let no_kings = "8/8/8/8/8/8/8/8 w - - 0 1";
    let error = db
        .add_board_to_chapter(&study.id, &chapter.id, "Bad", no_kings, "{}")
        .unwrap_err();
    assert_eq!(kind(&error), "invalid", "{error}");

    let chess960 = "bbqnnrkr/pppppppp/8/8/8/8/PPPPPPPP/BBQNNRKR w HFhf - 0 1";
    let board = db
        .add_board_to_chapter(&study.id, &chapter.id, "960", chess960, "{}")
        .unwrap();
    assert_eq!(board.variant, "chess960");
}
