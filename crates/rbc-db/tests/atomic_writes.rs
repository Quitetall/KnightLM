//! Writes that must happen together, happen together.

use rbc_db::Db;

#[test]
fn a_strict_import_with_one_illegal_game_stores_nothing() {
    let db = Db::open_memory().expect("db");
    let pgn = "[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n\n\
               [White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. e4 Ke7 2. Qh5 Qe1 0-1\n";
    assert!(
        db.import_pgn(pgn, None).is_err(),
        "the illegal second game was accepted"
    );
    assert_eq!(
        db.count().unwrap(),
        0,
        "the legal first game was stored anyway"
    );
}

#[test]
fn a_lenient_import_keeps_the_legal_games() {
    let db = Db::open_memory().expect("db");
    let pgn = "[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n\n\
               [White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. e4 Ke7 2. Qh5 Qe1 0-1\n";
    let (ids, skipped) = db.import_pgn_lenient(pgn, None).expect("lenient import");
    assert_eq!((ids.len(), skipped), (1, 1));
    assert_eq!(db.count().unwrap(), 1);
}

#[test]
fn migrations_reach_the_current_version_and_reopening_runs_none_again() {
    let dir = std::path::PathBuf::from(format!(
        "/tmp/knightlm-rbcdb-test/migrate-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.db");
    let path = path.to_str().unwrap();
    {
        let db = Db::open(path).expect("first open");
        db.import_pgn("[Result \"*\"]\n\n1. d4 *\n", None).unwrap();
    }
    // A second open must find every step done and keep the data.
    let db = Db::open(path).expect("second open");
    assert_eq!(db.count().unwrap(), 1);
    let version: String = rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(version, rbc_db::SCHEMA_VERSION.to_string());
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_players_record_counts_every_game_not_one_page() {
    let db = Db::open_memory().expect("db");
    let mut pgn = String::new();
    for i in 0..600 {
        let (w, b, r) = if i % 3 == 0 {
            ("Me", "You", "1-0")
        } else if i % 3 == 1 {
            ("You", "Me", "1-0")
        } else {
            ("Me", "You", "1/2-1/2")
        };
        pgn.push_str(&format!(
            "[White \"{w}\"]\n[Black \"{b}\"]\n[Result \"{r}\"]\n\n1. e4 {r}\n\n"
        ));
    }
    db.import_pgn(&pgn, None).unwrap();
    let r = db.player_record("Me").unwrap();
    assert_eq!((r.games, r.as_white, r.as_black), (600, 400, 200));
    assert_eq!(
        (r.wins, r.draws, r.losses, r.unfinished),
        (200, 200, 200, 0)
    );
}

#[test]
fn a_partial_search_returns_at_most_the_newest_500_games() {
    let db = Db::open_memory().expect("db");
    let pgn: String = (0..520).map(|_| "[Result \"*\"]\n\n1. e4 *\n\n").collect();
    let ids = db.import_pgn(&pgn, None).unwrap();
    let hits = db
        .search_position_partial("4k3/8/8/8/8/8/8/4K3 w - - 0 1")
        .unwrap();
    assert_eq!(hits.len(), 500);
    assert_eq!(hits[0].id, *ids.iter().max().unwrap());
}
