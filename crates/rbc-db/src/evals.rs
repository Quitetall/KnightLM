//! Per-game evals and editable PGN tags.

use super::*;
use rusqlite::OptionalExtension;

/// Editable PGN tags. Only the fields present are written.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameTags {
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub round: Option<String>,
    #[serde(default)]
    pub white: Option<String>,
    #[serde(default)]
    pub black: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub white_elo: Option<i32>,
    #[serde(default)]
    pub black_elo: Option<i32>,
    #[serde(default)]
    pub time_control: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalRow {
    pub ply: i64,
    pub depth: u32,
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

impl Db {
    /// Keep a game's review (a report as JSON), replacing an earlier one.
    pub fn save_review(&self, game_id: i64, depth: u32, report_json: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR REPLACE INTO game_reviews (game_id, depth, report_json)
             SELECT id, ?2, ?3 FROM games WHERE id = ?1",
            params![game_id, depth, report_json],
        )?;
        Ok(())
    }

    /// A game's kept review, as JSON.
    pub fn review(&self, game_id: i64) -> Result<Option<String>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT report_json FROM game_reviews WHERE game_id = ?1",
                params![game_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn save_evals(
        &self,
        game_id: i64,
        depth: u32,
        evals: &[(i64, Option<i32>, Option<i32>)],
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM evals WHERE game_id = ?1 AND depth = ?2",
            params![game_id, depth],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO evals (game_id, ply, depth, cp, mate)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (ply, cp, mate) in evals {
                stmt.execute(params![game_id, ply, depth, cp, mate])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn evals(&self, game_id: i64, depth: u32) -> Result<Vec<EvalRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT ply, depth, cp, mate FROM evals
             WHERE game_id = ?1 AND depth = ?2 ORDER BY ply",
        )?;
        let rows = stmt.query_map(params![game_id, depth], |row| {
            Ok(EvalRow {
                ply: row.get(0)?,
                depth: row.get(1)?,
                cp: row.get(2)?,
                mate: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Evals from the most recently written depth for this game.
    pub fn evals_latest(&self, game_id: i64) -> Result<Vec<EvalRow>> {
        let conn = self.conn();
        let depth: Option<u32> = conn
            .query_row(
                "SELECT depth FROM evals WHERE game_id = ?1 ORDER BY rowid DESC LIMIT 1",
                params![game_id],
                |row| row.get(0),
            )
            .ok();
        let Some(depth) = depth else {
            return Ok(Vec::new());
        };
        let mut stmt = conn.prepare(
            "SELECT ply, depth, cp, mate FROM evals
             WHERE game_id = ?1 AND depth = ?2 ORDER BY ply",
        )?;
        let rows = stmt.query_map(params![game_id, depth], |row| {
            Ok(EvalRow {
                ply: row.get(0)?,
                depth: row.get(1)?,
                cp: row.get(2)?,
                mate: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn update_tags(&self, id: i64, tags: &GameTags) -> Result<bool> {
        let mut sets: Vec<&str> = Vec::new();
        let mut args: Vec<Value> = Vec::new();
        macro_rules! text {
            ($field:ident, $col:literal) => {
                if let Some(v) = &tags.$field {
                    sets.push(concat!($col, " = ?"));
                    args.push(Value::Text(v.clone()));
                }
            };
        }
        macro_rules! number {
            ($field:ident, $col:literal) => {
                if let Some(v) = tags.$field {
                    sets.push(concat!($col, " = ?"));
                    args.push(Value::Integer(v as i64));
                }
            };
        }
        text!(event, "event");
        text!(site, "site");
        text!(date, "date");
        text!(round, "round");
        text!(white, "white");
        text!(black, "black");
        text!(result, "result");
        number!(white_elo, "white_elo");
        number!(black_elo, "black_elo");
        text!(time_control, "time_control");
        if sets.is_empty() {
            return Ok(self.get(id)?.is_some());
        }
        args.push(Value::Integer(id));
        let sql = format!("UPDATE games SET {} WHERE id = ?", sets.join(", "));
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let before = game_names(&tx, id)?;
        adjust_opening_index(&tx, id, -1)?;
        let changed = tx.execute(&sql, params_from_iter(args))?;
        adjust_opening_index(&tx, id, 1)?;
        let after = game_names(&tx, id)?;
        refresh_catalogs(&tx, before.into_iter().chain(after))?;
        tx.commit()?;
        Ok(changed > 0)
    }
}
