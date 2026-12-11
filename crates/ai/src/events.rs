//! The replayable event log behind an assistant session's stream.
//!
//! A turn emits normalized events as it runs ([`AiEventPayload`]). Persisting
//! them gives the client two things it cannot get from the transcript alone:
//! a cursor (`after`) to reconnect from, and the exact order in which deltas,
//! tool calls and usage arrived.
//!
//! Ids are assigned by the store, not by the caller, so two writers on one
//! stream can never hand a client two different events under the same id.

use anyhow::{Context as _, Result};

use crate::protocol::{AiEvent, AiEventPayload};
use rbc_db::Db;

/// How `ai_events.stream_kind` spells a session's stream. Stored rows use it.
const SESSION: &str = "session";

/// Events read back from a stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Replay {
    pub events: Vec<AiEvent>,
    /// Where to read on from: the last row read, even one that was skipped, or
    /// the cursor asked for when there was nothing after it.
    pub cursor: u64,
}

/// The event log of one database.
pub struct EventLog<'a> {
    db: &'a Db,
}

impl<'a> EventLog<'a> {
    /// Read and write the log in `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Append one event to a session's stream and return it with its id.
    pub fn append(&self, session_id: &str, payload: &AiEventPayload) -> Result<AiEvent> {
        let json = serde_json::to_string(payload).context("serializing an event payload")?;
        let row = self.db.append_ai_event(SESSION, session_id, &json)?;
        Ok(AiEvent::new(row.event_id as u64, payload.clone()))
    }

    /// What a session's stream holds after `after`, in order.
    ///
    /// An event another build wrote in a shape this one cannot read is skipped:
    /// failing on it would end the stream at the same row on every reconnect.
    pub fn replay(&self, session_id: &str, after: u64) -> Result<Replay> {
        let rows = self.db.ai_events(SESSION, session_id, after as i64)?;
        let cursor = rows.last().map_or(after, |row| row.event_id as u64);
        let events = rows
            .into_iter()
            .filter_map(|row| {
                let payload = serde_json::from_str(&row.payload_json).ok()?;
                Some(AiEvent::new(row.event_id as u64, payload))
            })
            .collect();
        Ok(Replay { events, cursor })
    }

    /// Where a client that names no cursor starts: after the session's last
    /// finished turn. It shows the finished turns already, and a turn that is
    /// still running is replayed from its first event.
    pub fn live_cursor(&self, session_id: &str) -> Result<u64> {
        Ok(self.db.last_finished_ai_turn(SESSION, session_id)? as u64)
    }
}
