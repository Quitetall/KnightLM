//! AI sessions: their turns, their replayable event streams, and the audit log.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::refusal::not_found;
use crate::{Db, NOW};
use rbc_wire::{AiSession, AiTurn};

/// The three JSON blobs an AI session is created with.
///
/// They are separate columns but always travel together, and passing them as
/// three `&str` arguments made the call site a guessing game about which was
/// which.
#[derive(Debug, Clone, Copy)]
pub struct SessionProfile<'a> {
    pub model_json: &'a str,
    pub context_spec_json: &'a str,
    pub permissions_json: &'a str,
}

impl Default for SessionProfile<'_> {
    /// Empty objects, as the columns default to: the app's own model and
    /// context, and no granted scopes.
    fn default() -> Self {
        Self {
            model_json: "{}",
            context_spec_json: "{}",
            permissions_json: "{}",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AiTurnInput {
    pub role: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub tool_calls_json: String,
    pub tool_results_json: String,
    pub context_json: String,
    pub context_sha256: String,
    pub spec_version: String,
    pub template_version: String,
    pub tool_schema_version: String,
    pub engine_fingerprint: Option<String>,
    pub model_json: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub latency_ms: i64,
    pub error_json: Option<String>,
}

fn ai_session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiSession> {
    Ok(AiSession {
        token_budget: row.get(11)?,
        tokens_used: row.get(12)?,
        id: row.get(0)?,
        title: row.get(1)?,
        mode: row.get(2)?,
        home_board_id: row.get(3)?,
        target_board_id: row.get(4)?,
        model_json: row.get(5)?,
        context_spec_json: row.get(6)?,
        permissions_json: row.get(7)?,
        created: row.get(8)?,
        updated: row.get(9)?,
        archived: row.get::<_, i64>(10)? != 0,
    })
}

fn ai_turn_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiTurn> {
    Ok(AiTurn {
        id: row.get(0)?,
        session_id: row.get(1)?,
        seq: row.get(2)?,
        role: row.get(3)?,
        content: row.get(4)?,
        reasoning: row.get(5)?,
        tool_calls_json: row.get(6)?,
        tool_results_json: row.get(7)?,
        context_json: row.get(8)?,
        context_sha256: row.get(9)?,
        spec_version: row.get(10)?,
        template_version: row.get(11)?,
        tool_schema_version: row.get(12)?,
        engine_fingerprint: row.get(13)?,
        model_json: row.get(14)?,
        tokens_in: row.get(15)?,
        tokens_out: row.get(16)?,
        latency_ms: row.get(17)?,
        error_json: row.get(18)?,
        created: row.get(19)?,
    })
}

/// One stored, replayable stream event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiEventRow {
    pub stream_kind: String,
    pub stream_id: String,
    pub event_id: i64,
    pub payload_json: String,
    pub created: i64,
}

fn ai_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiEventRow> {
    Ok(AiEventRow {
        stream_kind: row.get(0)?,
        stream_id: row.get(1)?,
        event_id: row.get(2)?,
        payload_json: row.get(3)?,
        created: row.get(4)?,
    })
}

fn read_ai_session(conn: &Connection, id: &str) -> Result<Option<AiSession>> {
    Ok(conn
        .query_row(
            &format!("SELECT {AI_SESSION_COLUMNS} FROM ai_sessions WHERE id = ?1"),
            params![id],
            ai_session_row,
        )
        .optional()?)
}

const AI_EVENT_COLUMNS: &str = "stream_kind, stream_id, event_id, payload_json, created";

const AI_SESSION_COLUMNS: &str = "id, title, mode, home_board_id, target_board_id, model_json,     context_spec_json, permissions_json, created, updated, archived, token_budget, tokens_used";

const AI_TURN_COLUMNS: &str = "id, session_id, seq, role, content, reasoning, tool_calls_json,     tool_results_json, context_json, context_sha256, spec_version, template_version,     tool_schema_version, engine_fingerprint, model_json, tokens_in, tokens_out, latency_ms,     error_json, created";

impl Db {
    pub fn create_ai_session(
        &self,
        title: &str,
        mode: &str,
        home_board_id: Option<&str>,
        target_board_id: Option<&str>,
        profile: SessionProfile<'_>,
    ) -> Result<AiSession> {
        let SessionProfile {
            model_json,
            context_spec_json,
            permissions_json,
        } = profile;
        let id = Uuid::new_v4().to_string();
        self.write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO ai_sessions
                     (id, title, mode, home_board_id, target_board_id, model_json,
                      context_spec_json, permissions_json, created, updated, archived)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, {NOW}, {NOW}, 0)"
                ),
                params![
                    id,
                    title,
                    mode,
                    home_board_id,
                    target_board_id,
                    model_json,
                    context_spec_json,
                    permissions_json
                ],
            )?;
            read_ai_session(tx, &id)?.context("AI session just inserted")
        })
    }

    pub fn ai_session(&self, id: &str) -> Result<Option<AiSession>> {
        read_ai_session(&self.conn(), id)
    }

    pub fn ai_sessions(&self) -> Result<Vec<AiSession>> {
        self.ai_sessions_where(false)
    }

    /// Archived sessions, most recently changed first. Archiving only hides a
    /// session, so each of these can be restored with all its turns.
    pub fn archived_ai_sessions(&self) -> Result<Vec<AiSession>> {
        self.ai_sessions_where(true)
    }

    fn ai_sessions_where(&self, archived: bool) -> Result<Vec<AiSession>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {AI_SESSION_COLUMNS} FROM ai_sessions WHERE archived = ?1
             ORDER BY updated DESC, created DESC"
        ))?;
        Ok(stmt
            .query_map(params![archived], ai_session_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn rename_ai_session(&self, id: &str, title: &str) -> Result<AiSession> {
        self.update_ai_session(id, "title = ?1", title)
    }

    pub fn archive_ai_session(&self, id: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE ai_sessions SET archived = 1,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?1",
                params![id],
            )?;
            Ok(())
        })
    }

    /// Bring an archived session back to the list.
    pub fn restore_ai_session(&self, id: &str) -> Result<AiSession> {
        self.update_ai_session(id, "archived = ?1", false)
    }

    /// Delete an archived session with its turns, event log and approvals, as
    /// the person asked. Games it started stay, no longer tied to it; the
    /// audit log keeps its rows. A session still listed is refused: archive
    /// comes first, so a delete is never one click from the open list.
    pub fn delete_archived_ai_session(&self, id: &str) -> Result<()> {
        self.write(|tx| {
            let session = read_ai_session(tx, id)?.ok_or_else(|| not_found("AI session", id))?;
            if !session.archived {
                return Err(crate::Refusal::Conflict(
                    "archive the conversation before deleting it".into(),
                )
                .into());
            }
            tx.execute("DELETE FROM ai_turns WHERE session_id = ?1", params![id])?;
            tx.execute(
                "DELETE FROM ai_events WHERE stream_kind = 'session' AND stream_id = ?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM ai_approvals WHERE session_id = ?1",
                params![id],
            )?;
            tx.execute(
                "UPDATE ai_matches SET session_id = NULL WHERE session_id = ?1",
                params![id],
            )?;
            tx.execute("DELETE FROM ai_sessions WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    /// Set a session's own spend ceiling, or clear it.
    pub fn set_ai_session_budget(&self, id: &str, tokens: Option<i64>) -> Result<AiSession> {
        self.update_ai_session(id, "token_budget = ?1", tokens)
    }

    /// Add what a turn spent to the session's running total.
    pub fn add_ai_session_tokens(&self, id: &str, tokens: i64) -> Result<i64> {
        self.write(|tx| {
            tx.execute(
                "UPDATE ai_sessions SET tokens_used = tokens_used + ?1,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?2",
                params![tokens, id],
            )?;
            Ok(tx.query_row(
                "SELECT tokens_used FROM ai_sessions WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?)
        })
    }

    /// Replace a session's permission profile.
    ///
    /// The profile decides what the policy auto-approves, so it is a write a
    /// person makes deliberately, not something a turn can change.
    pub fn set_ai_session_permissions(
        &self,
        id: &str,
        permissions_json: &str,
    ) -> Result<AiSession> {
        self.update_ai_session(id, "permissions_json = ?1", permissions_json)
    }

    pub fn set_ai_session_target(&self, id: &str, board_id: Option<&str>) -> Result<AiSession> {
        self.update_ai_session(id, "target_board_id = ?1", board_id)
    }

    /// Set one column of a session and return the session as it now is.
    fn update_ai_session(
        &self,
        id: &str,
        set: &str,
        value: impl rusqlite::ToSql,
    ) -> Result<AiSession> {
        self.write(|tx| {
            tx.execute(
                &format!("UPDATE ai_sessions SET {set}, updated = {NOW} WHERE id = ?2"),
                params![value, id],
            )?;
            read_ai_session(tx, id)?.ok_or_else(|| not_found("AI session", id).into())
        })
    }

    pub fn append_ai_turn(&self, session_id: &str, input: &AiTurnInput) -> Result<AiTurn> {
        let id = Uuid::new_v4().to_string();
        self.write(|tx| {
            let seq: i64 = tx.query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM ai_turns WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )?;
            tx.execute(
                &format!(
                    "INSERT INTO ai_turns
                     (id, session_id, seq, role, content, reasoning, tool_calls_json,
                      tool_results_json, context_json, context_sha256, spec_version,
                      template_version, tool_schema_version, engine_fingerprint, model_json,
                      tokens_in, tokens_out, latency_ms, error_json, created)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                             ?14, ?15, ?16, ?17, ?18, ?19, {NOW})"
                ),
                params![
                    id,
                    session_id,
                    seq,
                    input.role,
                    input.content,
                    input.reasoning,
                    input.tool_calls_json,
                    input.tool_results_json,
                    input.context_json,
                    input.context_sha256,
                    input.spec_version,
                    input.template_version,
                    input.tool_schema_version,
                    input.engine_fingerprint,
                    input.model_json,
                    input.tokens_in,
                    input.tokens_out,
                    input.latency_ms,
                    input.error_json
                ],
            )?;
            tx.execute(
                "UPDATE ai_sessions SET updated = CAST(strftime('%s','now') AS INTEGER)
                 WHERE id = ?1",
                params![session_id],
            )?;
            Ok(tx.query_row(
                &format!("SELECT {AI_TURN_COLUMNS} FROM ai_turns WHERE id = ?1"),
                params![id],
                ai_turn_row,
            )?)
        })
    }

    pub fn ai_turns(&self, session_id: &str) -> Result<Vec<AiTurn>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {AI_TURN_COLUMNS} FROM ai_turns WHERE session_id = ?1 ORDER BY seq"
        ))?;
        Ok(stmt
            .query_map(params![session_id], ai_turn_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    /// Append one event to a stream's replay log.
    ///
    /// The event id is assigned here, so two writers on the same stream cannot
    /// hand a client two different events with the same id.
    pub fn append_ai_event(
        &self,
        stream_kind: &str,
        stream_id: &str,
        payload_json: &str,
    ) -> Result<AiEventRow> {
        self.write(|tx| {
            let event_id: i64 = tx.query_row(
                "SELECT COALESCE(MAX(event_id), 0) + 1 FROM ai_events
                 WHERE stream_kind = ?1 AND stream_id = ?2",
                params![stream_kind, stream_id],
                |row| row.get(0),
            )?;
            tx.execute(
                &format!(
                    "INSERT INTO ai_events (stream_kind, stream_id, event_id, payload_json, created)
                     VALUES (?1, ?2, ?3, ?4, {NOW})"
                ),
                params![stream_kind, stream_id, event_id, payload_json],
            )?;
            Ok(tx.query_row(
                &format!(
                    "SELECT {AI_EVENT_COLUMNS} FROM ai_events
                     WHERE stream_kind = ?1 AND stream_id = ?2 AND event_id = ?3"
                ),
                params![stream_kind, stream_id, event_id],
                ai_event_row,
            )?)
        })
    }

    /// The next events on a stream after `after`, in order: at most 500, so a
    /// long session does not hold the database for its whole log. Call again
    /// from the last id for more; nothing left is an empty list.
    pub fn ai_events(
        &self,
        stream_kind: &str,
        stream_id: &str,
        after: i64,
    ) -> Result<Vec<AiEventRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {AI_EVENT_COLUMNS} FROM ai_events
             WHERE stream_kind = ?1 AND stream_id = ?2 AND event_id > ?3
             ORDER BY event_id LIMIT 500"
        ))?;
        Ok(stmt
            .query_map(params![stream_kind, stream_id, after], ai_event_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Where the last finished turn on a stream ended, or 0 when none has. A
    /// client with no cursor starts here: it has the finished turns already, and
    /// a turn that is still running is replayed from its first event.
    pub fn last_finished_ai_turn(&self, stream_kind: &str, stream_id: &str) -> Result<i64> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT event_id FROM ai_events
                 WHERE stream_kind = ?1 AND stream_id = ?2
                   AND json_extract(payload_json, '$.type') = 'turn_done'
                 ORDER BY event_id DESC LIMIT 1",
                params![stream_kind, stream_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    /// Append an audit row and return its id.
    ///
    /// Append-only: nothing in this crate updates or deletes an audit row, which
    /// is what makes it worth reading later.
    pub fn append_audit(
        &self,
        actor: &str,
        action: &str,
        target_kind: &str,
        target_id: &str,
        detail_json: &str,
    ) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.write(|tx| {
            tx.execute(
                "INSERT INTO ai_audit (id, at, actor, action, target_kind, target_id, detail_json)
                 VALUES (?1, unixepoch(), ?2, ?3, ?4, ?5, ?6)",
                params![id, actor, action, target_kind, target_id, detail_json],
            )?;
            Ok(id)
        })
    }

    /// The audit log, newest first; rows of the same second newest written first.
    pub fn audit_log(&self, limit: i64) -> Result<Vec<rbc_wire::AuditEntry>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT id, at, actor, action, target_kind, target_id, detail_json
             FROM ai_audit ORDER BY at DESC, rowid DESC LIMIT ?1",
        )?;
        let rows = statement
            .query_map(params![limit.clamp(1, 500)], |row| {
                Ok(rbc_wire::AuditEntry {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    actor: row.get(2)?,
                    action: row.get(3)?,
                    target_kind: row.get(4)?,
                    target_id: row.get(5)?,
                    detail: serde_json::from_str(&row.get::<_, String>(6)?)
                        .unwrap_or(serde_json::Value::Null),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archived_session_is_listed_apart_and_restored_with_its_turns() {
        let db = Db::open_memory().unwrap();
        let kept = db
            .create_ai_session("Kept", "chat", None, None, SessionProfile::default())
            .unwrap();
        let hidden = db
            .create_ai_session("Hidden", "chat", None, None, SessionProfile::default())
            .unwrap();
        let turn = AiTurnInput {
            role: "user".into(),
            content: "still here".into(),
            ..Default::default()
        };
        db.append_ai_turn(&hidden.id, &turn).unwrap();
        db.archive_ai_session(&hidden.id).unwrap();

        let ids = |list: Vec<AiSession>| list.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(
            ids(db.ai_sessions().unwrap()),
            std::slice::from_ref(&kept.id)
        );
        assert_eq!(
            ids(db.archived_ai_sessions().unwrap()),
            std::slice::from_ref(&hidden.id)
        );

        let restored = db.restore_ai_session(&hidden.id).unwrap();
        assert!(!restored.archived);
        assert!(db.archived_ai_sessions().unwrap().is_empty());
        assert_eq!(db.ai_sessions().unwrap().len(), 2);
        assert_eq!(db.ai_turns(&hidden.id).unwrap()[0].content, "still here");

        let missing = db.restore_ai_session("nope").unwrap_err();
        assert!(matches!(
            missing.downcast_ref::<crate::Refusal>(),
            Some(crate::Refusal::NotFound(_))
        ));
    }

    #[test]
    fn deleting_an_archived_session_removes_its_log_and_keeps_its_games() {
        let db = Db::open_memory().unwrap();
        let gone = db
            .create_ai_session("Gone", "chat", None, None, SessionProfile::default())
            .unwrap();
        let other = db
            .create_ai_session("Other", "chat", None, None, SessionProfile::default())
            .unwrap();
        for session in [&gone.id, &other.id] {
            let turn = AiTurnInput {
                role: "assistant".into(),
                content: "an answer".into(),
                ..Default::default()
            };
            db.append_ai_turn(session, &turn).unwrap();
            for _ in 0..1000 {
                db.append_ai_event("session", session, r#"{"type":"content_delta"}"#)
                    .unwrap();
            }
        }
        db.write(|tx| {
            tx.execute(
                "INSERT INTO ai_approvals (id, origin, session_id, target_kind, target_id, action, created)
                 VALUES ('a1', 'assistant', ?1, 'board', 'b1', 'set_notes', 0)",
                params![gone.id],
            )?;
            tx.execute(
                "INSERT INTO ai_matches (id, session_id, created) VALUES ('m1', ?1, 0)",
                params![gone.id],
            )?;
            Ok::<_, anyhow::Error>(())
        })
        .unwrap();
        let count = |sql: &str| -> i64 {
            db.conn()
                .query_row(sql, params![gone.id], |row| row.get(0))
                .unwrap()
        };

        let listed = db.delete_archived_ai_session(&gone.id).unwrap_err();
        assert!(matches!(
            listed.downcast_ref::<crate::Refusal>(),
            Some(crate::Refusal::Conflict(_))
        ));
        assert_eq!(
            count("SELECT COUNT(*) FROM ai_events WHERE stream_id = ?1"),
            1000
        );

        db.archive_ai_session(&gone.id).unwrap();
        db.delete_archived_ai_session(&gone.id).unwrap();
        assert_eq!(
            count("SELECT COUNT(*) FROM ai_events WHERE stream_id = ?1"),
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM ai_turns WHERE session_id = ?1"),
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM ai_approvals WHERE session_id = ?1"),
            0
        );
        assert_eq!(count("SELECT COUNT(*) FROM ai_sessions WHERE id = ?1"), 0);
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM ai_matches WHERE id = 'm1' AND session_id IS NULL AND ?1 <> ''"
            ),
            1,
            "the game it started was deleted"
        );
        assert!(db.archived_ai_sessions().unwrap().is_empty());
        assert_eq!(db.ai_turns(&other.id).unwrap().len(), 1);
        let others: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM ai_events WHERE stream_id = ?1",
                params![other.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(others, 1000);

        let missing = db.delete_archived_ai_session(&gone.id).unwrap_err();
        assert!(matches!(
            missing.downcast_ref::<crate::Refusal>(),
            Some(crate::Refusal::NotFound(_))
        ));
    }

    #[test]
    fn the_audit_log_reads_newest_first_even_within_one_second() {
        let db = Db::open_memory().unwrap();
        for tool in ["play_move", "set_notes", "delete_board"] {
            let detail = serde_json::json!({"tool": tool, "origin": "mcp"}).to_string();
            db.append_audit("approval", "approval.created", "board", "b1", &detail)
                .unwrap();
        }
        let tools = |rows: Vec<rbc_wire::AuditEntry>| {
            rows.into_iter()
                .map(|row| row.detail["tool"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tools(db.audit_log(10).unwrap()),
            ["delete_board", "set_notes", "play_move"]
        );
        assert_eq!(
            tools(db.audit_log(2).unwrap()),
            ["delete_board", "set_notes"]
        );
        let row = &db.audit_log(1).unwrap()[0];
        assert_eq!(
            (
                row.actor.as_str(),
                row.action.as_str(),
                row.target_id.as_str()
            ),
            ("approval", "approval.created", "b1")
        );
    }
}
