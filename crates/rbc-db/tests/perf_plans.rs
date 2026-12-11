//! The hot queries must use their index.
//!
//! A missing index does not fail a test - it just makes the app slow once a
//! conversation is long, which is the hardest kind of slowness to notice and the
//! easiest to reintroduce. These assert the query *plan* rather than a timing:
//! a plan is deterministic, so this cannot flake on a busy machine. The plans are
//! of the statements the crate really ran, caught by SQLite's trace hook.
#![allow(clippy::unwrap_used)]

use rbc_db::{AiTurnInput, Db, GameQuery, SessionProfile};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::sync::mpsc;

/// Runs `work` and returns each statement it ran with its query plan.
fn plans(db: &Db, work: impl FnOnce()) -> Vec<(String, String)> {
    let (seen, ran) = mpsc::channel();
    let watch = move |event: TraceEvent<'_>| {
        if let TraceEvent::Stmt(statement, _) = event {
            let _ = seen.send(statement.expanded_sql().unwrap_or_default());
        }
    };
    db.connection_for_test()
        .trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(watch))
        .unwrap();
    work();
    let mut conn = db.connection_for_test();
    conn.trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
        .unwrap();
    ran.try_iter()
        .filter(|sql| !sql.starts_with("BEGIN") && !sql.starts_with("COMMIT"))
        .map(|sql| {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let steps = stmt
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            (sql, steps.join(" | "))
        })
        .collect()
}

/// `table` is reached by at least one of the statements and scanned by none.
fn assert_never_scans(plans: &[(String, String)], table: &str) {
    assert!(
        plans.iter().any(|(sql, _)| sql.contains(table)),
        "nothing read {table}: {plans:#?}"
    );
    for (sql, plan) in plans {
        assert!(!plan.contains(&format!("SCAN {table}")), "{sql}\n{plan}");
    }
}

#[test]
fn a_conversation_is_read_and_continued_through_its_index() {
    let db = Db::open_memory().unwrap();
    let id = db
        .create_ai_session(
            "plans",
            "chat",
            None,
            None,
            SessionProfile {
                model_json: r#"{"model":"bench"}"#,
                context_spec_json: r#"{"id":"chat-v1"}"#,
                permissions_json: "{}",
            },
        )
        .unwrap()
        .id;
    let turn = AiTurnInput {
        role: "user".into(),
        content: "hello".into(),
        ..AiTurnInput::default()
    };
    let plans = plans(&db, || {
        db.append_ai_turn(&id, &turn).unwrap();
        db.ai_turns(&id).unwrap();
    });
    assert_never_scans(&plans, "ai_turns");
}

#[test]
fn an_event_is_appended_and_replayed_through_the_stream_index() {
    let db = Db::open_memory().unwrap();
    let plans = plans(&db, || {
        db.append_ai_event("session", "x", "{}").unwrap();
        db.ai_events("session", "x", 0).unwrap();
    });
    assert_never_scans(&plans, "ai_events");
}

/// Measured at 301 ms against a 150k-game database when the band was written as
/// two OR groups (one for the floor, one for the ceiling), because each group
/// spans two columns and SQLite will not use an index for either. One range per
/// column brings it to 7 ms.
#[test]
fn an_elo_band_uses_both_elo_indexes() {
    let db = Db::open_memory().unwrap();
    let query = GameQuery {
        elo_min: Some(2000),
        elo_max: Some(2200),
        sort: Some("date".into()),
        ..GameQuery::default()
    };
    let plans = plans(&db, || {
        db.query(&query).unwrap();
    });
    assert_never_scans(&plans, "games");
}

/// Adding or deleting one game recounts its own players, event and openings, not
/// the whole database.
#[test]
fn writing_one_game_never_scans_the_games() {
    let db = Db::open_memory().unwrap();
    let pgn = "[Event \"E\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n";
    db.import_pgn(pgn, None).unwrap();
    db.build_opening_index().unwrap();
    let plans = plans(&db, || {
        let id = db.import_pgn(pgn, None).unwrap()[0];
        db.truncate_mainline(id, 1).unwrap();
        db.delete_game(id).unwrap();
    });
    assert!(plans.len() > 20, "{plans:#?}");
    // g, p1 and p2 are games and positions where the opening index reads them.
    for table in ["games", "g", "p1", "p2", "player_stats", "event_stats"] {
        let scans: Vec<_> = plans
            .iter()
            // "Is there any game at all" stops at the first row.
            .filter(|(sql, _)| !sql.starts_with("SELECT EXISTS"))
            .filter(|(_, plan)| plan.contains(&format!("SCAN {table}")))
            .collect();
        assert!(scans.is_empty(), "{scans:#?}");
    }
}
