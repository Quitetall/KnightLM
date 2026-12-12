//! Storage for tournaments: the state a restart resumes from, and a standings
//! projection a leaderboard can read without replaying anything.
//!
//! The state itself is JSON, the same way a match stores its snapshot: the
//! schedule is a domain object and the database's job is to keep it whole.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Db;
use crate::rating::{LedgerRow, PeriodOpening, RatedGame, close_period_in};
pub use rbc_wire::StandingRow;

/// A stored tournament.
#[derive(Debug, Clone, PartialEq)]
pub struct TournamentRow {
    pub id: String,
    pub name: String,
    pub format: String,
    pub status: String,
    pub state_json: String,
}

const TOURNAMENT_COLUMNS: &str = "id, name, format, status, state_json";

fn tournament_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TournamentRow> {
    Ok(TournamentRow {
        id: row.get(0)?,
        name: row.get(1)?,
        format: row.get(2)?,
        status: row.get(3)?,
        state_json: row.get(4)?,
    })
}

fn save_tournament_in(
    tx: &Connection,
    row: &TournamentRow,
    standings: &[StandingRow],
) -> Result<()> {
    tx.execute(
        "INSERT INTO tournaments (id, name, format, status, state_json, created, updated)
         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch(), unixepoch())
         ON CONFLICT(id) DO UPDATE SET
             name = excluded.name,
             format = excluded.format,
             status = excluded.status,
             state_json = excluded.state_json,
             updated = excluded.updated",
        params![row.id, row.name, row.format, row.status, row.state_json],
    )?;
    tx.execute(
        "DELETE FROM tournament_standings WHERE tournament_id = ?1",
        params![row.id],
    )?;
    for standing in standings {
        tx.execute(
            "INSERT INTO tournament_standings
             (tournament_id, competitor, points, played, wins, buchholz, sonneborn_berger, calculated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, unixepoch())",
            params![
                row.id,
                standing.competitor,
                standing.points,
                standing.played,
                standing.wins,
                standing.buchholz,
                standing.sonneborn_berger
            ],
        )?;
    }
    Ok(())
}

impl Db {
    /// Create or replace a tournament's stored state and the standings
    /// projected from it, together.
    pub fn save_tournament(&self, row: &TournamentRow, standings: &[StandingRow]) -> Result<()> {
        self.write(|tx| save_tournament_in(tx, row, standings))
    }

    /// Save a tournament whose round just closed and close the rating period
    /// that round makes (see `Db::close_rating_period`), in one transaction: a
    /// round is never kept without its ratings, or rated twice.
    pub fn save_tournament_with_period(
        &self,
        row: &TournamentRow,
        standings: &[StandingRow],
        games: impl FnOnce(i64) -> Vec<RatedGame>,
        rate: impl FnOnce(&PeriodOpening) -> Result<Vec<LedgerRow>>,
    ) -> Result<Vec<LedgerRow>> {
        self.write(|tx| {
            save_tournament_in(tx, row, standings)?;
            close_period_in(tx, games, rate)
        })
    }

    /// The matches whose ids start with `prefix`, with how each ended: a
    /// tournament's games, which are named after it.
    pub fn match_endings(&self, prefix: &str) -> Result<Vec<(String, Option<String>)>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT id, termination FROM ai_matches WHERE substr(id, 1, length(?1)) = ?1",
        )?;
        let rows = statement
            .query_map(params![prefix], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Load one tournament, or `None` if it is not there.
    pub fn tournament(&self, id: &str) -> Result<Option<TournamentRow>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                &format!("SELECT {TOURNAMENT_COLUMNS} FROM tournaments WHERE id = ?1"),
                params![id],
                tournament_row,
            )
            .optional()?)
    }

    /// Every tournament, newest first.
    pub fn tournaments(&self) -> Result<Vec<TournamentRow>> {
        let conn = self.conn();
        let mut statement = conn.prepare(&format!(
            "SELECT {TOURNAMENT_COLUMNS} FROM tournaments ORDER BY created DESC"
        ))?;
        let rows = statement
            .query_map([], tournament_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The standings as last projected, best first.
    pub fn standings_of(&self, tournament_id: &str) -> Result<Vec<StandingRow>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT competitor, points, played, wins, buchholz, sonneborn_berger
             FROM tournament_standings WHERE tournament_id = ?1
             ORDER BY points DESC, buchholz DESC, sonneborn_berger DESC, wins DESC, competitor",
        )?;
        let rows = statement
            .query_map(params![tournament_id], |row| {
                Ok(StandingRow {
                    competitor: row.get(0)?,
                    points: row.get(1)?,
                    played: row.get(2)?,
                    wins: row.get(3)?,
                    buchholz: row.get(4)?,
                    sonneborn_berger: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// Usage per model, aggregated from the session log.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    pub model: String,
    pub turns: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub errors: i64,
    pub average_latency_ms: f64,
    pub duration_ms: i64,
}

/// How often a model's moves were legal first time, per match.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptsRow {
    pub model: String,
    pub plies: i64,
    pub clean_plies: i64,
}

impl Db {
    /// Usage per model, from the turns the session log already holds.
    pub fn ai_usage_by_model(&self) -> Result<Vec<UsageRow>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT
                 COALESCE(json_extract(model_json, '$.model'), '') AS model,
                 COUNT(*) AS turns,
                 SUM(tokens_in) AS tokens_in,
                 SUM(tokens_out) AS tokens_out,
                 SUM(CASE WHEN error_json IS NOT NULL AND error_json != '' THEN 1 ELSE 0 END) AS errors,
                 AVG(latency_ms) AS latency,
                 SUM(latency_ms) AS duration
             FROM ai_turns
             WHERE role = 'assistant'
             GROUP BY model
             ORDER BY turns DESC",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(UsageRow {
                    model: row.get(0)?,
                    turns: row.get(1)?,
                    tokens_in: row.get(2)?,
                    tokens_out: row.get(3)?,
                    errors: row.get(4)?,
                    average_latency_ms: row.get(5)?,
                    duration_ms: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Plies played per model seat in every stored match, and how many needed
    /// only one attempt. A ply with no attempts was a person's or replayed.
    pub fn ai_match_attempts(&self) -> Result<Vec<AttemptsRow>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT model, COUNT(*), SUM(attempts = 1) FROM (
                 SELECT CASE json_extract(mv.value, '$.color')
                            WHEN 'white' THEN seat.white ELSE seat.black END AS model,
                        json_extract(mv.value, '$.attempts') AS attempts
                 FROM (SELECT
                           CASE WHEN json_valid(white_json)
                                THEN json_extract(white_json, '$.model') END AS white,
                           CASE WHEN json_valid(black_json)
                                THEN json_extract(black_json, '$.model') END AS black,
                           CASE WHEN json_valid(state_json) THEN state_json ELSE '{}' END AS state
                       FROM ai_matches) AS seat,
                      json_each(seat.state, '$.moves') AS mv
             )
             WHERE attempts > 0 AND model IS NOT NULL AND model != ''
             GROUP BY model
             ORDER BY model",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(AttemptsRow {
                    model: row.get(0)?,
                    plies: row.get(1)?,
                    clean_plies: row.get(2)?,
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
    fn attempts_cover_every_stored_match() {
        let db = Db::open_memory().unwrap();
        let conn = db.connection_for_test();
        let insert = |id: &str, created: i64, moves: &str| {
            conn.execute(
                "INSERT INTO ai_matches (id, white_json, black_json, state_json, created)
                 VALUES (?1, '{\"model\":\"Quartz\"}', '{\"model\":\"Zinc\"}', ?2, ?3)",
                params![id, format!("{{\"moves\":{moves}}}"), created],
            )
            .unwrap();
        };
        // The oldest match, then more than the 200 the board once read.
        insert(
            "old",
            1,
            r#"[{"color":"white","attempts":2},{"color":"black","attempts":1}]"#,
        );
        for n in 0..201 {
            insert(
                &format!("new-{n}"),
                2 + n,
                r#"[{"color":"white","attempts":1}]"#,
            );
        }
        insert("person", 300, r#"[{"color":"white","attempts":0}]"#);
        conn.execute(
            "INSERT INTO ai_matches (id, white_json, black_json, state_json, created)
             VALUES ('broken', 'not json', '{}', 'not json', 301)",
            [],
        )
        .unwrap();
        drop(conn);
        let rows = db.ai_match_attempts().unwrap();
        assert_eq!(
            rows,
            [
                AttemptsRow {
                    model: "Quartz".into(),
                    plies: 202,
                    clean_plies: 201
                },
                AttemptsRow {
                    model: "Zinc".into(),
                    plies: 1,
                    clean_plies: 1
                },
            ]
        );
    }
}
