//! Puzzle trainer.

use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use shakmaty::{CastlingMode, Chess, Position, fen::Fen, san::SanPlus, uci::UciMove};
use std::collections::BTreeMap;

use crate::{Db, Refusal};

// ---------------------------------------------------------------------------
// Puzzles (Lichess puzzle CSV, CC0)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: String,
    pub moves_san: String,
    pub rating: i32,
    pub rating_deviation: i32,
    pub popularity: i32,
    pub nb_plays: i32,
    pub themes: Option<String>,
    pub game_url: Option<String>,
    pub opening_tags: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PuzzleAttempt {
    pub id: i64,
    pub puzzle_id: String,
    pub solved: bool,
    pub rating_before: i32,
    pub rating_after: i32,
    pub at: String,
}

/// Fills an empty puzzle table with the bundled sample, before the connection
/// is shared. It reads first: opening a database that has its puzzles takes no
/// write lock, so it does not wait while another process (an import) writes.
pub(crate) fn seed_puzzles(conn: &mut Connection) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM puzzles", [], |row| row.get(0))?;
    if count == 0 {
        let tx = conn.transaction()?;
        insert_puzzles(&tx, include_str!("../assets/puzzles_sample.csv"))?;
        tx.commit()?;
    }
    Ok(())
}

impl Db {
    /// Import a Lichess puzzle CSV (`PuzzleId,FEN,Moves,Rating,...`).
    ///
    /// One transaction for the whole file: row by row, every insert is its own
    /// commit and disk sync, which makes a full Lichess export (millions of
    /// rows) take hours. Short rows are skipped; an SQL error rolls the whole
    /// import back.
    pub fn import_puzzles_csv(&self, csv: &str) -> Result<usize> {
        self.write(|tx| insert_puzzles(tx, csv))
    }

    /// A puzzle, nearest to `rating` when given, filtered by theme when given.
    pub fn next_puzzle(&self, rating: Option<i32>, theme: Option<&str>) -> Result<Option<Puzzle>> {
        let conn = self.conn();
        let mut sql = String::from(
            "SELECT id, fen, moves, rating, rating_deviation, popularity, nb_plays,
                    themes, game_url, opening_tags
             FROM puzzles WHERE 1=1",
        );
        let mut args: Vec<Value> = Vec::new();
        if let Some(theme) = theme.filter(|t| !t.trim().is_empty()) {
            sql.push_str(" AND (' ' || COALESCE(themes, '') || ' ') LIKE ?");
            args.push(Value::Text(format!("% {} %", theme.trim())));
        }
        if let Some(r) = rating {
            sql.push_str(" ORDER BY ABS(rating - ?) LIMIT 1");
            args.push(Value::Integer(r as i64));
        } else {
            sql.push_str(" ORDER BY RANDOM() LIMIT 1");
        }
        let mut stmt = conn.prepare(&sql)?;
        Ok(stmt
            .query_row(params_from_iter(args), row_to_puzzle)
            .optional()?)
    }

    /// Every theme in the puzzle set, most common first.
    pub fn puzzle_themes(&self) -> Result<Vec<(String, i64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT themes FROM puzzles WHERE themes IS NOT NULL")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for row in rows {
            for theme in row?.split_whitespace() {
                *counts.entry(theme.to_owned()).or_default() += 1;
            }
        }
        let mut out: Vec<(String, i64)> = counts.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(out)
    }

    /// Record a puzzle result and update the local rating with a standard Elo
    /// step (K = 32, clamped to 400..3000). Returns (before, after).
    ///
    /// The read and the write happen under one lock, so two attempts at once
    /// cannot both start from the same rating.
    pub fn record_puzzle_attempt(&self, puzzle_id: &str, solved: bool) -> Result<(i32, i32)> {
        self.write(|tx| {
            let puzzle_rating: i32 = tx
                .query_row(
                    "SELECT rating FROM puzzles WHERE id = ?1",
                    params![puzzle_id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| Refusal::NotFound(format!("puzzle {puzzle_id} not found")))?;
            let before: i32 = tx
                .query_row(
                    "SELECT value FROM settings WHERE key = 'puzzle_rating'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .and_then(|v| v.parse().ok())
                .unwrap_or(1500);
            // An imported rating is whatever number the CSV held.
            let after = elo_step(before, puzzle_rating.clamp(100, 3500), solved);
            tx.execute(
                "INSERT INTO puzzle_attempts (puzzle_id, solved, rating_before, rating_after)
             VALUES (?1, ?2, ?3, ?4)",
                params![puzzle_id, solved, before, after],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('puzzle_rating', ?1)",
                params![after.to_string()],
            )?;
            Ok((before, after))
        })
    }

    /// Recent puzzle attempts, newest first.
    pub fn puzzle_attempts(&self, limit: u32) -> Result<Vec<PuzzleAttempt>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, puzzle_id, solved, rating_before, rating_after, at
             FROM puzzle_attempts ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |row| {
            Ok(PuzzleAttempt {
                id: row.get(0)?,
                puzzle_id: row.get(1)?,
                solved: row.get::<_, i64>(2)? != 0,
                rating_before: row.get(3)?,
                rating_after: row.get(4)?,
                at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

fn insert_puzzles(tx: &Connection, csv: &str) -> Result<usize> {
    let mut imported = 0usize;
    // Accept both the Lichess CSV with its header and a headerless paste.
    let mut lines = csv.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next().unwrap_or_default();
    let body: Vec<&str> = if first.starts_with("PuzzleId") {
        lines.collect()
    } else {
        std::iter::once(first).chain(lines).collect()
    };
    for line in body {
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 7 {
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO puzzles
             (id, fen, moves, rating, rating_deviation, popularity, nb_plays,
              themes, game_url, opening_tags)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                cols[0],
                cols[1],
                cols[2],
                cols[3].parse::<i32>().unwrap_or(0),
                cols[4].parse::<i32>().unwrap_or(0),
                cols[5].parse::<i32>().unwrap_or(0),
                cols[6].parse::<i32>().unwrap_or(0),
                cols.get(7).map(|s| s.to_string()),
                cols.get(8).map(|s| s.to_string()),
                cols.get(9).map(|s| s.to_string()),
            ],
        )?;
        imported += tx.changes() as usize;
    }
    Ok(imported)
}

pub(crate) fn row_to_puzzle(row: &rusqlite::Row<'_>) -> rusqlite::Result<Puzzle> {
    let fen: String = row.get(1)?;
    let moves: String = row.get(2)?;
    let moves_san = moves_to_san(&fen, &moves);
    Ok(Puzzle {
        id: row.get(0)?,
        fen,
        moves,
        moves_san,
        rating: row.get(3)?,
        rating_deviation: row.get(4)?,
        popularity: row.get(5)?,
        nb_plays: row.get(6)?,
        themes: row.get(7)?,
        game_url: row.get(8)?,
        opening_tags: row.get(9)?,
    })
}

pub(crate) fn moves_to_san(fen: &str, moves: &str) -> String {
    let Ok(mut pos) = Fen::from_ascii(fen.as_bytes()).and_then(|f| {
        f.into_position::<Chess>(CastlingMode::Standard)
            .map_err(|_| shakmaty::fen::ParseFenError::InvalidBoard)
    }) else {
        return moves.to_owned();
    };
    let mut out = Vec::new();
    for token in moves.split_whitespace() {
        let Ok(uci) = UciMove::from_ascii(token.as_bytes()) else {
            continue;
        };
        let Ok(mv) = uci.to_move(&pos) else { continue };
        out.push(SanPlus::from_move(pos.clone(), mv).to_string());
        if let Ok(next) = pos.clone().play(mv) {
            pos = next;
        }
    }
    out.join(" ")
}

/// One Elo step (K = 32) against `opponent`, kept within 400..3000. Done in
/// floating point from i32 inputs, so no rating can overflow it.
fn elo_step(before: i32, opponent: i32, solved: bool) -> i32 {
    let expected = 1.0 / (1.0 + 10f64.powf((f64::from(opponent) - f64::from(before)) / 400.0));
    let score = if solved { 1.0 } else { 0.0 };
    ((f64::from(before) + 32.0 * (score - expected)).round() as i32).clamp(400, 3000)
}
