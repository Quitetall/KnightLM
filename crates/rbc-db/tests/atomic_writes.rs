//! Writes that must happen together, happen together.

use rbc_db::Db;

/// A directory of this test's own, removed when the test ends however it ends.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rbc-db-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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
    let scratch = Scratch::new("migrate");
    let path = scratch.0.join("m.db");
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
    let r = db.player_record(&["Me".to_owned()]).unwrap();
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

/// Replacing an annotation deletes the old one and inserts the new one; if
/// the insert fails, the old one must still be there.
#[test]
fn a_failed_annotation_replace_keeps_the_old_annotation() {
    let db = Db::open_memory().expect("db");
    let id = db
        .import_pgn("[Result \"*\"]\n\n1. e4 e5 *\n", None)
        .unwrap()[0];
    let note = |comment: &str| rbc_db::AnnotationInput {
        game_id: id,
        ply: 1,
        path: Some("0".into()),
        comment: Some(comment.into()),
        nag: None,
        shapes: None,
    };
    db.add_annotation(&note("first")).unwrap();
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON annotations
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.add_annotation(&note("second")).is_err());
    let kept = db.annotations(id).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].comment.as_deref(), Some("first"));
}

/// A setting is refused part-way through the list: the ones before it must not
/// be saved without it.
#[test]
fn several_settings_are_saved_together_or_not_at_all() {
    let db = Db::open_memory().unwrap();
    db.set_settings(&[("kept", Some("old")), ("gone", Some("x"))])
        .unwrap();
    db.set_settings(&[("gone", None)]).unwrap();
    assert_eq!(db.setting("gone").unwrap(), None);
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON settings WHEN NEW.key = 'bad'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let changes = [
        ("kept", Some("new")),
        ("added", Some("y")),
        ("bad", Some("z")),
    ];
    assert!(db.set_settings(&changes).is_err());
    assert_eq!(db.setting("kept").unwrap().as_deref(), Some("old"));
    assert_eq!(db.setting("added").unwrap(), None);
}

/// A full disk is not an unsupported game: the import stops, says so, and leaves
/// nothing behind that a retry would store twice.
#[test]
fn a_lenient_import_reports_a_failed_write_and_stores_nothing() {
    let db = Db::open_memory().unwrap();
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON games WHEN NEW.white = 'C'
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let game = |white: &str| format!("[White \"{white}\"]\n[Result \"*\"]\n\n1. e4 *\n\n");
    let two = game("A") + &game("C");
    assert!(db.import_pgn_lenient(&two, None).is_err());
    assert!(db.import_pgn(&two, None).is_err());
    assert_eq!(db.count().unwrap(), 0);
    assert!(db.players().unwrap().is_empty());
}

/// The desktop app and a command line tool may open the same new file at once:
/// each must find it ready, whichever of them runs the migrations.
#[test]
fn opening_one_new_file_from_several_places_at_once_works() {
    let scratch = Scratch::new("race");
    for round in 0..20 {
        let path = scratch.0.join(format!("{round}.db"));
        let path = path.to_str().unwrap();
        std::thread::scope(|scope| {
            let openers: Vec<_> = (0..4).map(|_| scope.spawn(|| Db::open(path))).collect();
            for opener in openers {
                let db = opener.join().unwrap().expect("open");
                assert_eq!(db.schema_version().unwrap(), rbc_db::SCHEMA_VERSION);
            }
        });
    }
}

/// A command line import or an MCP server may be writing the same file. A write
/// that first reads what it changes waits for it, like any other write.
#[test]
fn a_write_waits_for_another_process_to_finish_its_own() {
    let scratch = Scratch::new("busy");
    let path = scratch.0.join("shared.db");
    let path = path.to_str().unwrap();
    let app = Db::open(path).unwrap();
    let id = app
        .import_pgn("[Result \"*\"]\n\n1. e4 e5 *\n", None)
        .unwrap()[0];
    let other = Db::open(path).unwrap();
    let while_the_other_writes = |write: &dyn Fn()| {
        let (begun, ready) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let conn = other.connection_for_test();
                conn.execute_batch("BEGIN IMMEDIATE").unwrap();
                begun.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(200));
                conn.execute_batch("COMMIT").unwrap();
            });
            ready.recv().unwrap();
            write();
        });
    };
    while_the_other_writes(&|| {
        app.add_tree_move(id, "1", "Nf3", None).unwrap();
    });
    while_the_other_writes(&|| {
        let tags = rbc_db::GameTags {
            white: Some("Ann".into()),
            ..Default::default()
        };
        assert!(app.update_tags(id, &tags).unwrap());
    });
    while_the_other_writes(&|| {
        let read = app.get(id).unwrap().unwrap();
        assert!(app.save_report_if(&read, 1, &[], "{}").unwrap());
    });
    while_the_other_writes(&|| assert!(app.delete_game(id).unwrap()));
}

/// A file that cannot be made ready must not become the open database.
#[test]
fn a_failed_switch_keeps_the_open_database() {
    let scratch = Scratch::new("switch");
    let path = scratch.0.join("other.db");
    {
        let other = Db::open(path.to_str().unwrap()).unwrap();
        other
            .connection_for_test()
            .execute_batch(
                "DELETE FROM puzzles;
                 CREATE TRIGGER refuse BEFORE INSERT ON puzzles
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
    }
    let db = Db::open_memory().unwrap();
    db.set_setting("here", "yes").unwrap();
    assert!(db.switch_to(&path).is_err());
    assert_eq!(db.setting("here").unwrap().as_deref(), Some("yes"));
    assert_eq!(db.path(), "");

    let good = scratch.0.join("good.db");
    let clone = db.clone();
    db.switch_to(&good).unwrap();
    assert_eq!(clone.setting("here").unwrap(), None);
    assert_eq!(
        std::fs::canonicalize(clone.path()).unwrap(),
        std::fs::canonicalize(&good).unwrap()
    );
    assert!(clone.next_puzzle(None, None).unwrap().is_some());
}

/// A function in this crate that writes more than once does it in one
/// transaction (or savepoint), so a failure part-way leaves nothing behind.
/// Calling another method that writes counts too: each of those commits alone.
#[test]
fn every_multi_write_function_uses_a_transaction() {
    const WRITES: [&str; 2] = [".execute(", ".execute_batch("];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut functions = Vec::new();
    for entry in std::fs::read_dir(&src).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // Unit tests at the end of a file are not the crate's writes.
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let name = |line: &str| {
            let line = line.trim_start();
            let rest = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line)
                .strip_prefix("fn ")?;
            rest.split(['(', '<']).next().map(str::to_owned)
        };
        let starts: Vec<(usize, String)> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| Some((i, name(line)?)))
            .collect();
        for (k, (start, name)) in starts.iter().enumerate() {
            let end = starts.get(k + 1).map_or(lines.len(), |(next, _)| *next);
            let body: Vec<&str> = lines[*start..end]
                .iter()
                .copied()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            let place = format!("{}:{}", path.display(), start + 1);
            functions.push((name.clone(), place, body.join("\n")));
        }
    }
    let direct = |body: &str| -> usize { WRITES.iter().map(|w| body.matches(w).count()).sum() };
    let writers: Vec<String> = functions
        .iter()
        // conn() writes only to roll back what a panic left open.
        .filter(|(name, _, body)| name != "conn" && direct(body) > 0)
        .map(|(name, _, _)| format!("self.{name}("))
        .collect();
    let mut offenders = Vec::new();
    for (name, place, body) in &functions {
        // Schema steps run inside migrate()'s per-step transaction. The two study
        // clones are not atomic yet: drop their names when they are.
        if name.starts_with("migrate_v")
            || ["copy_study", "branch_study_from_version"].contains(&name.as_str())
        {
            continue;
        }
        let packed: String = body.split_whitespace().collect();
        let called: usize = writers
            .iter()
            .map(|w| packed.matches(w.as_str()).count())
            .sum();
        let atomic = ["transaction", "savepoint", "conn: &Connection", "tx: &"]
            .iter()
            .any(|m| body.contains(m));
        if direct(body) + called >= 2 && !atomic {
            offenders.push(format!("{place} {name}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "wrap these writes in a transaction:\n{}",
        offenders.join("\n")
    );
}

/// One panic must not take the database down for every later call, and the write
/// it interrupted must not survive.
#[test]
fn a_panic_under_the_lock_is_rolled_back_and_the_database_keeps_working() {
    let db = Db::open_memory().unwrap();
    db.set_setting("kept", "yes").unwrap();
    let other = db.clone();
    let panicked = std::thread::spawn(move || {
        let conn = other.connection_for_test();
        conn.execute_batch("BEGIN; DELETE FROM settings;").unwrap();
        panic!("while holding the lock");
    })
    .join();
    assert!(panicked.is_err());
    assert_eq!(db.setting("kept").unwrap().as_deref(), Some("yes"));
    db.set_setting("after", "saved").unwrap();
    assert_eq!(db.setting("after").unwrap().as_deref(), Some("saved"));
}

/// `Db::conn` recovers from a poisoned lock; a lock taken anywhere else with
/// `expect` or `unwrap` would bring back the panic on every later call.
#[test]
fn no_lock_is_taken_with_expect_or_unwrap() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&src).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap();
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        let packed: String = text.split_whitespace().collect();
        if packed.contains(".lock().expect(") || packed.contains(".lock().unwrap(") {
            offenders.push(entry.path().display().to_string());
        }
    }
    assert!(offenders.is_empty(), "use self.conn(): {offenders:?}");
}
