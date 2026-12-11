//! The player and event catalogs and the opening index are counted from the
//! games. Every write keeps them equal to counting everything again.
#![allow(clippy::unwrap_used)]

use rbc_db::{Db, GameTags};

const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

fn pgn(tags: &str, moves: &str, result: &str) -> String {
    format!("{tags}[Result \"{result}\"]\n\n{moves} {result}\n\n")
}

fn players(white: &str, elo: u32, black: &str) -> String {
    format!("[White \"{white}\"]\n[WhiteElo \"{elo}\"]\n[Black \"{black}\"]\n")
}

/// The stored rows of every derived table, as text. Rows a write brought down to
/// nothing are left out: they count no game.
fn derived(db: &Db) -> Vec<String> {
    let conn = db.connection_for_test();
    let mut stmt = conn
        .prepare(
            "SELECT 'player ' || name || ' ' || COALESCE(elo, '-') || ' ' || games FROM player_stats
             UNION ALL SELECT 'event ' || name || ' ' || games FROM event_stats
             UNION ALL SELECT 'opening ' || key || ' ' || uci || ' ' || games || ' ' || white
                              || ' ' || draw || ' ' || black
                       FROM opening_moves WHERE games > 0
             ORDER BY 1",
        )
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn assert_counted_from_the_games(db: &Db, after: &str) {
    let kept = derived(db);
    db.build_catalogs().unwrap();
    db.build_opening_index().unwrap();
    assert_eq!(kept, derived(db), "after {after}");
}

#[test]
fn every_write_keeps_the_counts_right() {
    let db = Db::open_memory().unwrap();
    let seed = pgn(
        &format!("[Event \"Cup\"]\n{}", players("Ann", 2100, "Bob")),
        "1. e4 e5 2. Nf3",
        "1-0",
    ) + &pgn(&players("Bob", 1900, "Ann"), "1. d4 d5", "1/2-1/2");
    let ids = db.import_pgn(&seed, None).unwrap();
    db.build_opening_index().unwrap();
    assert_counted_from_the_games(&db, "the first import");

    let cup = format!("[Event \"Open\"]\n{}", players("Ann", 2300, "Cyd"));
    let third = db.import_pgn(&pgn(&cup, "1. e4 c5", "0-1"), None).unwrap()[0];
    assert_counted_from_the_games(&db, "a strict import");

    let solo = pgn(&players("Dee", 1500, "Dee"), "1. e4 e5", "*");
    db.import_pgn_lenient(&format!("{solo}{}", pgn("", "1. e4 Ke3", "1-0")), None)
        .unwrap();
    assert_counted_from_the_games(&db, "a lenient import");

    let tags = GameTags {
        white: Some("Anna".into()),
        event: Some("Final".into()),
        result: Some("1/2-1/2".into()),
        white_elo: Some(1800),
        ..Default::default()
    };
    db.update_tags(third, &tags).unwrap();
    assert_counted_from_the_games(&db, "a tag edit");

    db.update_pgn_tree(ids[0], "1. e4 e6 2. d4 d5 *").unwrap();
    assert_counted_from_the_games(&db, "a tree edit");
    db.truncate_mainline(ids[0], 1).unwrap();
    assert_counted_from_the_games(&db, "a truncation");

    db.delete_game(ids[0]).unwrap();
    assert_counted_from_the_games(&db, "a delete");
    db.delete_game(third).unwrap();
    let names: Vec<String> = db.players().unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(
        names,
        ["Dee", "Ann", "Bob"],
        "Anna and Cyd have no games left"
    );
}

/// No event tags is a state of its own, not a catalog waiting to be built.
#[test]
fn listing_events_does_not_recount_games_that_name_none() {
    let db = Db::open_memory().unwrap();
    db.import_pgn(&pgn(&players("Ann", 2000, "Bob"), "1. e4", "*"), None)
        .unwrap();
    db.connection_for_test()
        .execute_batch("INSERT INTO player_stats VALUES ('marker', NULL, 1)")
        .unwrap();
    assert!(db.events().unwrap().is_empty());
    assert_eq!(db.stats().unwrap().players, 3, "the catalog was rebuilt");
}

/// A bulk load that stops part-way leaves the catalogs empty, and the next
/// import or read counts everything rather than only its own games.
#[test]
fn an_interrupted_bulk_load_leaves_catalogs_that_are_counted_again() {
    let db = Db::open_memory().unwrap();
    let game = |white: &str| pgn(&players(white, 2000, "Bob"), "1. e4", "*");
    db.import_pgn(&game("Ann"), None).unwrap();
    db.begin_bulk().unwrap();
    db.import_pgn_lenient_opts(&game("Cyd"), None, false)
        .unwrap();
    db.commit_bulk().unwrap();
    db.import_pgn(&game("Dee"), None).unwrap();
    assert_eq!(db.players().unwrap()[0].games, 3, "Bob played all three");
    assert_eq!(db.players().unwrap().len(), 4);
}

/// Once built, the index answers for positions it covers, and positions past its
/// last ply are still counted from the games.
#[test]
fn the_explorer_counts_later_games_and_later_plies() {
    let db = Db::open_memory().unwrap();
    let long = "1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 5. O-O Be7 6. Re1 b5 7. Bb3 d6 8. c3 O-O";
    let ids = db.import_pgn(&pgn("", long, "1-0"), None).unwrap();
    db.build_opening_index().unwrap();
    db.import_pgn(&pgn("", "1. e4 c5", "0-1"), None).unwrap();
    let continuations = |fen: &str| -> Vec<(String, i64, i64)> {
        let mut all: Vec<_> = db
            .explore(fen)
            .unwrap()
            .continuations
            .into_iter()
            .map(|c| (c.san, c.games, c.white))
            .collect();
        all.sort();
        all
    };
    assert_eq!(
        continuations(AFTER_E4),
        [("c5".into(), 1, 0), ("e5".into(), 1, 1)]
    );
    let after_d6 = "r1bqk2r/2p1bppp/p1np1n2/1p2p3/4P3/1B3N2/PPPP1PPP/RNBQR1K1 w kq - 0 8";
    assert_eq!(continuations(after_d6), [("c3".into(), 1, 1)]);
    db.delete_game(ids[0]).unwrap();
    assert_eq!(continuations(AFTER_E4), [("c5".into(), 1, 0)]);
}

/// A player's record covers every game under any of their names.
#[test]
fn a_record_joins_names_and_calls_an_odd_result_unfinished() {
    let db = Db::open_memory().unwrap();
    let game =
        |white: &str, black: &str, result: &str| pgn(&players(white, 2000, black), "1. e4", result);
    let all = [
        game("Me", "Bob", "1-0"),
        game("Bob", "me_online", "1-0"),
        game("Me", "me_online", "1-0"),
        game("ME", "Me", "0-1"),
        game("Me", "Bob", "1/2-1/2"),
        game("Bob", "Me", "*"),
    ];
    db.import_pgn(&all.concat(), None).unwrap();
    db.insert_archive_game(
        &rbc_db::ArchiveGame {
            white: "Me".into(),
            black: "Bob".into(),
            result: "abandoned".into(),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let names = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
    let mine = db.player_record(&names(&["Me", "me_online"])).unwrap();
    assert_eq!((mine.games, mine.as_white, mine.as_black), (5, 3, 2));
    assert_eq!(
        (mine.wins, mine.draws, mine.losses, mine.unfinished),
        (1, 1, 1, 2)
    );
    assert_eq!(db.player_record(&[]).unwrap(), Default::default());
    assert_eq!(
        db.player_record(&names(&["Nobody"])).unwrap(),
        Default::default()
    );
}

#[test]
fn an_archive_game_is_indexed_whole_or_not_stored() {
    let db = Db::open_memory().unwrap();
    let game = |moves: &str| rbc_db::ArchiveGame {
        white: "Ann".into(),
        black: "Bob".into(),
        result: "1-0".into(),
        fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
        moves: moves.into(),
        ..Default::default()
    };
    db.insert_archive_game(&game("e4 e5"), true).unwrap();
    assert_eq!(db.search_position(AFTER_E4).unwrap().len(), 1);
    assert!(db.insert_archive_game(&game("e4 Ke3"), true).is_err());
    assert_eq!(db.count().unwrap(), 1);
    // Browse-only imports store the row as it is.
    db.insert_archive_game(&game("e4 Ke3"), false).unwrap();
    assert_eq!(db.count().unwrap(), 2);
}
