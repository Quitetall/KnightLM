//! Edits to a stored game's move tree.
#![allow(clippy::unwrap_used)]

use rbc_db::{AnnotationInput, ArchiveGame, Db, Refusal};

fn game(db: &Db, moves: &str) -> i64 {
    let pgn = format!("[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n{moves} *\n");
    db.import_pgn(&pgn, None).unwrap()[0]
}

fn note(db: &Db, id: i64, ply: i64, path: Option<&str>, comment: &str) {
    db.add_annotation(&AnnotationInput {
        game_id: id,
        ply,
        path: path.map(str::to_owned),
        comment: Some(comment.into()),
        nag: None,
        shapes: None,
    })
    .unwrap();
}

fn notes(db: &Db, id: i64) -> Vec<String> {
    let mut all: Vec<String> = db
        .annotations(id)
        .unwrap()
        .into_iter()
        .filter_map(|a| a.comment)
        .collect();
    all.sort();
    all
}

/// A variation replaces the move it hangs on, so the branch's second move is
/// played after e4 e5 Nc3, not after e4 e5 Nf3 Nc3.
#[test]
fn recording_continues_inside_a_variation() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 2. Nf3 Nc6");
    let (_, path) = db.add_tree_move(id, "1", "Nc3", None).unwrap();
    assert_eq!(path, "2~0.0");
    let (after, path) = db.add_tree_move(id, &path, "Nf6", None).unwrap();
    assert_eq!(path, "2~0.1");
    assert_eq!(after.moves, "e4 e5 Nf3 Nc6");
    // A branch inside that branch, and an alternative first move, go on the same way.
    let (_, path) = db.add_tree_move(id, "2~0.0", "Nc6", None).unwrap();
    assert_eq!(path, "2~0.1~0.0");
    assert_eq!(
        db.add_tree_move(id, &path, "Nf3", None).unwrap().1,
        "2~0.1~0.1"
    );
    let (_, path) = db.add_tree_move(id, "", "d4", None).unwrap();
    assert_eq!(path, "0~0.0");
    assert_eq!(db.add_tree_move(id, &path, "d5", None).unwrap().1, "0~0.1");

    let before = db.get(id).unwrap().unwrap().movetext;
    for missing in ["99", "18446744073709551615", "2~5.0", "2~0.9", "x"] {
        let error = db.add_tree_move(id, missing, "e4", None).unwrap_err();
        assert!(
            matches!(error.downcast_ref(), Some(Refusal::Invalid(_))),
            "{missing}: {error}"
        );
    }
    assert_eq!(db.get(id).unwrap().unwrap().movetext, before);
}

#[test]
fn replaying_a_recorded_move_only_updates_its_clock() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 {best by test} e5");
    let (after, path) = db.add_tree_move(id, "", "e4", Some("0:04:58")).unwrap();
    assert_eq!(path, "0");
    assert_eq!(after.moves, "e4 e5");
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert!(
        pgn.contains("{best by test [%clk 0:04:58]}") && !pgn.contains('('),
        "{pgn}"
    );
}

#[test]
fn recording_a_move_keeps_the_games_annotations() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4");
    note(&db, id, 0, Some("0"), "the first move");
    db.add_tree_move(id, "0", "e5", None).unwrap();
    assert_eq!(notes(&db, id), ["the first move"]);
    assert!(
        db.export_pgn(id)
            .unwrap()
            .unwrap()
            .contains("the first move")
    );
}

/// Each note, with the path it is at now (a path-less note by its ply).
fn placed(db: &Db, id: i64) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = db
        .annotations(id)
        .unwrap()
        .into_iter()
        .map(|a| {
            let at = a.path.unwrap_or_else(|| format!("ply {}", a.ply));
            (a.comment.unwrap_or_default(), at)
        })
        .collect();
    all.sort();
    all
}

/// The first alternative to a deleted move takes its place, and the others stay
/// alternatives to that one, with their notes.
#[test]
fn deleting_a_move_keeps_every_alternative_to_it() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 (1... c5 (1... c6) 2. Nf3) (1... e6) 2. Nf3");
    note(&db, id, 1, Some("1~1.0"), "French");
    assert!(db.delete_tree_node(id, "1").unwrap());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "e4 c5 Nf3");
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert!(
        pgn.contains("1. e4 c5 (1... c6) (1... e6 {French}) 2. Nf3"),
        "{pgn}"
    );
    assert_eq!(placed(&db, id), [("French".into(), "1~1.0".into())]);
}

/// A note stays on its move wherever an edit puts the move, and goes only with
/// the move.
#[test]
fn notes_follow_their_moves_through_tree_edits() {
    let db = Db::open_memory().unwrap();
    let id = game(
        &db,
        "1. e4 e5 (1... c5 2. Nf3 d6) 2. Nf3 Nc6 (2... d6) 3. Bb5",
    );
    note(&db, id, 0, Some("0"), "e4");
    note(&db, id, 2, Some("1~0.1"), "Sicilian Nf3");
    note(&db, id, 3, Some("3~0.0"), "d6");
    note(&db, id, 4, Some("4"), "Bb5");
    note(&db, id, 2, None, "Nf3");
    note(&db, id, 9, Some("9"), "nowhere");

    assert!(db.delete_tree_node(id, "3~0.0").unwrap());
    assert_eq!(
        placed(&db, id),
        [
            ("Bb5".into(), "4".into()),
            ("Nf3".into(), "ply 2".into()),
            ("Sicilian Nf3".into(), "1~0.1".into()),
            ("e4".into(), "0".into()),
            ("nowhere".into(), "9".into()),
        ]
    );

    // The Sicilian becomes the main line and the old main line its variation.
    assert!(db.promote_variation(id, "1~0.0").unwrap());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "e4 c5 Nf3 d6");
    assert_eq!(
        placed(&db, id),
        [
            ("Bb5".into(), "1~0.3".into()),
            ("Nf3".into(), "1~0.1".into()),
            ("Sicilian Nf3".into(), "2".into()),
            ("e4".into(), "0".into()),
            ("nowhere".into(), "9".into()),
        ]
    );
    let moved = db
        .annotations(id)
        .unwrap()
        .into_iter()
        .find(|a| a.comment.as_deref() == Some("Bb5"))
        .unwrap();
    assert_eq!(moved.ply, 4);
}

/// The Edit moves box is filled from the export, which writes every note into
/// the text. Saving it keeps each note once, in the text, and a note taken out
/// of the text stays out.
#[test]
fn saving_the_exported_moves_keeps_each_note_once() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5");
    db.add_annotation(&AnnotationInput {
        game_id: id,
        ply: 0,
        path: Some("0".into()),
        comment: Some("Good".into()),
        nag: Some(1),
        shapes: Some(r#"[{"kind":"arrow","from":"e2","to":"e4","color":"green"}]"#.into()),
    })
    .unwrap();
    let exported = db.export_pgn(id).unwrap().unwrap();
    assert!(db.update_pgn_tree(id, &exported).unwrap());
    let again = db.export_pgn(id).unwrap().unwrap();
    for once in ["Good", "$1", "[%cal Ge2e4]"] {
        assert_eq!(again.matches(once).count(), 1, "{once} in {again}");
    }

    assert!(db.update_pgn_tree(id, "1. e4 e5 *").unwrap());
    let cleared = db.export_pgn(id).unwrap().unwrap();
    assert!(!cleared.contains("Good"), "{cleared}");
}

#[test]
fn replaying_a_recorded_variation_goes_to_it() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 (1... d5) (1... c5 2. Nf3)");
    let (after, path) = db.add_tree_move(id, "0", "c5", Some("0:04:58")).unwrap();
    assert_eq!(path, "1~1.0");
    assert_eq!(after.moves, "e4 e5");
    assert_eq!(db.add_tree_move(id, &path, "Nf3", None).unwrap().1, "1~1.1");
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert_eq!(pgn.matches("c5").count(), 1, "{pgn}");
    assert!(pgn.contains("c5 {[%clk 0:04:58]} 2. Nf3)"), "{pgn}");
}

/// An imported game can hold two copies of one line. Each copy keeps its own
/// note.
#[test]
fn each_copy_of_a_repeated_variation_keeps_its_own_note() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 (1... c5) (1... c5)");
    note(&db, id, 1, Some("1~0.0"), "first");
    note(&db, id, 1, Some("1~1.0"), "second");

    db.add_tree_move(id, "1~1.0", "Nf3", None).unwrap();
    assert_eq!(
        placed(&db, id),
        [
            ("first".into(), "1~0.0".into()),
            ("second".into(), "1~1.0".into())
        ]
    );

    assert!(db.promote_variation(id, "1~1.0").unwrap());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "e4 c5 Nf3");
    assert_eq!(
        placed(&db, id),
        [
            ("first".into(), "1~0.0~0.0".into()),
            ("second".into(), "1".into())
        ]
    );
    let stored = db.get(id).unwrap().unwrap().movetext.unwrap();
    assert!(!stored.contains("\"nags\":[2"), "{stored}");

    let id = game(&db, "1. e4 e5 (1... c5) (1... c5)");
    note(&db, id, 1, Some("1~0.0"), "first");
    note(&db, id, 1, Some("1~1.0"), "second");
    assert!(db.delete_tree_node(id, "1~0.0").unwrap());
    assert_eq!(placed(&db, id), [("second".into(), "1~0.0".into())]);
}

/// A game is stored as it was written (here without the mate sign) until an
/// edit stores it in standard form; its notes still find their moves.
#[test]
fn notes_find_their_moves_when_an_edit_rewrites_the_stored_text() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7");
    assert!(db.get(id).unwrap().unwrap().moves.ends_with("Qxf7"));
    note(&db, id, 6, Some("6"), "mate");
    db.add_tree_move(id, "4", "Nh6", None).unwrap();
    assert!(db.get(id).unwrap().unwrap().moves.ends_with("Qxf7#"));
    assert_eq!(placed(&db, id), [("mate".into(), "6".into())]);
}

/// Archive games store no movetext tree, only their moves.
#[test]
fn recording_into_an_archive_game_keeps_its_moves() {
    let db = Db::open_memory().unwrap();
    let id = db
        .insert_archive_game(
            &ArchiveGame {
                white: "A".into(),
                black: "B".into(),
                result: "*".into(),
                fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
                moves: "e4 e5".into(),
                ..Default::default()
            },
            false,
        )
        .unwrap();
    let (after, path) = db.add_tree_move(id, "", "d4", None).unwrap();
    assert_eq!((after.moves.as_str(), path.as_str()), ("e4 e5", "0~0.0"));
}

#[test]
fn truncating_keeps_the_variations_comments_and_notes_before_the_cut() {
    let db = Db::open_memory().unwrap();
    let id = game(
        &db,
        "1. e4 {king's pawn} e5 (1... c5 2. Nf3) 2. Nf3 (2. Nc3) Nc6 3. Bb5",
    );
    note(&db, id, 0, Some("0"), "kept: main line");
    note(&db, id, 1, Some("1~0.1"), "kept: variation");
    note(&db, id, 1, None, "kept: no path");
    note(&db, id, 2, Some("2"), "gone: main line");
    note(&db, id, 2, Some("2~0.0"), "gone: variation");
    note(&db, id, 3, None, "gone: no path");
    assert!(db.truncate_mainline(id, 2).unwrap());

    let after = db.get(id).unwrap().unwrap();
    assert_eq!((after.moves.as_str(), after.ply_count), ("e4 e5", 2));
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert!(pgn.contains("c5 2. Nf3"), "{pgn}");
    assert!(pgn.contains("king's pawn"), "{pgn}");
    assert!(!pgn.contains("Nc3") && !pgn.contains("Bb5"), "{pgn}");
    assert_eq!(
        notes(&db, id),
        ["kept: main line", "kept: no path", "kept: variation"]
    );
    let after_nf3 = "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2";
    assert!(db.search_position(after_nf3).unwrap().is_empty());
    assert!(!db.truncate_mainline(999, 2).unwrap());
}

#[test]
fn a_refused_edit_is_the_callers_mistake_and_changes_nothing() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 (1... c5)");
    let before = db.get(id).unwrap().unwrap().movetext;
    let refusals = [
        db.update_pgn_tree(id, "1. e5 *").unwrap_err(),
        db.update_pgn_tree(id, "").unwrap_err(),
        db.delete_tree_node(id, "7").unwrap_err(),
        db.delete_tree_node(id, "1~3.0").unwrap_err(),
        db.promote_variation(id, "1").unwrap_err(),
        db.promote_variation(id, "1~3.0").unwrap_err(),
        db.add_tree_move(id, "1", "Ke3", None).unwrap_err(),
    ];
    for error in refusals {
        assert!(
            matches!(error.downcast_ref(), Some(Refusal::Invalid(_))),
            "{error:#}"
        );
    }
    let missing = db.add_tree_move(999, "", "e4", None).unwrap_err();
    assert!(matches!(missing.downcast_ref(), Some(Refusal::NotFound(_))));
    assert_eq!(db.get(id).unwrap().unwrap().movetext, before);
}

/// Two recorded moves at once both land: neither starts from a tree the other
/// has already replaced.
#[test]
fn concurrent_edits_of_one_game_lose_nothing() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5");
    let first_moves = ["a3", "b3", "c3", "d3", "g3", "h3", "Na3", "Nc3"];
    std::thread::scope(|scope| {
        for san in first_moves {
            let db = db.clone();
            scope.spawn(move || db.add_tree_move(id, "", san, None).unwrap());
        }
    });
    let pgn = db.export_pgn(id).unwrap().unwrap();
    for san in first_moves {
        assert!(pgn.contains(&format!("(1. {san})")), "{san} lost: {pgn}");
    }
}

/// Deeper nesting than the stored JSON can be read back at is refused wherever
/// a tree comes in.
#[test]
fn variations_nest_only_as_deep_as_they_can_be_read_back() {
    let nested = |levels: usize| format!("{}1. e4{}", "1. e4 (".repeat(levels), ")".repeat(levels));
    let db = Db::open_memory().unwrap();
    let id = game(&db, &nested(41));
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert_eq!(pgn.matches('(').count(), 41);
    let deepest = format!("0{}", "~0.0".repeat(41));
    db.add_tree_move(id, &deepest, "e5", None).unwrap();
    // One level further down, by an edit, an import and a pasted tree.
    assert!(
        db.add_tree_move(id, &deepest, "c5", None).is_err(),
        "level 42 was stored"
    );
    let text = format!("[Result \"*\"]\n\n{} *\n", nested(42));
    assert!(db.import_pgn(&text, None).is_err());
    assert!(db.update_pgn_tree(id, &text).is_err());
    assert_eq!(db.count().unwrap(), 1);
    assert!(
        db.get(id)
            .unwrap()
            .unwrap()
            .movetext
            .unwrap()
            .contains("e5")
    );
    db.add_tree_move(id, "0", "d5", None).unwrap();
}

/// Older builds stored trees nested too deep to be read back. Pasting new moves
/// and cutting the game are the ways to repair one.
#[test]
fn a_game_whose_stored_tree_cannot_be_read_can_still_be_replaced_or_cut() {
    let db = Db::open_memory().unwrap();
    let e4 = |variations: &str| {
        format!(
            r#"[{{"san":"e4","nags":[],"pre_comment":null,"post_comment":null,"variations":[{variations}]}}]"#
        )
    };
    let unreadable = (0..45).fold(e4(""), |inner, _| e4(&inner));
    let [pasted, cut] = [(); 2].map(|()| {
        let id = game(&db, "1. e4 e5 2. Nf3");
        db.connection_for_test()
            .execute(
                "UPDATE games SET movetext = ?2 WHERE id = ?1",
                rusqlite::params![id, unreadable],
            )
            .unwrap();
        id
    });
    // An edit inside the tree cannot work without it, and is not refused as a mistake.
    let error = db.add_tree_move(cut, "1", "Nc3", None).unwrap_err();
    assert!(error.downcast_ref::<Refusal>().is_none(), "{error}");

    assert!(db.update_pgn_tree(pasted, "1. d4 d5 (1... Nf6) *").unwrap());
    assert_eq!(db.get(pasted).unwrap().unwrap().moves, "d4 d5");
    assert!(db.truncate_mainline(cut, 2).unwrap());
    assert_eq!(db.get(cut).unwrap().unwrap().moves, "e4 e5");
    db.add_tree_move(cut, "1", "Nc3", None).unwrap();
}

/// An import checks only the main line, so a stored variation may hold a null
/// move or another one that cannot be played. It does not block other edits.
#[test]
fn a_stored_variation_that_cannot_be_played_stays_as_it_is() {
    let db = Db::open_memory().unwrap();
    let id = game(&db, "1. e4 e5 (1... -- 2. d4 {the threat}) 2. Nf3 Nc6");
    assert!(db.truncate_mainline(id, 3).unwrap());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "e4 e5 Nf3");
    let pgn = db.export_pgn(id).unwrap().unwrap();
    assert!(pgn.contains("--") && pgn.contains("the threat"), "{pgn}");
    db.add_tree_move(id, "2", "d6", None).unwrap();
    assert!(db.promote_variation(id, "1~0.0").is_err());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "e4 e5 Nf3 d6");
    // Moves the caller sends must all be legal.
    assert!(db.update_pgn_tree(id, "1. e4 e5 (1... Ke3) *").is_err());
}
