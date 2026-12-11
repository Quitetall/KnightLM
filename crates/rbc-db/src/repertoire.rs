//! Repertoire cards and spaced-repetition review.

use anyhow::{Context, Result};
use knightlm_core::state::START_FEN;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::{CastlingMode, Position, san::SanPlus, uci::UciMove};

use crate::positions::{normalize_variant, position_key};
use crate::tree::{check_variation_depth, variant_start};
use crate::{Db, Refusal};

/// The longest SM-2 interval (100 years). Without a limit the interval triples
/// per correct answer until SQLite cannot represent the due date.
const MAX_INTERVAL_DAYS: f64 = 36_500.0;

const CARD_COLUMNS: &str =
    "id, repertoire_id, fen, uci, san, due_at, interval_days, ease, reviews, lapses";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repertoire {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub cards: i64,
    pub due: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepertoireCard {
    pub id: i64,
    pub repertoire_id: i64,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub due_at: String,
    pub interval_days: f64,
    pub ease: f64,
    pub reviews: i64,
    pub lapses: i64,
}

impl Db {
    pub fn create_repertoire(&self, name: &str, color: &str) -> Result<Repertoire> {
        let color = if color.eq_ignore_ascii_case("black") {
            "black"
        } else {
            "white"
        };
        self.write(|tx| {
            tx.execute(
                "INSERT INTO repertoires (name, color) VALUES (?1, ?2)",
                params![name.trim(), color],
            )?;
            let id = tx.last_insert_rowid();
            read_repertoires(tx)?
                .into_iter()
                .find(|r| r.id == id)
                .context("created repertoire")
        })
    }

    pub fn repertoires(&self) -> Result<Vec<Repertoire>> {
        read_repertoires(&self.conn())
    }

    pub fn repertoire(&self, id: i64) -> Result<Option<Repertoire>> {
        Ok(self.repertoires()?.into_iter().find(|r| r.id == id))
    }

    pub fn delete_repertoire(&self, id: i64) -> Result<bool> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM repertoire_cards WHERE repertoire_id = ?1",
                params![id],
            )?;
            let removed = tx.execute("DELETE FROM repertoires WHERE id = ?1", params![id])?;
            Ok(removed > 0)
        })
    }

    /// Build cards from a PGN: one card per move played by the repertoire's
    /// colour, across the mainline and every variation.
    pub fn import_repertoire_pgn(&self, id: i64, pgn: &str) -> Result<usize> {
        self.write(|tx| {
            let color = tx
                .query_row(
                    "SELECT color FROM repertoires WHERE id = ?1",
                    params![id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| Refusal::NotFound(format!("repertoire {id} not found")))?;
            let want = if color == "black" {
                shakmaty::Color::Black
            } else {
                shakmaty::Color::White
            };
            let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())
                .map_err(|e| Refusal::Invalid(e.to_string()))?;
            let mut cards: Vec<(String, String, String)> = Vec::new();
            for game in &games {
                let variant_name = normalize_variant(game.tags.get("Variant").map(String::as_str));
                let fen = game.tags.get("FEN").map_or(START_FEN, String::as_str);
                let (start, mode) = variant_start(fen, Some(&variant_name))
                    .map_err(|e| Refusal::Invalid(e.to_string()))?;
                check_variation_depth(&game.movetext)?;
                collect_repertoire_cards(&game.movetext, &start, mode, want, &mut cards)?;
            }
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO repertoire_cards
                 (repertoire_id, fen, uci, san) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut added = 0usize;
            for (fen, uci, san) in &cards {
                added += stmt.execute(params![id, fen, uci, san])?;
            }
            Ok(added)
        })
    }

    pub fn next_repertoire_card(&self, id: i64) -> Result<Option<RepertoireCard>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                &format!(
                    "SELECT {CARD_COLUMNS} FROM repertoire_cards
                     WHERE repertoire_id = ?1 AND due_at <= datetime('now')
                     ORDER BY due_at, id LIMIT 1"
                ),
                params![id],
                card_row,
            )
            .optional()?)
    }

    /// SM-2 style scheduling. A correct answer grows the interval, a wrong one
    /// resets it and slightly lowers the ease factor.
    pub fn review_repertoire_card(&self, card_id: i64, correct: bool) -> Result<RepertoireCard> {
        self.write(|tx| {
            let card = read_card(tx, card_id)?;
            let (interval, ease, lapses) = if correct {
                let ease = (card.ease + 0.1).min(3.0);
                let interval = match card.reviews {
                    0 => 1.0,
                    1 => 3.0,
                    _ => (card.interval_days * ease).clamp(1.0, MAX_INTERVAL_DAYS),
                };
                (interval, ease, card.lapses)
            } else {
                let ease = (card.ease - 0.2).max(1.3);
                (1.0, ease, card.lapses + 1)
            };
            tx.execute(
                "UPDATE repertoire_cards
             SET interval_days = ?2, ease = ?3, reviews = ?4, lapses = ?5,
                 due_at = datetime('now', ?6)
             WHERE id = ?1",
                params![
                    card_id,
                    interval,
                    ease,
                    card.reviews + 1,
                    lapses,
                    format!("+{} hours", (interval * 24.0).round() as i64)
                ],
            )?;
            read_card(tx, card_id)
        })
    }
}

fn read_repertoires(conn: &Connection) -> Result<Vec<Repertoire>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.name, r.color, r.created_at,
                COUNT(c.id),
                SUM(CASE WHEN c.due_at <= datetime('now') THEN 1 ELSE 0 END)
         FROM repertoires r LEFT JOIN repertoire_cards c ON c.repertoire_id = r.id
         GROUP BY r.id ORDER BY r.name",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Repertoire {
            id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
            created_at: row.get(3)?,
            cards: row.get(4)?,
            due: row.get::<_, Option<i64>>(5)?.unwrap_or(0),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn read_card(conn: &Connection, id: i64) -> Result<RepertoireCard> {
    conn.query_row(
        &format!("SELECT {CARD_COLUMNS} FROM repertoire_cards WHERE id = ?1"),
        params![id],
        card_row,
    )
    .optional()?
    .ok_or_else(|| Refusal::NotFound(format!("repertoire card {id} not found")).into())
}

fn card_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RepertoireCard> {
    Ok(RepertoireCard {
        id: row.get(0)?,
        repertoire_id: row.get(1)?,
        fen: row.get(2)?,
        uci: row.get(3)?,
        san: row.get(4)?,
        due_at: row.get(5)?,
        interval_days: row.get(6)?,
        ease: row.get(7)?,
        reviews: row.get(8)?,
        lapses: row.get(9)?,
    })
}

fn collect_repertoire_cards(
    nodes: &[knightlm_notation::pgn::PgnNode],
    start: &shakmaty::variant::VariantPosition,
    mode: CastlingMode,
    want: shakmaty::Color,
    out: &mut Vec<(String, String, String)>,
) -> Result<()> {
    fn walk(
        nodes: &[knightlm_notation::pgn::PgnNode],
        pos: &shakmaty::variant::VariantPosition,
        mode: CastlingMode,
        want: shakmaty::Color,
        out: &mut Vec<(String, String, String)>,
    ) -> Result<()> {
        let mut current = pos.clone();
        for node in nodes {
            let mv = SanPlus::from_ascii(node.san.as_bytes())
                .ok()
                .and_then(|san| san.san.to_move(&current).ok())
                .ok_or_else(|| Refusal::Invalid(format!("illegal move: {}", node.san)))?;
            if current.turn() == want {
                out.push((
                    position_key(&current),
                    UciMove::from_move(mv, mode).to_string(),
                    SanPlus::from_move(current.clone(), mv).to_string(),
                ));
            }
            let next = current.clone().play(mv)?;
            for variation in &node.variations {
                walk(variation, &current, mode, want, out)?;
            }
            current = next;
        }
        Ok(())
    }
    walk(nodes, start, mode, want, out)
}
