//! Opening book and opening explorer.

use anyhow::Result;
use knightlm_core::state::{START_FEN, parse_chess};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::{Position, san::SanPlus, uci::UciMove};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::Db;
use crate::positions::{normalize_key, parse_position, position_key};

// ---------------------------------------------------------------------------
// Openings (CC0 Lichess chess-openings)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opening {
    pub eco: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Continuation {
    pub uci: String,
    pub san: String,
    pub games: i64,
    pub white: i64,
    pub draw: i64,
    pub black: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Explorer {
    pub eco: Option<String>,
    pub name: Option<String>,
    pub continuations: Vec<Continuation>,
}

/// How many plies of every game `opening_moves` covers.
const OPENING_INDEX_PLIES: i64 = 12;

/// Count every game's openings into `opening_moves`, from nothing.
pub(crate) fn build_opening_index(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM opening_moves", [])?;
    count_openings(conn, 1, "")
}

/// Keep `opening_moves`, where it has been built, in step with one game: 1 once
/// the game's rows are written, -1 before they change or go.
pub(crate) fn adjust_opening_index(conn: &Connection, game_id: i64, sign: i64) -> Result<()> {
    let built: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM opening_moves)", [], |row| {
        row.get(0)
    })?;
    if built {
        count_openings(conn, sign, &format!("AND p1.game_id = {game_id}"))?;
    }
    Ok(())
}

fn count_openings(conn: &Connection, sign: i64, which_games: &str) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO opening_moves (key, uci, games, white, draw, black)
             SELECT p1.key, p2.uci, SUM(?1), SUM(?1 * (g.result = '1-0')),
                    SUM(?1 * (g.result = '1/2-1/2')), SUM(?1 * (g.result = '0-1'))
             FROM positions p1
             JOIN positions p2 ON p2.game_id = p1.game_id AND p2.ply = p1.ply + 1
             JOIN games g ON g.id = p1.game_id
             WHERE p1.ply < {OPENING_INDEX_PLIES} AND p2.uci IS NOT NULL {which_games}
             GROUP BY p1.key, p2.uci
             ON CONFLICT (key, uci) DO UPDATE SET
                 games = games + excluded.games,
                 white = white + excluded.white,
                 draw = draw + excluded.draw,
                 black = black + excluded.black"
        ),
        params![sign],
    )?;
    Ok(())
}

static OPENINGS: OnceLock<BTreeMap<String, Opening>> = OnceLock::new();

pub(crate) fn opening_book() -> &'static BTreeMap<String, Opening> {
    OPENINGS.get_or_init(|| {
        let mut map = BTreeMap::new();
        let sources = [
            include_str!("../assets/openings/a.tsv"),
            include_str!("../assets/openings/b.tsv"),
            include_str!("../assets/openings/c.tsv"),
            include_str!("../assets/openings/d.tsv"),
            include_str!("../assets/openings/e.tsv"),
        ];
        for src in sources {
            for line in src.lines().skip(1) {
                let mut parts = line.splitn(3, '\t');
                let (Some(eco), Some(name), Some(pgn)) = (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                if let Ok(key) = key_for_pgn(pgn) {
                    map.entry(key).or_insert_with(|| Opening {
                        eco: eco.to_owned(),
                        name: name.to_owned(),
                    });
                }
            }
        }
        map
    })
}

pub(crate) fn key_for_pgn(pgn: &str) -> Result<String> {
    let game = knightlm_notation::pgn::parse(pgn)?;
    let (mut pos, _) = parse_chess(START_FEN)?;
    for node in &game.movetext {
        let mv = SanPlus::from_ascii(node.san.as_bytes())?
            .san
            .to_move(&pos)?;
        pos = pos.play(mv)?;
    }
    Ok(position_key(&pos))
}

/// The named opening for a position, if the CC0 table knows it.
pub fn classify_opening(fen: &str) -> Option<Opening> {
    let key = normalize_key(fen).ok()?;
    opening_book().get(&key).cloned()
}

impl Db {
    /// Aggregate the first plies into `opening_moves` so the explorer answers
    /// from a small table instead of scanning positions on every request.
    /// Later writes keep it in step. Returns the number of continuations.
    pub fn build_opening_index(&self) -> Result<usize> {
        self.write(|tx| {
            build_opening_index(tx)?;
            let count: i64 =
                tx.query_row("SELECT COUNT(*) FROM opening_moves", [], |row| row.get(0))?;
            Ok(count as usize)
        })
    }

    /// Opening name plus the most common continuations in this database.
    pub fn explore(&self, fen: &str) -> Result<Explorer> {
        let pos = parse_position(fen)?;
        let key = position_key(&pos);
        let opening = opening_book().get(&key).cloned();
        let conn = self.conn();
        // The index stops at its last ply, so a position it does not hold may
        // still have been played: count those from the games that reach it.
        let indexed: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM opening_moves WHERE key = ?1 AND games > 0)",
            params![key],
            |row| row.get(0),
        )?;
        let sql = if indexed {
            "SELECT uci, games, white, draw, black FROM opening_moves
             WHERE key = ?1 AND games > 0 ORDER BY games DESC LIMIT 12"
        } else {
            "SELECT p2.uci,
                    COUNT(*),
                    SUM(CASE WHEN g.result = '1-0' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN g.result = '1/2-1/2' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN g.result = '0-1' THEN 1 ELSE 0 END)
             FROM positions p1
             JOIN positions p2 ON p2.game_id = p1.game_id AND p2.ply = p1.ply + 1
             JOIN games g ON g.id = p1.game_id
             WHERE p1.key = ?1 AND p2.uci IS NOT NULL
             GROUP BY p2.uci
             ORDER BY COUNT(*) DESC
             LIMIT 12"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params![key], |row| {
            let uci: String = row.get(0)?;
            let san = UciMove::from_ascii(uci.as_bytes())
                .ok()
                .and_then(|u| u.to_move(&pos).ok())
                .map(|m| SanPlus::from_move(pos.clone(), m).to_string())
                .unwrap_or_else(|| uci.clone());
            Ok(Continuation {
                uci,
                san,
                games: row.get(1)?,
                white: row.get(2)?,
                draw: row.get(3)?,
                black: row.get(4)?,
            })
        })?;
        Ok(Explorer {
            eco: opening.as_ref().map(|o| o.eco.clone()),
            name: opening.map(|o| o.name),
            continuations: rows.collect::<rusqlite::Result<Vec<_>>>()?,
        })
    }
}

impl Db {
    pub fn cache_explorer(&self, source: &str, fen: &str, body: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO explorer_cache (source, fen, body, fetched_at)
                 VALUES (?1, ?2, ?3, datetime('now'))",
                params![source, fen, body],
            )?;
            Ok(())
        })
    }

    pub fn cached_explorer(&self, source: &str, fen: &str) -> Result<Option<String>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT body FROM explorer_cache WHERE source = ?1 AND fen = ?2",
                params![source, fen],
                |row| row.get(0),
            )
            .optional()?)
    }
}
