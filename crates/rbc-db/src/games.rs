//! Stored games: listing and filtering, one game, a player's record, deletion.

use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::Db;
use crate::catalogs::{game_names, refresh_catalogs};
use crate::explorer::adjust_opening_index;
use rbc_wire::{Game, GameQuery, QueryResponse};

/// A player's results over all their stored games.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct PlayerRecord {
    pub games: i64,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    /// Games with neither a winner nor a draw: `*`, or any other result text.
    pub unfinished: i64,
}

impl Db {
    pub fn query(&self, q: &GameQuery) -> Result<QueryResponse> {
        let mut filters: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();
        if let Some(v) = &q.white {
            filters.push("white = ?".into());
            args.push(Value::Text(v.clone()));
        }
        if let Some(v) = &q.black {
            filters.push("black = ?".into());
            args.push(Value::Text(v.clone()));
        }
        if let Some(v) = &q.result {
            filters.push("result = ?".into());
            args.push(Value::Text(v.clone()));
        }
        if let Some(v) = &q.event {
            filters.push("event = ?".into());
            args.push(Value::Text(v.clone()));
        }
        if let Some(v) = &q.player {
            filters.push("(white = ? OR black = ?)".into());
            args.push(Value::Text(v.clone()));
            args.push(Value::Text(v.clone()));
        }
        if let Some(v) = q.collection_id {
            filters.push(
                "id IN (SELECT game_id FROM collection_games WHERE collection_id = ?)".into(),
            );
            args.push(Value::Integer(v));
        }
        if let Some(from) = q.date_from.as_ref().filter(|d| !d.trim().is_empty()) {
            filters.push("date >= ?".into());
            args.push(Value::Text(from.trim().replace('-', ".")));
        }
        if let Some(to) = q.date_to.as_ref().filter(|d| !d.trim().is_empty()) {
            filters.push("date <= ?".into());
            args.push(Value::Text(to.trim().replace('-', ".")));
        }
        // Both bounds in one predicate, per side. Two separate OR groups (a
        // `>=` group and a `<=` group) each spanning two columns defeat SQLite's
        // OR optimisation and fall back to a table scan - measured at 301 ms
        // against a 150k-game database. One range per column lets it use
        // idx_games_white_elo and idx_games_black_elo.
        if q.elo_min.is_some() || q.elo_max.is_some() {
            let low = q.elo_min.unwrap_or(i32::MIN) as i64;
            let high = q.elo_max.unwrap_or(i32::MAX) as i64;
            filters.push("((white_elo BETWEEN ? AND ?) OR (black_elo BETWEEN ? AND ?))".into());
            for _ in 0..2 {
                args.push(Value::Integer(low));
                args.push(Value::Integer(high));
            }
        }
        // Standard is nearly every game. Counting them is quickest through
        // idx_games_variant, but a page must walk its sort order and stop after
        // a page; given the index, SQLite would fetch and sort them all instead.
        // The page's copy hides the index from it (unary +).
        let mut standard = false;
        if let Some(variant) = q.variant.as_deref().filter(|v| !v.trim().is_empty()) {
            if variant == "standard" {
                standard = true;
            } else {
                filters.push("variant = ?".into());
                args.push(Value::Text(variant.to_owned()));
            }
        }
        let where_sql = |standard_filter: &str| {
            let all: Vec<&str> = filters
                .iter()
                .map(String::as_str)
                .chain(standard.then_some(standard_filter))
                .collect();
            if all.is_empty() {
                String::new()
            } else {
                format!("WHERE {}", all.join(" AND "))
            }
        };
        let mut reader = self.read();
        // The total and the page from one snapshot, so a write committed between
        // them cannot leave a page that disagrees with its total. A savepoint,
        // not BEGIN, because the writer may be inside a bulk load.
        let conn = reader.savepoint()?;
        let total: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM games {}",
                where_sql("(variant IS NULL OR variant = '' OR variant = 'standard')")
            ),
            params_from_iter(args.clone()),
            |row| row.get(0),
        )?;
        let order = match q.sort.as_deref() {
            Some("oldest") => "id ASC",
            Some("date") => "date DESC, id DESC",
            Some("white") => "white ASC, id DESC",
            Some("black") => "black ASC, id DESC",
            Some("length") => "ply_count DESC, id DESC",
            _ => "id DESC",
        };
        let limit = q.limit.unwrap_or(50).min(500) as i64;
        let offset = q.offset.unwrap_or(0) as i64;
        let sql = format!(
            "SELECT {GAME_COLUMNS}, NULL
             FROM games {} ORDER BY {order} LIMIT ? OFFSET ?",
            where_sql("(+variant IS NULL OR +variant IN ('', 'standard'))")
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut bound = args;
        bound.push(Value::Integer(limit));
        bound.push(Value::Integer(offset));
        let games = stmt
            .query_map(params_from_iter(bound.clone()), row_to_game)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(QueryResponse { games, total })
    }

    pub fn get(&self, id: i64) -> Result<Option<Game>> {
        let conn = self.read();
        get_game(&conn, id)
    }

    /// The record over every game played under any of `names`, counted in SQL (a
    /// listing is capped, a record must not be). A game between two of the names
    /// is nobody's win or loss and is left out; that comparison ignores case.
    pub fn player_record(&self, names: &[String]) -> Result<PlayerRecord> {
        if names.is_empty() {
            return Ok(PlayerRecord::default());
        }
        let marks = vec!["?"; names.len()].join(",");
        let conn = self.read();
        Ok(conn.query_row(
            &format!(
                "SELECT COUNT(*),
                        COALESCE(SUM(as_white), 0),
                        COALESCE(SUM((as_white AND result = '1-0') OR (as_black AND result = '0-1')), 0),
                        COALESCE(SUM(result = '1/2-1/2'), 0),
                        COALESCE(SUM((as_white AND result = '0-1') OR (as_black AND result = '1-0')), 0)
                 FROM (SELECT result,
                              white COLLATE NOCASE IN ({marks}) AS as_white,
                              black COLLATE NOCASE IN ({marks}) AS as_black
                       FROM games WHERE white IN ({marks}) OR black IN ({marks}))
                 WHERE as_white <> as_black"
            ),
            params_from_iter(std::iter::repeat_n(names, 4).flatten()),
            |row| {
                let games: i64 = row.get(0)?;
                let as_white: i64 = row.get(1)?;
                let wins: i64 = row.get(2)?;
                let draws: i64 = row.get(3)?;
                let losses: i64 = row.get(4)?;
                Ok(PlayerRecord {
                    games,
                    as_white,
                    as_black: games - as_white,
                    wins,
                    draws,
                    losses,
                    unfinished: games - wins - draws - losses,
                })
            },
        )?)
    }

    pub fn count(&self) -> Result<i64> {
        let conn = self.read();
        Ok(conn.query_row("SELECT COUNT(*) FROM games", [], |row| row.get(0))?)
    }

    pub fn delete_game(&self, id: i64) -> Result<bool> {
        self.write(|tx| {
            let names = game_names(tx, id)?;
            adjust_opening_index(tx, id, -1)?;
            for table in [
                "positions",
                "annotations",
                "evals",
                "game_reviews",
                "collection_games",
            ] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE game_id = ?1"),
                    params![id],
                )?;
            }
            let removed = tx.execute("DELETE FROM games WHERE id = ?1", params![id])?;
            refresh_catalogs(tx, names)?;
            Ok(removed > 0)
        })
    }
}

/// What [`row_to_game`] reads, in its order. The query that feeds it lists these
/// and then the movetext, or NULL where a listing leaves it out.
pub(crate) const GAME_COLUMNS: &str = "id, event, site, date, round, white, white_elo, black, black_elo, \
     result, fen, moves, ply_count, time_control, other, variant, added_at";

pub(crate) fn row_to_game(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
    let other_json: Option<String> = row.get(14)?;
    let other = other_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<BTreeMap<String, String>>(s).ok());
    Ok(Game {
        id: row.get(0)?,
        event: row.get(1)?,
        site: row.get(2)?,
        date: row.get(3)?,
        round: row.get(4)?,
        white: row.get(5)?,
        white_elo: row.get(6)?,
        black: row.get(7)?,
        black_elo: row.get(8)?,
        result: row.get(9)?,
        fen: row.get(10)?,
        moves: row.get(11)?,
        ply_count: row.get(12)?,
        time_control: row.get(13)?,
        other,
        variant: row.get(15)?,
        added_at: row.get(16)?,
        movetext: row.get(17)?,
    })
}

pub(crate) fn get_game(conn: &Connection, id: i64) -> Result<Option<Game>> {
    Ok(conn
        .query_row(
            &format!("SELECT {GAME_COLUMNS}, movetext FROM games WHERE id = ?1"),
            params![id],
            row_to_game,
        )
        .optional()?)
}
