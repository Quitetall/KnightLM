//! Writes that must happen together, happen together.

use rbc_db::Db;
use rusqlite::trace::{TraceEvent, TraceEventCodes};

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

/// An imported study is written whole: a chapter refused part way leaves no
/// study, chapter, board or revision of it behind.
#[test]
fn a_study_import_that_fails_part_way_stores_nothing() {
    let db = Db::open_memory().unwrap();
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let board = |content: &str| rbc_db::NewBoard {
        title: "Imported".into(),
        variant: "standard".into(),
        start_fen: start.into(),
        content_json: content.into(),
    };
    let chapter = |title: &str| rbc_db::NewChapter {
        title: title.into(),
        notes_md: String::new(),
        boards: vec![board(r#"{"moves":["e4"]}"#), board(r#"{"moves":["d4"]}"#)],
        primary: 0,
    };
    let study = rbc_db::NewStudy {
        title: "Imported study".into(),
        description_md: String::new(),
        tags: Vec::new(),
        metadata_json: "{}".into(),
        chapters: vec![chapter("One"), chapter("Two")],
    };
    let imported = db.import_study(&study).unwrap();
    let chapters = db.chapters(&imported.id).unwrap();
    assert_eq!(chapters.len(), 2);
    let boards = db.chapter_boards(&chapters[1]).unwrap();
    let shown: Vec<_> = boards
        .iter()
        .map(|board| (board.content_json.as_str(), board.revision))
        .collect();
    assert_eq!(
        shown,
        [(r#"{"moves":["e4"]}"#, 2), (r#"{"moves":["d4"]}"#, 2)]
    );

    let rows = |db: &Db| -> Vec<i64> {
        let conn = db.connection_for_test();
        ["studies", "study_chapters", "boards", "board_revisions"]
            .iter()
            .map(|table| {
                conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap()
            })
            .collect()
    };
    let before = rows(&db);
    db.connection_for_test()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON study_chapters WHEN NEW.title = 'Two'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.import_study(&study).is_err());
    assert_eq!(rows(&db), before);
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

/// The import command holds the write lock for a whole batch at a time.
/// Opening a database that is already set up only reads, so it does not wait.
#[test]
fn opening_a_database_another_process_is_writing_does_not_wait() {
    let scratch = Scratch::new("open-busy");
    let path = scratch.0.join("shared.db");
    let path = path.to_str().unwrap();
    let importer = Db::open(path).unwrap();
    let conn = importer.connection_for_test();
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let opened = Db::open(path);
    conn.execute_batch("ROLLBACK").unwrap();
    opened.expect("open while another process writes");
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

/// The crate's functions as (name, place, body), each running from its `fn`
/// line to the next one. Unit tests at the end of a file are left out.
fn crate_functions() -> Vec<(String, String, String)> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut functions = Vec::new();
    for entry in std::fs::read_dir(&src).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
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
    functions
}

/// Whether `body` calls `name`, not counting longer names that end in it.
fn calls(body: &str, name: &str) -> bool {
    let call = format!("{name}(");
    body.match_indices(&call).any(|(at, _)| {
        !body[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// A function that writes does it in a transaction: through `Db::write`, in a
/// savepoint, or as a helper handed its caller's connection (which must then
/// be in one). A write outside one lets another process write between the
/// read it depends on and itself, and leaves half a change when the second
/// statement fails.
#[test]
fn every_write_runs_in_a_transaction() {
    // conn() writes only to roll back what a panic left open; the bulk calls
    // open and close the bulk load's own transaction; open_file creates the
    // schema with statements that may all run again, before anyone else can
    // see the connection; schema steps run inside migrate()'s per-step one;
    // copy_database writes a new file, not the database.
    let own = |name: &str| {
        [
            "conn",
            "begin_bulk",
            "commit_bulk",
            "open_file",
            "copy_database",
        ]
        .contains(&name)
    };
    let functions: Vec<_> = crate_functions()
        .into_iter()
        .filter(|(name, _, _)| !own(name) && !name.starts_with("migrate_v"))
        .collect();
    let atomic = |body: &str| {
        ["self.write(", ".savepoint()"]
            .iter()
            .any(|m| body.contains(m))
    };
    let helper = |body: &str| {
        let signature = body
            .split_once('{')
            .map_or(body, |(signature, _)| signature);
        signature.contains("&Connection") || signature.contains("&mut Connection")
    };
    // Writes outside a transaction of its own, directly or through a function
    // that does. Names are enough: a method and a helper of one name are
    // either both atomic or the helper is handed a transaction.
    let writes = |body: &str, loose: &[&str]| {
        let inner = body.split_once('{').map_or("", |(_, inner)| inner);
        !atomic(body)
            && ([".execute(", ".execute_batch("]
                .iter()
                .any(|w| inner.contains(w))
                || loose.iter().any(|w| calls(inner, w)))
    };
    let mut loose: Vec<&str> = Vec::new();
    loop {
        let more: Vec<&str> = functions
            .iter()
            .filter(|(name, _, body)| !loose.contains(&name.as_str()) && writes(body, &loose))
            .map(|(name, _, _)| name.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        loose.extend(more);
    }
    let offenders: Vec<String> = functions
        .iter()
        .filter(|(_, _, body)| writes(body, &loose) && !helper(body))
        .map(|(name, place, _)| format!("{place} {name}"))
        .collect();
    assert!(
        offenders.is_empty(),
        "put these writes in self.write(|tx| ...):\n{}",
        offenders.join("\n")
    );
}

/// One operation takes the lock once. Taking it twice lets another caller in
/// between, so what the second half reads back or writes is not what the first
/// half saw; taking it again inside a `write` closure deadlocks. Calling
/// another method that takes it counts.
#[test]
fn every_operation_takes_the_lock_once() {
    let functions: Vec<(String, String, String)> = crate_functions()
        .into_iter()
        .map(|(name, place, body)| (name, place, body.split_whitespace().collect()))
        .collect();
    let mut lockers: Vec<&str> = Vec::new();
    loop {
        let more: Vec<&str> = functions
            .iter()
            .filter(|(name, _, body)| {
                !lockers.contains(&name.as_str())
                    && (body.contains("self.conn()")
                        || lockers.iter().any(|l| body.contains(&format!("self.{l}("))))
            })
            .map(|(name, _, _)| name.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        lockers.extend(more);
    }
    let offenders: Vec<String> = functions
        .iter()
        .filter_map(|(name, place, body)| {
            let taken = body.matches("self.conn()").count()
                + lockers
                    .iter()
                    .map(|l| body.matches(&format!("self.{l}(")).count())
                    .sum::<usize>();
            (taken > 1).then(|| format!("{place} {name} ({taken} times)"))
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "take the lock once, and do the rest through &Connection helpers:\n{}",
        offenders.join("\n")
    );
}

/// Runs `work` on `db` while a second handle on the same file, as the import
/// command would hold, runs `other` just as `db` starts a statement beginning
/// with `at`. Returns what `other` returned.
fn meanwhile<T: Send + 'static>(
    db: &Db,
    path: &str,
    at: &'static str,
    other: impl FnOnce(&Db) -> anyhow::Result<T> + Send + 'static,
    work: impl FnOnce(),
) -> anyhow::Result<T> {
    let second = Db::open(path).unwrap();
    // A write turned away by the lock fails at once instead of after a timeout:
    // the holder is waiting for this very call to return.
    second
        .connection_for_test()
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let (sent, answer) = std::sync::mpsc::channel();
    let mut other = Some(other);
    let watch = move |event: TraceEvent<'_>| {
        if let TraceEvent::Stmt(_, sql) = event
            && sql.trim_start().starts_with(at)
            && let Some(other) = other.take()
        {
            let _ = sent.send(other(&second));
        }
    };
    db.connection_for_test()
        .trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(watch))
        .unwrap();
    work();
    db.connection_for_test()
        .trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
        .unwrap();
    answer.try_recv().expect("the statement never ran")
}

/// Two edits of one provider, each changing one field: neither undoes the other.
#[test]
fn an_edit_made_meanwhile_is_not_overwritten() {
    let scratch = Scratch::new("provider");
    let path = scratch.0.join("p.db");
    let path = path.to_str().unwrap();
    let db = Db::open(path).unwrap();
    let id = db
        .add_provider("local", "openai_compatible", "http://a", None)
        .unwrap()
        .id;
    let rename = id.clone();
    let renamed = meanwhile(
        &db,
        path,
        "UPDATE providers",
        move |other| other.update_provider(&rename, Some("renamed"), None, None),
        || {
            db.update_provider(&id, None, Some("http://b"), None)
                .unwrap();
        },
    );
    let row = db.provider(&id).unwrap().unwrap();
    assert_eq!(row.base_url, "http://b");
    if renamed.is_ok() {
        assert_eq!(row.label, "renamed", "the rename made meanwhile was lost");
    }
}

/// A generated setting (the MCP token) stored by someone else just before it
/// is first written here is kept, and returned: the token a person was shown
/// must be the one that works.
#[test]
fn a_setting_stored_meanwhile_is_the_one_kept() {
    let scratch = Scratch::new("token");
    let path = scratch.0.join("t.db");
    let path = path.to_str().unwrap();
    let db = Db::open(path).unwrap();
    let mut returned = String::new();
    meanwhile(
        &db,
        path,
        "BEGIN",
        |other| other.set_setting("token", "theirs"),
        || {
            returned = db
                .setting_or_insert_with("token", || Ok("ours".into()))
                .unwrap();
        },
    )
    .unwrap();
    assert_eq!(db.setting("token").unwrap().as_deref(), Some("theirs"));
    assert_eq!(returned, "theirs");
    db.set_setting("token", " ").unwrap();
    let made = db.setting_or_insert_with("token", || Ok("new".into()));
    assert_eq!(made.unwrap(), "new", "a blank value counts as none");
    let unused = db.setting_or_insert_with("token", || panic!("already set"));
    assert_eq!(unused.unwrap(), "new");
}

/// Two reviews of one card: the second starts from the first, not from the
/// card as it was before either.
#[test]
fn a_review_made_meanwhile_is_counted() {
    let scratch = Scratch::new("review");
    let path = scratch.0.join("r.db");
    let path = path.to_str().unwrap();
    let db = Db::open(path).unwrap();
    let repertoire = db.create_repertoire("e4", "white").unwrap().id;
    db.import_repertoire_pgn(repertoire, "1. e4 *").unwrap();
    let card = db.next_repertoire_card(repertoire).unwrap().unwrap().id;
    let missed = meanwhile(
        &db,
        path,
        "UPDATE repertoire_cards",
        move |other| other.review_repertoire_card(card, false),
        || {
            db.review_repertoire_card(card, true).unwrap();
        },
    );
    let after = db
        .connection_for_test()
        .query_row(
            "SELECT reviews, lapses FROM repertoire_cards WHERE id = ?1",
            [card],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap();
    if missed.is_ok() {
        assert_eq!(after, (2, 1), "the review made meanwhile was lost");
    }
}

/// A repertoire deleted while cards are imported into it takes them with it:
/// no card is left that belongs to nothing.
#[test]
fn cards_are_not_kept_for_a_repertoire_deleted_meanwhile() {
    let scratch = Scratch::new("cards");
    let path = scratch.0.join("c.db");
    let path = path.to_str().unwrap();
    let db = Db::open(path).unwrap();
    let repertoire = db.create_repertoire("e4", "white").unwrap().id;
    let _ = meanwhile(
        &db,
        path,
        "BEGIN",
        move |other| other.delete_repertoire(repertoire),
        || {
            let _ = db.import_repertoire_pgn(repertoire, "1. e4 e5 2. Nf3 *");
        },
    );
    let orphans: i64 = db
        .connection_for_test()
        .query_row(
            "SELECT COUNT(*) FROM repertoire_cards
             WHERE repertoire_id NOT IN (SELECT id FROM repertoires)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
}

/// A study deleted just as a comparison with it is stored: the comparison is
/// refused, not stored naming a study that is gone.
#[test]
fn a_comparison_is_not_stored_for_a_study_deleted_meanwhile() {
    let scratch = Scratch::new("compare");
    let path = scratch.0.join("s.db");
    let path = path.to_str().unwrap();
    let db = Db::open(path).unwrap();
    let [left, right] = ["Old", "New"].map(|title| db.create_study(title, "").unwrap().id);
    let deleted = right.clone();
    let scope = rbc_wire::CompareScope { left, right };
    let mut stored = Ok(());
    meanwhile(
        &db,
        path,
        "BEGIN",
        move |other| other.delete_study(&deleted),
        || stored = db.set_compare_scope(&scope),
    )
    .unwrap();
    assert!(stored.is_err(), "the comparison was stored");
    assert_eq!(db.compare_scope().unwrap(), None);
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
