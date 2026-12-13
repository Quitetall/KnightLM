use rbc_db::{Db, GameQuery, Refusal, SessionProfile};

const PGN: &str =
    "[Event \"T\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0\n";

#[test]
fn import_query_and_get() {
    let db = Db::open_memory().unwrap();
    let ids = db.import_pgn(PGN, None).unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(db.count().unwrap(), 1);
    let g = db.get(ids[0]).unwrap().unwrap();
    assert_eq!(g.white, "A");
    assert_eq!(g.black, "B");
    assert_eq!(g.result, "1-0");
    assert_eq!(g.moves, "e4 e5 Nf3 Nc6");
    assert_eq!(g.ply_count, 4);
    let r = db.query(&GameQuery::default()).unwrap();
    assert_eq!(r.total, 1);
    assert_eq!(r.games.len(), 1);
}

#[test]
fn query_filters() {
    let db = Db::open_memory().unwrap();
    db.import_pgn(PGN, None).unwrap();
    let mut q = GameQuery {
        player: Some("A".into()),
        ..GameQuery::default()
    };
    assert_eq!(db.query(&q).unwrap().total, 1);
    q.player = Some("Nobody".into());
    assert_eq!(db.query(&q).unwrap().total, 0);
}

#[test]
fn a_page_past_the_first_hundred_keeps_the_filter() {
    let db = Db::open_memory().unwrap();
    let mut pgn = String::new();
    for round in 0..105 {
        pgn.push_str(&format!(
            "[Event \"Paged\"]\n[Round \"{round}\"]\n[White \"Pager\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 *\n\n"
        ));
    }
    pgn.push_str(PGN);
    db.import_pgn(&pgn, None).unwrap();
    let first = GameQuery {
        player: Some("Pager".into()),
        sort: Some("oldest".into()),
        limit: Some(100),
        ..GameQuery::default()
    };
    let page = db.query(&first).unwrap();
    assert_eq!((page.games.len(), page.total), (100, 105));
    let next = db
        .query(&GameQuery {
            offset: Some(100),
            ..first.clone()
        })
        .unwrap();
    assert_eq!(next.total, 105);
    let rounds: Vec<_> = next.games.iter().map(|g| g.round.clone()).collect();
    let expected: Vec<_> = (100..105).map(|r| Some(r.to_string())).collect();
    assert_eq!(rounds, expected);
    assert!(next.games.iter().all(|g| g.white == "Pager"));
}

#[test]
fn position_search() {
    let db = Db::open_memory().unwrap();
    db.import_pgn(PGN, None).unwrap();
    let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
    let games = db.search_position(fen).unwrap();
    assert_eq!(games.len(), 1);
    let games = db.search_position("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    assert!(games.is_empty());
}

#[test]
fn collections_and_catalogs() {
    let db = Db::open_memory().unwrap();
    let c = db.create_collection("Study", Some("test")).unwrap();
    db.import_pgn(PGN, Some(c.id)).unwrap();
    let cols = db.collections().unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].games, 1);
    let players = db.players().unwrap();
    assert_eq!(players.len(), 2);
    let events = db.events().unwrap();
    assert_eq!(events[0].name, "T");
    assert_eq!(events[0].games, 1);
}

#[test]
fn annotations() {
    use rbc_db::AnnotationInput;
    let db = Db::open_memory().unwrap();
    let ids = db.import_pgn(PGN, None).unwrap();
    let a = AnnotationInput {
        game_id: ids[0],
        ply: 1,
        path: Some("0".into()),
        comment: Some("good".into()),
        nag: Some(1),
        shapes: None,
    };
    db.add_annotation(&a).unwrap();
    let all = db.annotations(ids[0]).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].comment.as_deref(), Some("good"));
}

#[test]
fn opening_classification() {
    // After 1. e4 c5
    let fen = "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
    let o = rbc_db::classify_opening(fen).expect("opening");
    assert!(o.name.contains("Sicilian"), "got {}", o.name);
    assert_eq!(o.eco, "B20");
}

#[test]
fn explorer_counts_continuations() {
    let db = Db::open_memory().unwrap();
    db.import_pgn(
        "[Event \"T\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 c5 2. Nf3 d6 1-0\n",
        None,
    )
    .unwrap();
    let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    let ex = db.explore(fen).unwrap();
    assert_eq!(ex.name.as_deref(), Some("King's Pawn Game"));
    let c = ex
        .continuations
        .iter()
        .find(|c| c.uci == "c7c5")
        .expect("c5");
    assert_eq!(c.games, 1);
    assert_eq!(c.san, "c5");
}

#[test]
fn puzzles_are_seeded_and_solvable() {
    let db = Db::open_memory().unwrap();
    let p = db.next_puzzle(Some(1500), None).unwrap().expect("puzzle");
    assert!(!p.fen.is_empty());
    assert!(!p.moves_san.is_empty(), "solution SAN should be derived");
    assert!(p.rating > 0);
}

#[test]
fn puzzle_import_accepts_headerless_csv() {
    let db = Db::open_memory().unwrap();
    let row = "99999,r6k/pp2r2p/4Rp1Q/3p4/8/1N1P2R1/PqP2bPP/7K b - - 0 24,\
               f2g3 e6e7 b2b1 b3c1 b1c1 h6c1,1811,76,95,10282,crushing,https://lichess.org/x,,";
    assert_eq!(db.import_puzzles_csv(row).unwrap(), 1);
    // Re-importing the same puzzle inserts nothing new.
    assert_eq!(db.import_puzzles_csv(row).unwrap(), 0);
}

#[test]
fn settings_round_trip() {
    let db = Db::open_memory().unwrap();
    assert!(db.settings().unwrap().is_empty());
    db.set_setting("depth", "12").unwrap();
    db.set_setting("engine_path", "/usr/bin/stockfish").unwrap();
    let s = db.settings().unwrap();
    assert_eq!(s.get("depth").map(String::as_str), Some("12"));
    assert_eq!(
        s.get("engine_path").map(String::as_str),
        Some("/usr/bin/stockfish")
    );
    // Upsert rather than duplicate.
    db.set_setting("depth", "18").unwrap();
    assert_eq!(
        db.settings().unwrap().get("depth").map(String::as_str),
        Some("18")
    );
}

#[test]
fn annotation_replaces_same_ply() {
    let db = Db::open_memory().unwrap();
    let id = db.import_pgn(PGN, None).unwrap()[0];
    let input = format!(r#"{{"game_id":{id},"ply":2,"comment":"first","nag":1}}"#);
    let a: rbc_db::AnnotationInput = serde_json::from_str(&input).unwrap();
    db.add_annotation(&a).unwrap();
    let input = format!(r#"{{"game_id":{id},"ply":2,"comment":"second","nag":2}}"#);
    let b: rbc_db::AnnotationInput = serde_json::from_str(&input).unwrap();
    db.add_annotation(&b).unwrap();
    let anns = db.annotations(id).unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].comment.as_deref(), Some("second"));
    assert_eq!(anns[0].nag, Some(2));
}

#[test]
fn export_includes_saved_annotations_on_their_own_nodes() {
    let db = Db::open_memory().unwrap();
    let pgn =
        "[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 $1 {[%clk 0:04:58]} (1. d4 d5) e5 *";
    let id = db.import_pgn(pgn, None).unwrap()[0];
    let original = db.get(id).unwrap().unwrap().movetext;
    for input in [
        serde_json::json!({
            "game_id": id, "ply": 0, "path": "0", "comment": "Main {line}", "nag": 1,
            "shapes": r#"[{"kind":"arrow","from":"e2","to":"e4","color":"red"},{"kind":"circle","square":"e4","color":"blue"}]"#,
        }),
        serde_json::json!({"game_id": id, "ply": 0, "path": "0~0.0", "comment": "Branch", "nag": 5}),
        serde_json::json!({"game_id": id, "ply": 1, "comment": "Legacy main line", "nag": 2}),
        serde_json::json!({"game_id": id, "ply": 0, "path": "9~9.0", "comment": "Stale"}),
    ] {
        db.add_annotation(&serde_json::from_value(input).unwrap())
            .unwrap();
    }

    let exported = db.export_pgn(id).unwrap().unwrap();
    let tree = knightlm_notation::pgn::parse(&exported).unwrap().movetext;
    assert_eq!(tree[0].nags, vec![1]);
    assert_eq!(
        tree[0].post_comment.as_deref(),
        Some("[%clk 0:04:58] Main (line) [%cal Re2e4] [%csl Be4]")
    );
    assert_eq!(
        tree[0].variations[0][0].post_comment.as_deref(),
        Some("Branch")
    );
    assert_eq!(tree[0].variations[0][0].nags, vec![5]);
    assert_eq!(tree[1].post_comment.as_deref(), Some("Legacy main line"));
    assert!(!exported.contains("Stale"));
    assert_eq!(db.get(id).unwrap().unwrap().movetext, original);
}

#[test]
fn movetext_variations_round_trip_through_export() {
    let db = Db::open_memory().unwrap();
    let pgn = "[Event \"Var\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4! {best} (1. d4 d5 2. c4) 1... e5 2. Nf3 *\n";
    let ids = db.import_pgn(pgn, None).unwrap();
    let g = db.get(ids[0]).unwrap().unwrap();
    let tree = g.movetext.expect("movetext stored");
    assert!(tree.contains("variations"));
    assert!(tree.contains("d4"));
    let out = db.export_pgn(ids[0]).unwrap().unwrap();
    assert!(out.contains("(1. d4 d5 2. c4) 1... e5"), "{out}");
    assert!(out.contains("$1"), "{out}");
    assert!(out.contains("{best}"), "{out}");
    assert!(out.contains("[Event \"Var\"]"), "{out}");
}

#[test]
fn evals_round_trip() {
    let db = Db::open_memory().unwrap();
    db.save_evals(7, 12, &[(0, Some(20), None), (1, None, Some(3))])
        .unwrap();
    let rows = db.evals(7, 12).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].cp, Some(20));
    assert_eq!(rows[1].mate, Some(3));
    // Re-saving at the same depth replaces the set.
    db.save_evals(7, 12, &[(0, Some(0), None)]).unwrap();
    assert_eq!(db.evals(7, 12).unwrap().len(), 1);
}

#[test]
fn puzzle_theme_filter_and_rating() {
    let db = Db::open_memory().unwrap();
    let p = db
        .next_puzzle(Some(2600), Some("mateIn1"))
        .unwrap()
        .expect("theme puzzle");
    assert!(p.themes.as_deref().unwrap_or("").contains("mateIn1"));
    let all = db.puzzle_themes().unwrap();
    assert!(all.iter().any(|(t, _)| t == "middlegame"));
    let (before, after) = db.record_puzzle_attempt(&p.id, true).unwrap();
    assert_eq!(before, 1500);
    assert!(after > before, "a win should raise the rating");
    let (before2, after2) = db.record_puzzle_attempt(&p.id, false).unwrap();
    assert_eq!(before2, after);
    assert!(after2 < before2, "a loss should lower the rating");
    assert_eq!(db.puzzle_attempts(10).unwrap().len(), 2);
}

#[test]
fn annotations_are_scoped_by_path() {
    use rbc_db::AnnotationInput;
    let db = Db::open_memory().unwrap();
    let id = db.import_pgn(PGN, None).unwrap()[0];
    db.add_annotation(&AnnotationInput {
        game_id: id,
        ply: 1,
        path: Some("1".into()),
        comment: Some("main".into()),
        nag: None,
        shapes: None,
    })
    .unwrap();
    db.add_annotation(&AnnotationInput {
        game_id: id,
        ply: 1,
        path: Some("1.0".into()),
        comment: Some("variation".into()),
        nag: None,
        shapes: None,
    })
    .unwrap();
    assert_eq!(db.annotations(id).unwrap().len(), 2);
    db.add_annotation(&AnnotationInput {
        game_id: id,
        ply: 1,
        path: Some("1".into()),
        comment: Some("updated".into()),
        nag: None,
        shapes: None,
    })
    .unwrap();
    let all = db.annotations(id).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|a| a.comment.as_deref() == Some("updated")));
}

#[test]
fn an_annotation_needs_its_game() {
    let db = Db::open_memory().unwrap();
    let id = db.import_pgn(PGN, None).unwrap()[0];
    let note = |game_id| rbc_db::AnnotationInput {
        game_id,
        ply: 1,
        path: Some("0".into()),
        comment: Some("kept".into()),
        nag: None,
        shapes: None,
    };
    assert!(db.add_annotation(&note(id)).unwrap().is_some());
    assert!(db.delete_game(id).unwrap());
    assert_eq!(db.add_annotation(&note(id)).unwrap(), None);
    assert_eq!(db.add_annotation(&note(id + 1)).unwrap(), None);
    let stored: i64 = db
        .connection_for_test()
        .query_row("SELECT COUNT(*) FROM annotations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored, 0);
}

#[test]
fn delete_game_removes_dependents() {
    let db = Db::open_memory().unwrap();
    let ids = db.import_pgn(PGN, None).unwrap();
    db.save_evals(ids[0], 10, &[(0, Some(0), None)]).unwrap();
    assert!(db.delete_game(ids[0]).unwrap());
    assert!(db.get(ids[0]).unwrap().is_none());
    assert!(db.evals(ids[0], 10).unwrap().is_empty());
    assert!(!db.delete_game(ids[0]).unwrap());
}

#[test]
fn a_comparison_names_two_studies_that_exist() {
    let db = Db::open_memory().unwrap();
    let [a, b] = ["A", "B"].map(|title| db.create_study(title, "").unwrap().id);
    let scope = |left: &str, right: &str| rbc_wire::CompareScope {
        left: left.into(),
        right: right.into(),
    };
    let refusal = |left: &str, right: &str| {
        let error = db.set_compare_scope(&scope(left, right)).unwrap_err();
        error.downcast_ref::<rbc_db::Refusal>().cloned()
    };

    assert_eq!(db.compare_scope().unwrap(), None);
    assert_eq!(
        refusal(&a, &a),
        Some(rbc_db::Refusal::Invalid(
            "a study cannot be compared with itself".into()
        ))
    );
    assert!(matches!(
        refusal(&a, "no-such-study"),
        Some(rbc_db::Refusal::NotFound(_))
    ));
    assert_eq!(db.compare_scope().unwrap(), None, "a refused scope is kept");

    db.set_compare_scope(&scope(&a, &b)).unwrap();
    assert_eq!(db.compare_scope().unwrap(), Some(scope(&a, &b)));
    db.clear_compare_scope().unwrap();
    assert_eq!(db.compare_scope().unwrap(), None);
}

#[test]
fn deleting_a_study_clears_a_comparison_that_names_it() {
    let db = Db::open_memory().unwrap();
    let [a, b, c] = ["A", "B", "C"].map(|title| db.create_study(title, "").unwrap().id);
    let scope = |left: &str, right: &str| rbc_wire::CompareScope {
        left: left.into(),
        right: right.into(),
    };

    db.set_compare_scope(&scope(&a, &b)).unwrap();
    assert!(db.delete_study(&c).unwrap());
    assert_eq!(
        db.compare_scope().unwrap(),
        Some(scope(&a, &b)),
        "a scope of other studies stays"
    );
    assert!(db.delete_study(&b).unwrap());
    assert_eq!(
        db.compare_scope().unwrap(),
        None,
        "the right-hand study was deleted"
    );

    let d = db.create_study("D", "").unwrap().id;
    db.set_compare_scope(&scope(&a, &d)).unwrap();
    assert!(db.delete_study(&a).unwrap());
    assert_eq!(
        db.compare_scope().unwrap(),
        None,
        "the left-hand study was deleted"
    );
}

#[test]
fn update_game_tags() {
    let db = Db::open_memory().unwrap();
    let ids = db.import_pgn(PGN, None).unwrap();
    let tags = rbc_db::GameTags {
        event: Some("New Event".into()),
        white: Some("Alice".into()),
        white_elo: Some(2400),
        ..Default::default()
    };
    assert!(db.update_tags(ids[0], &tags).unwrap());
    let g = db.get(ids[0]).unwrap().unwrap();
    assert_eq!(g.event.as_deref(), Some("New Event"));
    assert_eq!(g.white, "Alice");
    assert_eq!(g.white_elo, Some(2400));
    assert_eq!(g.black, "B", "untouched fields stay");
    assert!(!db.update_tags(999, &tags).unwrap());
}

#[test]
fn repertoire_import_and_spaced_repetition() {
    let db = Db::open_memory().unwrap();
    let rep = db.create_repertoire("White e4", "white").unwrap();
    assert_eq!(rep.color, "white");
    let pgn = "[Event \"Rep\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 2. Nf3 (2. Bc4 Nf6) Nc6 *\n";
    let added = db.import_repertoire_pgn(rep.id, pgn).unwrap();
    assert_eq!(added, 3, "e4, Nf3 and Bc4 are White moves");
    let list = db.repertoires().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].cards, 3);
    assert_eq!(list[0].due, 3);

    let card = db.next_repertoire_card(rep.id).unwrap().expect("due card");
    let reviewed = db.review_repertoire_card(card.id, true).unwrap();
    assert_eq!(reviewed.reviews, 1);
    assert_eq!(reviewed.interval_days, 1.0);
    assert!(reviewed.due_at > card.due_at || reviewed.due_at != card.due_at);

    let card = db
        .next_repertoire_card(rep.id)
        .unwrap()
        .expect("another due card");
    let failed = db.review_repertoire_card(card.id, false).unwrap();
    assert_eq!(failed.lapses, 1);
    assert!(failed.ease < 2.5);

    // A black repertoire keeps Black's moves only.
    let black = db.create_repertoire("Black e5", "black").unwrap();
    let added = db.import_repertoire_pgn(black.id, pgn).unwrap();
    assert_eq!(added, 3, "e5, Nf6 and Nc6 are Black moves");
    assert!(db.delete_repertoire(black.id).unwrap());
    assert!(db.repertoire(black.id).unwrap().is_none());
}

/// The interval triples per correct answer. Uncapped, the fifteenth pushed the
/// due date past what SQLite can store, and the card could never be reviewed again.
#[test]
fn a_card_answered_correctly_forever_stays_reviewable() {
    let db = Db::open_memory().unwrap();
    let rep = db.create_repertoire("White e4", "white").unwrap();
    db.import_repertoire_pgn(rep.id, "1. e4 *").unwrap();
    let card = db.next_repertoire_card(rep.id).unwrap().expect("card").id;
    for _ in 0..20 {
        db.review_repertoire_card(card, true).unwrap();
    }
    let reviewed = db.review_repertoire_card(card, true).unwrap();
    assert_eq!(reviewed.reviews, 21);
    assert_eq!(reviewed.interval_days, 36_500.0);
    assert_eq!(reviewed.due_at.len(), "2126-01-01 00:00:00".len());
}

#[test]
fn a_repertoire_request_that_names_nothing_is_refused() {
    let db = Db::open_memory().unwrap();
    for error in [
        db.import_repertoire_pgn(7, "1. e4 *").unwrap_err(),
        db.review_repertoire_card(7, true).map(drop).unwrap_err(),
    ] {
        assert!(matches!(error.downcast_ref(), Some(Refusal::NotFound(_))));
    }
    let rep = db.create_repertoire("White e4", "white").unwrap();
    let error = db
        .import_repertoire_pgn(rep.id, "1. e4 Ke7 2. Qxh7 *")
        .unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(Refusal::Invalid(_))));
    // Reading the cards recurses into every variation.
    let nested = format!("1. e4 {}{} *", "(1. d4 ".repeat(500), ")".repeat(500));
    let error = db.import_repertoire_pgn(rep.id, &nested).unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(Refusal::Invalid(_))));
    assert_eq!(db.repertoire(rep.id).unwrap().expect("kept").cards, 0);
}

#[test]
fn imports_and_indexes_chess960() {
    let db = Db::open_memory().unwrap();
    let pgn = "[Event \"960\"]\n[Variant \"Chess960\"]\n[SetUp \"1\"]\n[FEN \"rk5r/8/8/8/8/8/8/RK5R w HAha - 0 1\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. O-O O-O-O *\n";
    let ids = db.import_pgn(pgn, None).unwrap();
    let g = db.get(ids[0]).unwrap().unwrap();
    assert_eq!(g.fen, "rk5r/8/8/8/8/8/8/RK5R w HAha - 0 1");
    assert_eq!(g.moves, "O-O O-O-O");
    // Import only succeeds when the 960 UCI castling moves index cleanly.
    let found = db
        .search_position("rk5r/8/8/8/8/8/8/RK5R w HAha - 0 1")
        .unwrap();
    assert_eq!(found.len(), 1, "960 initial position indexed");
}

#[test]
fn collections_can_be_renamed_and_deleted() {
    let db = Db::open_memory().unwrap();
    let c = db.create_collection("Original", None).unwrap();
    assert!(db.rename_collection(c.id, "Renamed").unwrap());
    let list = db.collections().unwrap();
    assert_eq!(list[0].name, "Renamed");
    assert!(db.delete_collection(c.id).unwrap());
    assert!(db.collections().unwrap().is_empty());
    assert!(!db.delete_collection(c.id).unwrap());
}

#[test]
fn edited_moves_are_validated_and_reindexed() {
    let db = Db::open_memory().unwrap();
    let ids = db.import_pgn(PGN, None).unwrap();
    // invalid move: the game is left untouched
    assert!(db.update_pgn_tree(ids[0], "1. e4 e5 2. Nf6 Nf6 *").is_err());
    assert_eq!(db.get(ids[0]).unwrap().unwrap().moves, "e4 e5 Nf3 Nc6");

    assert!(db.update_pgn_tree(ids[0], "1. d4 d5 2. c4 *").unwrap());
    let g = db.get(ids[0]).unwrap().unwrap();
    assert_eq!(g.moves, "d4 d5 c4");
    assert_eq!(g.ply_count, 3);

    // New positions are indexed, the old line is gone.
    let after_d4 = "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq - 0 1";
    assert_eq!(db.search_position(after_d4).unwrap().len(), 1);
    let after_e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    assert!(db.search_position(after_e4).unwrap().is_empty());
}

#[test]
fn imports_non_replayable_variants_without_losing_moves() {
    let db = Db::open_memory().unwrap();
    let pgn = "[Event \"Atomic\"]\n[Variant \"Atomic\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0\n";
    let ids = db.import_pgn(pgn, None).unwrap();
    let g = db.get(ids[0]).unwrap().unwrap();
    assert_eq!(g.variant.as_deref(), Some("atomic"));
    assert_eq!(g.moves, "e4 e5 Nf3 Nc6");
    assert!(g.movetext.is_some());
    // Variant positions are indexed under a variant-qualified key.
    let found = db
        .search_position_variant(
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
            "atomic",
        )
        .unwrap();
    assert_eq!(found.len(), 1);
    // Export still round-trips the moves and the Variant tag.
    let out = db.export_pgn(ids[0]).unwrap().unwrap();
    assert!(out.contains("[Variant \"Atomic\"]"));
    assert!(out.contains("Nc6"));
}

#[test]
fn tree_editing_keeps_variations_consistent() {
    let db = Db::open_memory().unwrap();
    let pgn = "[Event \"Tree\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 2. Nf3 (2. Bc4 Nf6) Nc6 *\n";
    let ids = db.import_pgn(pgn, None).unwrap();
    let id = ids[0];

    // Rewrite the whole tree from PGN text, including a variation.
    assert!(
        db.update_pgn_tree(id, "1. d4 d5 (1... Nf6 2. c4) 2. c4 e6 *")
            .unwrap()
    );
    let g = db.get(id).unwrap().unwrap();
    assert_eq!(g.moves, "d4 d5 c4 e6");
    assert!(g.movetext.as_deref().unwrap().contains("Nf6"));
    // Illegal trees are refused and leave the game unchanged.
    assert!(db.update_pgn_tree(id, "1. e4 e5 2. Nf6").is_err());
    assert_eq!(db.get(id).unwrap().unwrap().moves, "d4 d5 c4 e6");

    // Restore a tree with a variation, then promote it.
    db.update_pgn_tree(id, "1. e4 e5 2. Nf3 (2. Bc4 Nf6) Nc6 *")
        .unwrap();
    assert!(db.promote_variation(id, "2~0.0").unwrap());
    let g = db.get(id).unwrap().unwrap();
    assert_eq!(g.moves, "e4 e5 Bc4 Nf6");
    assert!(g.movetext.as_deref().unwrap().contains("Nf3"));

    // Deleting the (now demoted) variation removes it.
    assert!(db.delete_tree_node(id, "2~0.0").unwrap());
    let g = db.get(id).unwrap().unwrap();
    assert_eq!(g.moves, "e4 e5 Bc4 Nf6");
    assert!(!g.movetext.as_deref().unwrap().contains("Nf3"));
}

#[test]
fn schema_is_versioned_and_sessions_round_trip() {
    let db = Db::open_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), rbc_db::SCHEMA_VERSION);
    assert!(db.load_session("client-1").unwrap().is_none());
    db.save_session("client-1", r#"{"tabs":["a"]}"#).unwrap();
    assert_eq!(
        db.load_session("client-1").unwrap().as_deref(),
        Some(r#"{"tabs":["a"]}"#)
    );
    db.save_session("client-1", r#"{"tabs":["b"]}"#).unwrap();
    assert_eq!(
        db.load_session("client-1").unwrap().as_deref(),
        Some(r#"{"tabs":["b"]}"#)
    );
}

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[test]
fn workspaces_hold_boards_and_revisions() {
    let db = Db::open_memory().unwrap();
    let ws = db.create_workspace("Analysis", "analysis").unwrap();
    assert_eq!(ws.position, 0);
    let b1 = db
        .create_board("workspace", &ws.id, "analysis", "Board 1", START, "{}")
        .unwrap();
    let b2 = db
        .create_board("workspace", &ws.id, "analysis", "Board 2", START, "{}")
        .unwrap();
    let boards = db.boards("workspace", &ws.id).unwrap();
    assert_eq!(boards.len(), 2);
    assert_eq!(boards[0].id, b1.id);
    assert_eq!(boards[1].id, b2.id);

    let updated = db
        .update_board_content(&b1.id, 1, r#"{"moves":["e4"]}"#, Some("test"))
        .unwrap();
    assert_eq!(updated.revision, 2);
    assert_eq!(updated.content_json, r#"{"moves":["e4"]}"#);
    assert_eq!(
        db.update_board_content(&b1.id, 1, "{}", None).unwrap_err(),
        rbc_db::BoardWriteError::Conflict { current: 2 }
    );
    let after = db.board(&b1.id).unwrap().expect("board");
    assert_eq!(after.revision, 2, "the refused write changed nothing");
    assert_eq!(after.content_json, updated.content_json);

    let copy = db.copy_board(&b1.id, None, None, Some("Copy")).unwrap();
    assert_ne!(copy.id, b1.id);
    assert_eq!(copy.revision, 1);
    assert!(copy.metadata_json.contains("copied_from"));
    assert_eq!(copy.content_json, r#"{"moves":["e4"]}"#);
}

#[test]
fn locked_or_published_boards_require_a_copy() {
    let db = Db::open_memory().unwrap();
    let ws = db.create_workspace("Analysis", "analysis").unwrap();
    let board = db
        .create_board("workspace", &ws.id, "analysis", "Board", START, "{}")
        .unwrap();
    db.set_board_mutability(&board.id, "locked").unwrap();
    assert_eq!(
        db.update_board_content(&board.id, 1, "{}", None)
            .unwrap_err(),
        rbc_db::BoardWriteError::CopyRequired
    );
    let copy = db.copy_board(&board.id, None, None, None).unwrap();
    assert_eq!(copy.mutability, "mutable");
    db.update_board_content(&copy.id, 1, "{}", None)
        .expect("the copy takes the write");

    // A board with the column set itself, then one frozen by its study.
    db.set_board_mutability(&board.id, "mutable").unwrap();
    db.connection_for_test()
        .execute(
            "UPDATE boards SET lifecycle = 'published' WHERE id = ?1",
            [&board.id],
        )
        .unwrap();
    assert_eq!(
        db.update_board_content(&board.id, 1, "{}", None)
            .unwrap_err(),
        rbc_db::BoardWriteError::CopyRequired
    );
    let copy = db.copy_board(&board.id, None, None, None).unwrap();
    assert_eq!(copy.lifecycle, "draft");

    let study = db.create_study("Frozen", "").unwrap();
    let (chapter, primary) = db.add_chapter(&study.id, "One", START, "").unwrap();
    db.publish_study(&study.id, 1).unwrap();
    assert_eq!(
        db.update_board_content(&primary.id, 1, "{}", None)
            .unwrap_err(),
        rbc_db::BoardWriteError::CopyRequired
    );
    assert!(db.set_board_mutability(&primary.id, "locked").is_err());
    assert_eq!(
        db.reparent_board(&copy.id, "study_chapter", &chapter.id, 1)
            .unwrap_err(),
        rbc_db::BoardWriteError::CopyRequired,
        "a board cannot move into a published chapter"
    );
}

#[test]
fn moving_a_board_is_checked_against_the_revision_the_caller_read() {
    let db = Db::open_memory().unwrap();
    let from = db.create_workspace("From", "analysis").unwrap();
    let to = db.create_workspace("To", "analysis").unwrap();
    let board = db
        .create_board("workspace", &from.id, "analysis", "Board", START, "{}")
        .unwrap();
    assert_eq!(
        db.reparent_board("nosuch", "workspace", &to.id, 1)
            .unwrap_err(),
        rbc_db::BoardWriteError::NotFound("nosuch".into())
    );
    let moved = db
        .reparent_board(&board.id, "workspace", &to.id, 1)
        .unwrap();
    assert_eq!((moved.parent_id.as_str(), moved.revision), (&*to.id, 2));
    assert_eq!(
        db.reparent_board(&board.id, "workspace", &from.id, 1)
            .unwrap_err(),
        rbc_db::BoardWriteError::Conflict { current: 2 }
    );
    assert!(db.boards("workspace", &from.id).unwrap().is_empty());
}

#[test]
fn studies_copy_chapters_versions_and_progress() {
    let db = Db::open_memory().unwrap();
    let study = db.create_study("Sicilian", "A study").unwrap();
    let (chapter, primary) = db.add_chapter(&study.id, "Open", START, "notes").unwrap();
    let extra = db
        .add_board_to_chapter(&study.id, &chapter.id, "Line", START, "{}")
        .unwrap();
    let primary = db
        .update_board_content(&primary.id, 1, r#"{"moves":["e4"]}"#, Some("test"))
        .unwrap();
    let chapters = db.chapters(&study.id).unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].primary_board_id, primary.id);
    let ids: Vec<String> = serde_json::from_str(&chapters[0].board_ids_json).unwrap();
    assert_eq!(ids, vec![primary.id.clone(), extra.id.clone()]);

    db.reorder_chapters(&study.id, std::slice::from_ref(&chapter.id))
        .unwrap();
    let version = db.publish_study(&study.id, 1).unwrap();
    assert_eq!(version.version, 1);
    let published = db.study(&study.id).unwrap().unwrap();
    assert_eq!(published.lifecycle, "published");
    assert_eq!(published.current_version, 1);
    assert_eq!(db.study_versions(&study.id).unwrap().len(), 1);

    let original_board_count = db.boards("study_chapter", &chapter.id).unwrap().len();
    assert!(
        db.add_chapter(&study.id, "New chapter", &primary.start_fen, "")
            .is_err()
    );
    assert!(
        db.add_board_to_chapter(
            &study.id,
            &chapter.id,
            "New board",
            &primary.start_fen,
            "{}"
        )
        .is_err()
    );
    assert!(
        db.update_study(&study.id, Some("Rewritten"), None, None)
            .is_err()
    );
    assert!(
        db.update_chapter(&study.id, &chapter.id, None, Some("changed"))
            .is_err()
    );
    assert!(
        db.write_study_text(&study.id, Some(&chapter.id), "changed")
            .is_err()
    );
    assert!(db.delete_chapter(&study.id, &chapter.id).is_err());
    assert!(db.duplicate_chapter(&study.id, &chapter.id).is_err());
    assert!(
        db.reorder_chapters(&study.id, std::slice::from_ref(&chapter.id))
            .is_err()
    );
    assert!(
        db.set_chapter_primary_board(&study.id, &chapter.id, &primary.id)
            .is_err()
    );
    assert_eq!(db.chapters(&study.id).unwrap().len(), 1);
    assert_eq!(
        db.boards("study_chapter", &chapter.id).unwrap().len(),
        original_board_count
    );
    assert_eq!(
        db.study_versions(&study.id).unwrap()[0].bundle_json,
        version.bundle_json
    );

    let copy = db.copy_study(&study.id).unwrap();
    assert_ne!(copy.id, study.id);
    assert_eq!(copy.lifecycle, "draft");
    let copied_chapters = db.chapters(&copy.id).unwrap();
    assert_eq!(copied_chapters.len(), 1);
    let copied_boards = db.boards("study_chapter", &copied_chapters[0].id).unwrap();
    assert_eq!(copied_boards.len(), 2);
    assert_eq!(copied_boards[0].content_json, r#"{"moves":["e4"]}"#);

    db.set_study_progress(
        &study.id,
        &chapter.id,
        &primary.id,
        "local",
        true,
        Some(1),
        Some(1.0),
        Some(0),
        None,
    )
    .unwrap();
    let progress = db.study_progress(&study.id, "local").unwrap();
    assert_eq!(progress.len(), 1);
    assert!(progress[0].completed);
    assert_eq!(progress[0].attempts, 1);
}

#[test]
fn ai_sessions_persist_turns_in_order() {
    use rbc_db::AiTurnInput;
    let db = Db::open_memory().unwrap();
    let session = db
        .create_ai_session(
            "Test chat",
            "chat",
            None,
            None,
            SessionProfile {
                model_json: r#"{"model":"test"}"#,
                context_spec_json: r#"{"id":"chat-v1"}"#,
                permissions_json: "{}",
            },
        )
        .unwrap();
    assert_eq!(db.ai_sessions().unwrap().len(), 1);

    let first = AiTurnInput {
        role: "user".into(),
        content: "hello".into(),
        context_json: r#"{"position":{}}"#.into(),
        context_sha256: "abc".into(),
        ..AiTurnInput::default()
    };
    let turn = db.append_ai_turn(&session.id, &first).unwrap();
    assert_eq!(turn.seq, 1);
    assert_eq!(turn.content, "hello");

    let second = AiTurnInput {
        role: "assistant".into(),
        content: "hi".into(),
        tokens_in: 3,
        tokens_out: 1,
        ..AiTurnInput::default()
    };
    let turn = db.append_ai_turn(&session.id, &second).unwrap();
    assert_eq!(turn.seq, 2);

    let turns = db.ai_turns(&session.id).unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].seq, 1);
    assert_eq!(turns[1].seq, 2);

    let renamed = db.rename_ai_session(&session.id, "Renamed").unwrap();
    assert_eq!(renamed.title, "Renamed");
    db.archive_ai_session(&session.id).unwrap();
    assert!(db.ai_sessions().unwrap().is_empty());
}

#[test]
fn a_long_event_log_is_read_in_pages() {
    let db = Db::open_memory().unwrap();
    let append = |stream: &str, kind: &str| {
        db.append_ai_event("session", stream, &format!(r#"{{"type":"{kind}"}}"#))
            .unwrap()
            .event_id
    };
    assert_eq!(db.last_finished_ai_turn("session", "s").unwrap(), 0);
    for _ in 0..600 {
        append("s", "content_delta");
    }
    let done = append("s", "turn_done");
    append("s", "turn_started");
    append("other", "turn_done");

    let first = db.ai_events("session", "s", 0).unwrap();
    assert_eq!((first.len(), first[0].event_id), (500, 1));
    let rest = db.ai_events("session", "s", first[499].event_id).unwrap();
    assert_eq!((rest.len(), rest[0].event_id), (102, 501));
    assert!(db.ai_events("session", "s", 602).unwrap().is_empty());

    // Starting after the finished turn leaves only the one still running.
    assert_eq!(db.last_finished_ai_turn("session", "s").unwrap(), done);
    assert_eq!(db.ai_events("session", "s", done).unwrap().len(), 1);
}

#[test]
fn ai_matches_save_state_and_pgn() {
    let db = Db::open_memory().unwrap();
    let session = db
        .create_ai_session("Match", "play", None, None, SessionProfile::default())
        .unwrap();
    let config = rbc_wire::MatchConfig::default();
    let game = db
        .create_ai_match(Some(&session.id), &config, r#"{"state":"playing"}"#, "")
        .unwrap();
    assert_eq!(game.state_json, r#"{"state":"playing"}"#);
    assert_eq!(game.config.as_ref(), Some(&config));
    assert_eq!(
        game.white.as_ref(),
        Some(&config.white),
        "seats come from the config"
    );
    assert_eq!(game.black.as_ref(), Some(&config.black));
    assert!(game.ended.is_none());
    let saved = db
        .save_ai_match(
            &game.id,
            r#"{"state":"finished"}"#,
            "[Event \"x\"]\n\n1. e4 *\n",
            Some(r#"{"score":"1-0"}"#),
            Some("checkmate"),
            true,
        )
        .unwrap();
    assert_eq!(saved.termination.as_deref(), Some("checkmate"));
    assert!(saved.ended.is_some());
    assert!(saved.pgn.contains("e4"));
}

/// A match row reads whatever its seats and config hold: a config from the
/// first matches (before clocks and watch settings) reads with their defaults,
/// and seats the browser check seeds by hand read as none instead of failing
/// the list.
#[test]
fn a_stored_match_reads_whatever_its_seats_hold() {
    let db = Db::open_memory().unwrap();
    db.connection_for_test()
        .execute_batch(
            r#"INSERT INTO ai_matches (id, white_json, black_json, config_json, state_json, created)
               VALUES ('first', '{"kind":"human","name":"A"}',
                       '{"kind":"model","provider":"p","model":"m"}',
                       '{"start_fen":"8/8/8/8/8/8/8/K6k w - - 0 1",
                         "white":{"kind":"human","name":"A"},
                         "black":{"kind":"model","provider":"p","model":"m"},
                         "max_plies":300,"max_retries":3,"rated":false,
                         "ruleset":"standard-v1"}',
                       '{}', 1);
               INSERT INTO ai_matches (id, white_json, black_json, state_json, created)
               VALUES ('fixture', '{"model":"Quartz"}', '{"model":"Zinc"}', '{}', 2);"#,
        )
        .unwrap();
    let rows = db.ai_matches(10).unwrap();
    let [fixture, first] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    assert_eq!(fixture.id, "fixture");
    assert_eq!((&fixture.white, &fixture.black), (&None, &None));
    assert!(fixture.config.is_none(), "the column default '{{}}'");

    assert_eq!(
        first.white,
        Some(rbc_wire::Player::Human { name: "A".into() })
    );
    let config = first.config.as_ref().expect("the first config shape");
    assert_eq!(config.black, first.black.clone().unwrap());
    assert_eq!(config.time_control, None);
    assert_eq!(config.watch, rbc_wire::WatchSettings::default());
}

#[test]
fn ai_session_budget_refuses_a_turn_once_spent() {
    let db = Db::open_memory().unwrap();
    let session = db
        .create_ai_session("Budgeted", "chat", None, None, SessionProfile::default())
        .unwrap();
    let has_budget = || {
        db.ai_session(&session.id)
            .unwrap()
            .expect("session")
            .has_budget()
    };
    // No ceiling means it always may.
    assert!(has_budget());
    assert_eq!(session.token_budget, None);
    assert_eq!(session.tokens_used, 0);

    // With a ceiling of 100 tokens, 60 spent leaves room and 40 more does not.
    db.set_ai_session_budget(&session.id, Some(100)).unwrap();
    assert!(has_budget());
    assert_eq!(db.add_ai_session_tokens(&session.id, 60).unwrap(), 60);
    assert!(has_budget());
    assert_eq!(db.add_ai_session_tokens(&session.id, 40).unwrap(), 100);
    assert!(
        !has_budget(),
        "a session at its ceiling takes no more turns"
    );

    // Clearing the ceiling lets it run again.
    db.set_ai_session_budget(&session.id, None).unwrap();
    assert!(has_budget());
}

#[test]
fn ai_session_budget_survives_a_reopen_of_the_row() {
    let db = Db::open_memory().unwrap();
    let session = db
        .create_ai_session("Persisted", "chat", None, None, SessionProfile::default())
        .unwrap();
    db.set_ai_session_budget(&session.id, Some(500)).unwrap();
    db.add_ai_session_tokens(&session.id, 120).unwrap();

    let reloaded = db.ai_session(&session.id).unwrap().unwrap();
    assert_eq!(reloaded.token_budget, Some(500));
    assert_eq!(reloaded.tokens_used, 120);
}

#[test]
fn a_review_is_kept_until_its_game_changes() {
    let db = Db::open_memory().unwrap();
    let id = db.import_pgn(PGN, None).unwrap()[0];
    assert!(db.review(id).unwrap().is_none());
    db.save_review(id, 8, "{}").unwrap();
    db.save_review(id, 12, r#"{"a":1}"#).unwrap();
    assert_eq!(db.review(id).unwrap().as_deref(), Some(r#"{"a":1}"#));
    db.truncate_mainline(id, 2).unwrap();
    assert!(db.review(id).unwrap().is_none(), "the moves changed");
    db.save_review(id, 8, "{}").unwrap();
    db.delete_game(id).unwrap();
    assert!(db.review(id).unwrap().is_none(), "the game is gone");
    db.save_review(id, 8, "{}").unwrap();
    assert!(db.review(id).unwrap().is_none(), "no such game");
}

/// A kept review is offered again only at its own depth and only with the
/// evals of every position it was worked out from.
#[test]
fn a_stored_review_needs_its_depth_and_every_eval() {
    let db = Db::open_memory().unwrap();
    let id = db.import_pgn(PGN, None).unwrap()[0];
    let game = db.get(id).unwrap().unwrap();
    let plies = game.moves.split_whitespace().count();
    let evals: Vec<_> = (0..=plies as i64)
        .map(|ply| (ply, Some(10), None))
        .collect();
    assert!(db.save_report_if(&game, 12, &evals, "{}").unwrap());
    assert_eq!(
        db.stored_review(id, 12, plies).unwrap().as_deref(),
        Some("{}")
    );
    assert_eq!(
        db.stored_review(id, 8, plies).unwrap(),
        None,
        "another depth"
    );
    assert_eq!(
        db.stored_review(id, 12, plies + 1).unwrap(),
        None,
        "a ply short"
    );
    db.save_evals(id, 12, &evals[..plies]).unwrap();
    assert_eq!(
        db.stored_review(id, 12, plies).unwrap(),
        None,
        "an eval is missing"
    );
}

/// A change computed from a state that has since moved on is refused, so an
/// engine move that took seconds cannot undo a resignation made meanwhile.
#[test]
fn an_ai_match_save_from_a_stale_read_is_refused() {
    let db = Db::open_memory().unwrap();
    let game = db
        .create_ai_match(
            None,
            &rbc_wire::MatchConfig::default(),
            r#"{"state":"playing"}"#,
            "",
        )
        .unwrap();
    let read = game.state_json.clone();
    // Someone else resigns while the engine is thinking.
    assert!(
        db.save_ai_match_if(
            &game.id,
            &read,
            r#"{"resigned":true}"#,
            "1-0",
            None,
            Some("resignation"),
            true
        )
        .unwrap()
    );
    // The engine's move, computed from the old state, must not land.
    assert!(
        !db.save_ai_match_if(
            &game.id,
            &read,
            r#"{"moved":true}"#,
            "1. e4",
            None,
            None,
            false
        )
        .unwrap()
    );
    let now = db.ai_match(&game.id).unwrap().unwrap();
    assert_eq!(now.state_json, r#"{"resigned":true}"#);
    assert_eq!(now.termination.as_deref(), Some("resignation"));
}

#[test]
fn a_second_provider_with_the_same_label_is_refused_by_name() {
    let db = Db::open_memory().unwrap();
    let url = "http://127.0.0.1:9/v1";
    db.add_provider("One", "openai_compatible", url, None)
        .unwrap();
    let two = db
        .add_provider("Two", "openai_compatible", url, None)
        .unwrap();
    for error in [
        db.add_provider("One", "openai_compatible", url, None)
            .map(drop)
            .unwrap_err(),
        db.update_provider(&two.id, Some("One"), None, None)
            .map(drop)
            .unwrap_err(),
    ] {
        assert!(
            matches!(error.downcast_ref(), Some(Refusal::Conflict(why)) if why.contains("`One`")),
            "{error}"
        );
    }
    assert_eq!(db.list_providers().unwrap().len(), 2);
}

/// Standings are a projection of the state, so one never lands without the other.
#[test]
fn a_tournament_is_saved_with_its_standings_or_not_at_all() {
    use rbc_db::tournament::{StandingRow, TournamentRow};
    let db = Db::open_memory().unwrap();
    let cup = |state: &str| TournamentRow {
        id: "cup".into(),
        name: "Cup".into(),
        format: "knockout".into(),
        status: "running".into(),
        state_json: state.into(),
    };
    let standing = |points: f64| StandingRow {
        competitor: "A".into(),
        points,
        played: 1,
        wins: 1,
        buchholz: 0.0,
        sonneborn_berger: 0.0,
    };
    db.save_tournament(&cup("one"), &[standing(1.0)]).unwrap();
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON tournament_standings
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.save_tournament(&cup("two"), &[standing(2.0)]).is_err());
    assert_eq!(db.tournament("cup").unwrap(), Some(cup("one")));
    assert_eq!(db.standings_of("cup").unwrap(), [standing(1.0)]);
}

/// The rating moves by the puzzle's own rating, even an absurd imported one, and
/// an attempt at a puzzle that is not here records nothing.
#[test]
fn a_puzzle_attempt_is_scored_against_the_stored_puzzle() {
    let db = Db::open_memory().unwrap();
    let row = |id: &str, rating: i64| {
        format!("{id},8/8/8/8/8/8/8/K6k w - - 0 1,a1a2,{rating},75,90,100,,,\n")
    };
    db.import_puzzles_csv(&(row("easy", 400) + &row("hard", 2_000_000_000)))
        .unwrap();

    let error = db.record_puzzle_attempt("not-stored", false).unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(Refusal::NotFound(_))));
    assert!(db.puzzle_attempts(10).unwrap().is_empty());

    // A win over a far weaker puzzle gains nothing, over a far stronger one K.
    assert_eq!(
        db.record_puzzle_attempt("easy", true).unwrap(),
        (1500, 1500)
    );
    assert_eq!(
        db.record_puzzle_attempt("hard", true).unwrap(),
        (1500, 1532)
    );
}

/// A database that cannot be read says so. Taken as "no row", the failure would
/// restart the puzzle rating from 1500 or show an empty list.
#[test]
fn a_failed_read_is_an_error_not_an_absent_row() {
    let db = Db::open_memory().unwrap();
    let puzzle = db.next_puzzle(None, None).unwrap().expect("puzzle").id;
    assert!(db.tournament("nosuch").unwrap().is_none());
    assert!(db.rating_of("nobody").unwrap().is_none());
    assert!(db.next_repertoire_card(1).unwrap().is_none());
    db.connection_for_test()
        .execute_batch(
            "DROP TABLE settings; DROP TABLE tournaments; DROP TABLE ratings;
             DROP TABLE repertoire_cards;",
        )
        .unwrap();
    assert!(db.record_puzzle_attempt(&puzzle, true).is_err());
    assert!(db.puzzle_attempts(10).unwrap().is_empty());
    assert!(db.tournament("nosuch").is_err());
    assert!(db.rating_of("nobody").is_err());
    assert!(db.next_repertoire_card(1).is_err());
    db.connection_for_test()
        .execute_batch("DROP TABLE puzzles;")
        .unwrap();
    assert!(db.next_puzzle(None, None).is_err());
}
