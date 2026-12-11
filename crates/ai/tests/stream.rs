//! The event log.
//!
//! A stream is what a client reconnects to, so the properties that matter are
//! ordering, a cursor that never repeats or skips, and ids that survive a
//! restart.

use rbc_ai::events::EventLog;
use rbc_ai::protocol::{AiEvent, AiEventPayload, ErrorInfo, StopReason, Usage};
use rbc_db::Db;

const SESSION: &str = "session-1";

fn append_each(log: &EventLog<'_>, payloads: &[AiEventPayload]) -> Vec<AiEvent> {
    payloads
        .iter()
        .map(|payload| log.append(SESSION, payload).expect("append"))
        .collect()
}

fn payloads() -> Vec<AiEventPayload> {
    vec![
        AiEventPayload::TurnStarted {
            turn_id: "turn-1".into(),
            seq: 2,
        },
        AiEventPayload::ContextReady {
            sha256: "sha256:abc".into(),
            tokens: 42,
            spec_version: "chat-v1@1".into(),
        },
        AiEventPayload::ContentDelta {
            text: "Play e4.".into(),
        },
        AiEventPayload::ToolCall {
            id: "call_1".into(),
            name: "get_board".into(),
            arguments: serde_json::json!({"board_id": "b1"}),
        },
        AiEventPayload::ToolResult {
            id: "call_1".into(),
            ok: true,
            code: "applied".into(),
            summary: "read the board".into(),
        },
        AiEventPayload::Usage {
            usage: Usage {
                tokens_in: 12,
                tokens_out: 3,
                latency_ms: 40,
            },
        },
        AiEventPayload::TurnDone {
            turn_id: "turn-1".into(),
            stop_reason: StopReason::EndTurn,
        },
    ]
}

#[test]
fn stream_replays_events_in_order_with_monotonic_ids() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);

    let written = append_each(&log, &payloads());
    assert_eq!(written.len(), 7);
    let ids: Vec<u64> = written.iter().map(|event| event.event_id).collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5, 6, 7]);

    let replayed = log.replay(SESSION, 0).expect("replay").events;
    assert_eq!(replayed, written, "the log gives back what went in");

    // The payloads survive the trip through JSON unchanged.
    assert!(matches!(
        &replayed[2].payload,
        AiEventPayload::ContentDelta { text } if text == "Play e4."
    ));
    assert!(matches!(
        &replayed[5].payload,
        AiEventPayload::Usage { usage } if usage.tokens_in == 12 && usage.latency_ms == 40
    ));
}

#[test]
fn stream_reconnect_from_a_cursor_returns_only_what_is_new() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);

    append_each(&log, &payloads()[..3]);
    let cursor = log.replay(SESSION, 0).expect("replay").cursor;
    assert_eq!(cursor, 3);
    let nothing = log.replay(SESSION, cursor).expect("replay");
    assert!(nothing.events.is_empty());
    assert_eq!(nothing.cursor, cursor, "a quiet stream keeps its cursor");

    // The next turn starts where the last one stopped.
    append_each(&log, &payloads()[3..5]);
    let missed = log.replay(SESSION, cursor).expect("replay").events;
    assert_eq!(missed.len(), 2);
    assert_eq!(missed[0].event_id, 4);
    assert!(matches!(
        &missed[0].payload,
        AiEventPayload::ToolCall { name, .. } if name == "get_board"
    ));
}

#[test]
fn a_stream_without_a_cursor_starts_after_the_last_finished_turn() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);
    assert_eq!(log.live_cursor(SESSION).expect("cursor"), 0);

    let first = append_each(&log, &payloads());
    let done = first.last().expect("turn_done").event_id;
    assert_eq!(log.live_cursor(SESSION).expect("cursor"), done);

    // A turn that is still running is replayed from its start.
    append_each(&log, &payloads()[..3]);
    assert_eq!(log.live_cursor(SESSION).expect("cursor"), done);
    assert_eq!(log.replay(SESSION, done).expect("replay").events.len(), 3);
}

#[test]
fn stream_ids_do_not_repeat_after_a_restart() {
    let path = std::env::temp_dir().join(format!("rbc_stream_test_{}.db", std::process::id()));
    let path = path.to_str().expect("a utf-8 temp dir");
    let _ = std::fs::remove_file(path);
    let _removed = RemovedOnDrop(path);

    {
        let db = Db::open(path).expect("file database");
        let log = EventLog::new(&db);
        append_each(&log, &payloads()[..2]);
    }

    {
        // Reopening the same file is what a restart looks like from here.
        let db = Db::open(path).expect("reopened database");
        let log = EventLog::new(&db);
        let next = log
            .append(SESSION, &payloads()[2])
            .expect("append after restart");
        assert_eq!(next.event_id, 3, "the cursor keeps counting up");
        assert_eq!(log.replay(SESSION, 0).expect("replay").events.len(), 3);
    }
}

/// Removes the database file when the test ends, also when an assertion fails.
struct RemovedOnDrop<'a>(&'a str);

impl Drop for RemovedOnDrop<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

#[test]
fn streams_keep_separate_sequences() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);
    append_each(&log, &payloads()[..2]);

    let other = log.append("session-2", &payloads()[0]).expect("second");
    assert_eq!(other.event_id, 1, "a new session starts at 1");
    assert_eq!(log.replay(SESSION, 0).expect("first").events.len(), 2);
    assert_eq!(log.replay("session-2", 0).expect("second").events.len(), 1);
}

#[test]
fn an_event_this_build_cannot_read_is_passed_over() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);
    append_each(&log, &payloads()[..1]);
    db.append_ai_event("session", SESSION, r#"{"type":"from_a_newer_build"}"#)
        .expect("a newer build's event");

    let replay = log.replay(SESSION, 0).expect("replay");
    assert_eq!(replay.events.len(), 1);
    assert_eq!(replay.cursor, 2, "the next read starts after it");

    let next = log.append(SESSION, &payloads()[1]).expect("append");
    assert_eq!(log.replay(SESSION, 2).expect("replay").events, [next]);
}

#[test]
fn stream_round_trips_every_payload_shape() {
    let db = Db::open_memory().expect("in-memory database");
    let log = EventLog::new(&db);
    let payloads = vec![
        AiEventPayload::TurnStarted {
            turn_id: "t".into(),
            seq: 9,
        },
        AiEventPayload::ContextReady {
            sha256: "s".into(),
            tokens: 1,
            spec_version: "v".into(),
        },
        AiEventPayload::ReasoningDelta {
            text: "because".into(),
        },
        AiEventPayload::ContentDelta { text: "ok".into() },
        AiEventPayload::ToolCall {
            id: "c".into(),
            name: "n".into(),
            arguments: serde_json::json!({"a": [1, 2]}),
        },
        AiEventPayload::ToolResult {
            id: "c".into(),
            ok: false,
            code: "illegal".into(),
            summary: "no".into(),
        },
        AiEventPayload::BoardAction {
            board_id: "b".into(),
            revision: 3,
            action: "play_move".into(),
        },
        AiEventPayload::ApprovalRequired {
            approval_id: "a".into(),
            changeset_summary: "write".into(),
        },
        AiEventPayload::Usage {
            usage: Usage::default(),
        },
        AiEventPayload::TurnDone {
            turn_id: "t".into(),
            stop_reason: StopReason::ToolCalls,
        },
        AiEventPayload::Error {
            error: ErrorInfo {
                code: "provider_timeout".into(),
                message: "slow".into(),
                retryable: true,
                provider_code: None,
            },
        },
    ];
    let written = append_each(&log, &payloads);
    assert_eq!(written.len(), payloads.len());
    let replayed: Vec<AiEventPayload> = log
        .replay(SESSION, 0)
        .expect("replay")
        .events
        .into_iter()
        .map(|event| event.payload)
        .collect();
    assert_eq!(replayed, payloads);
}
