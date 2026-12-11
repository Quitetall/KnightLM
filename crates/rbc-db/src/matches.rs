//! Matches against or between AI players.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::refusal::not_found;
use crate::{Db, NOW};
use rbc_wire::{AiMatch, MatchConfig};

fn ai_match_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiMatch> {
    Ok(AiMatch {
        id: row.get(0)?,
        session_id: row.get(1)?,
        white: json_column(row, 2)?,
        black: json_column(row, 3)?,
        config: json_column(row, 4)?,
        state_json: row.get(5)?,
        pgn: row.get(6)?,
        result_json: row.get(7)?,
        termination: row.get(8)?,
        created: row.get(9)?,
        ended: row.get(10)?,
    })
}

/// A column of JSON, read as `T`. One this build cannot read is none, as on
/// the wire: one old row must not fail the whole match list.
fn json_column<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<Option<T>> {
    Ok(serde_json::from_str(&row.get::<_, String>(column)?).ok())
}

/// A match's seats and config as their columns hold them. The seats are
/// taken from the config, so a row's seats cannot disagree with it.
fn stored_config(config: &MatchConfig) -> Result<[String; 3]> {
    Ok([
        serde_json::to_string(&config.white)?,
        serde_json::to_string(&config.black)?,
        serde_json::to_string(config)?,
    ])
}

const AI_MATCH_COLUMNS: &str = "id, session_id, white_json, black_json, config_json, state_json, \
    pgn, result_json, termination, created, ended";

fn read_ai_match(conn: &Connection, id: &str) -> Result<Option<AiMatch>> {
    Ok(conn
        .query_row(
            &format!("SELECT {AI_MATCH_COLUMNS} FROM ai_matches WHERE id = ?1"),
            params![id],
            ai_match_row,
        )
        .optional()?)
}

/// Write a match's progress, if it still holds `read_state` (when one is given).
/// Returns how many rows changed.
#[allow(clippy::too_many_arguments)]
fn update_ai_match(
    conn: &Connection,
    id: &str,
    read_state: Option<&str>,
    state_json: &str,
    pgn: &str,
    result_json: Option<&str>,
    termination: Option<&str>,
    ended: bool,
) -> rusqlite::Result<usize> {
    conn.execute(
        &format!(
            "UPDATE ai_matches SET state_json = ?1, pgn = ?2, result_json = ?3,
             termination = ?4,
             ended = CASE WHEN ?5 THEN COALESCE(ended, {NOW}) ELSE NULL END
             WHERE id = ?6 AND (?7 IS NULL OR state_json = ?7)"
        ),
        params![
            state_json,
            pgn,
            result_json,
            termination,
            ended,
            id,
            read_state
        ],
    )
}

impl Db {
    pub fn create_ai_match(
        &self,
        session_id: Option<&str>,
        config: &MatchConfig,
        state_json: &str,
        pgn: &str,
    ) -> Result<AiMatch> {
        let id = Uuid::new_v4().to_string();
        let [white_json, black_json, config_json] = stored_config(config)?;
        self.write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO ai_matches
                     (id, session_id, white_json, black_json, config_json, state_json, pgn, created)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, {NOW})"
                ),
                params![
                    id,
                    session_id,
                    white_json,
                    black_json,
                    config_json,
                    state_json,
                    pgn
                ],
            )?;
            read_ai_match(tx, &id)?.context("AI match just inserted")
        })
    }

    /// Store an initialized match for a tournament board. The stable ID makes
    /// retries safe even if a request stops after creating only part of a batch.
    pub fn ensure_tournament_match(
        &self,
        id: &str,
        config: &MatchConfig,
        state_json: &str,
        pgn: &str,
    ) -> Result<bool> {
        let [white_json, black_json, config_json] = stored_config(config)?;
        self.write(|tx| {
            let inserted = tx.execute(
                &format!(
                    "INSERT INTO ai_matches
                     (id, white_json, black_json, config_json, state_json, pgn, created)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, {NOW}) ON CONFLICT(id) DO NOTHING"
                ),
                params![id, white_json, black_json, config_json, state_json, pgn],
            )?;
            Ok(inserted != 0)
        })
    }

    /// Recent matches, newest first. A match list is what the Play tab shows,
    /// so it comes from the database rather than from whatever this browser
    /// happens to remember.
    pub fn ai_matches(&self, limit: i64) -> Result<Vec<AiMatch>> {
        let conn = self.conn();
        let mut statement = conn.prepare(&format!(
            "SELECT {AI_MATCH_COLUMNS} FROM ai_matches ORDER BY created DESC LIMIT ?1"
        ))?;
        let rows = statement
            .query_map(params![limit.clamp(1, 200)], ai_match_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn ai_match(&self, id: &str) -> Result<Option<AiMatch>> {
        read_ai_match(&self.conn(), id)
    }

    pub fn save_ai_match(
        &self,
        id: &str,
        state_json: &str,
        pgn: &str,
        result_json: Option<&str>,
        termination: Option<&str>,
        ended: bool,
    ) -> Result<AiMatch> {
        self.write(|tx| {
            update_ai_match(
                tx,
                id,
                None,
                state_json,
                pgn,
                result_json,
                termination,
                ended,
            )?;
            read_ai_match(tx, id)?.ok_or_else(|| not_found("AI match", id).into())
        })
    }

    /// Save a match only if it still holds `read_state`, the state this
    /// change was computed from. A handler that awaits an engine or a model
    /// between reading and saving would otherwise overwrite whatever happened
    /// meanwhile (a resignation, a takeback, the same move from another tab).
    /// Returns false, writing nothing, when the match has changed.
    #[allow(clippy::too_many_arguments)]
    pub fn save_ai_match_if(
        &self,
        id: &str,
        read_state: &str,
        state_json: &str,
        pgn: &str,
        result_json: Option<&str>,
        termination: Option<&str>,
        ended: bool,
    ) -> Result<bool> {
        self.write(|tx| {
            let changed = update_ai_match(
                tx,
                id,
                Some(read_state),
                state_json,
                pgn,
                result_json,
                termination,
                ended,
            )?;
            Ok(changed == 1)
        })
    }
}
