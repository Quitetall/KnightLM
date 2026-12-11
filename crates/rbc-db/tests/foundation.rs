//! Databases on disk: one an older build left behind, and one opened twice.
//!
//! Each fixture builds the state a real installation would have and asserts what
//! a person would notice after the upgrade or after a restart.

use rbc_db::{Db, SessionProfile};

/// A folder of its own for one test, removed even when the test fails.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rbc-fixture-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir)
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).to_str().expect("utf8 path").to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A database left behind by the previous release: a session row and a game,
/// stamped at version 3.
///
/// The schema itself is created by this build and then labelled v3, because the
/// migration this fixture exercises is the **v4 session reset** — the part a
/// person notices. A hand-written pre-v4 `games` table would only prove that my
/// guess at the old schema matched my own query.
fn write_v3_database(path: &str) {
    let db = Db::open(path).expect("create database");
    // A game through the real import path, so the row is well formed.
    db.import_pgn(
        "[Event \"Legacy cup\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 1-0\n",
        None,
    )
    .expect("import");
    {
        let conn = rusqlite::Connection::open(path).expect("reopen for the fixture rows");
        conn.execute_batch(
            "INSERT OR REPLACE INTO sessions (client, payload, updated)
                 VALUES ('old-client', '{\"tabs\":[{\"kind\":\"analysis\"}]}', 1);
             UPDATE schema_meta SET value = '3' WHERE key = 'version';",
        )
        .expect("fixture rows");
    }
    drop(db);
}

#[test]
fn fixture_a_v3_database_upgrades_and_keeps_its_games() {
    let scratch = Scratch::new("v3");
    let path = scratch.file("v3.db");
    write_v3_database(&path);

    // Opening the file is the migration.
    let db = Db::open(&path).expect("open v3 database");
    assert_eq!(
        db.schema_version().expect("version"),
        rbc_db::SCHEMA_VERSION,
        "opening an old database brings it to the current schema"
    );

    // The games are untouched.
    let response = db.query(&Default::default()).expect("games");
    assert_eq!(
        response.total, 1,
        "the chess database is not part of the reset"
    );
    assert_eq!(response.games[0].white, "A");

    // The old session moved aside and is still readable.
    assert_eq!(
        db.legacy_session_count().expect("legacy"),
        1,
        "the reset keeps the old session for one release"
    );
    assert_eq!(
        db.load_session("old-client").expect("session"),
        None,
        "and clears the live table, so the notice has something to say"
    );
}

#[test]
fn fixture_a_session_and_its_turns_survive_a_reopen() {
    let scratch = Scratch::new("session");
    let path = scratch.file("sessions.db");

    let session_id = {
        let db = Db::open(&path).expect("db");
        let session = db
            .create_ai_session(
                "Ruy Lopez",
                "chat",
                None,
                None,
                SessionProfile {
                    model_json: r#"{"provider":"mock","model":"m1"}"#,
                    context_spec_json: r#"{"id":"chat-v1","version":"1"}"#,
                    permissions_json: "{}",
                },
            )
            .expect("session");
        db.append_ai_turn(
            &session.id,
            &rbc_db::AiTurnInput {
                role: "user".into(),
                content: "what should I play?".into(),
                context_json: "{}".into(),
                context_sha256: "abc".into(),
                ..Default::default()
            },
        )
        .expect("turn");
        session.id
    };

    // Reopen: the session and its transcript are still there.
    let db = Db::open(&path).expect("reopen");
    let turns = db.ai_turns(&session_id).expect("turns");
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].content, "what should I play?");
    assert_eq!(turns[0].seq, 1);
}
