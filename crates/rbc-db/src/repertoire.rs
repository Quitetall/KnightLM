//! Repertoire cards and spaced-repetition review.
use super::*;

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
        let id = {
            let conn = self.conn.lock().expect("db lock");
            conn.execute(
                "INSERT INTO repertoires (name, color) VALUES (?1, ?2)",
                params![name.trim(), color],
            )?;
            conn.last_insert_rowid()
        };
        self.repertoire(id)?.context("created repertoire")
    }

    pub fn repertoires(&self) -> Result<Vec<Repertoire>> {
        let conn = self.conn.lock().expect("db lock");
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

    pub fn repertoire(&self, id: i64) -> Result<Option<Repertoire>> {
        Ok(self.repertoires()?.into_iter().find(|r| r.id == id))
    }

    pub fn delete_repertoire(&self, id: i64) -> Result<bool> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM repertoire_cards WHERE repertoire_id = ?1",
            params![id],
        )?;
        let removed = tx.execute("DELETE FROM repertoires WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(removed > 0)
    }

    /// Build cards from a PGN: one card per move played by the repertoire's
    /// colour, across the mainline and every variation.
    pub fn import_repertoire_pgn(&self, id: i64, pgn: &str) -> Result<usize> {
        let color = {
            let conn = self.conn.lock().expect("db lock");
            conn.query_row(
                "SELECT color FROM repertoires WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )?
        };
        let want = if color == "black" {
            shakmaty::Color::Black
        } else {
            shakmaty::Color::White
        };
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())?;
        let mut cards: Vec<(String, String, String)> = Vec::new();
        for game in games {
            let variant_name = normalize_variant(game.tags.get("Variant").map(String::as_str));
            let (start, mode) = match game.tags.get("FEN") {
                Some(fen) => variant_start(fen, Some(&variant_name))?,
                None => variant_start(START_FEN, Some(&variant_name))?,
            };
            collect_repertoire_cards(&game.movetext, &start, mode, want, &mut cards)?;
        }
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        let mut added = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO repertoire_cards
                 (repertoire_id, fen, uci, san) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (fen, uci, san) in &cards {
                added += stmt.execute(params![id, fen, uci, san])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn next_repertoire_card(&self, id: i64) -> Result<Option<RepertoireCard>> {
        let conn = self.conn.lock().expect("db lock");
        let card = conn
            .query_row(
                "SELECT id, repertoire_id, fen, uci, san, due_at, interval_days, ease, reviews, lapses
                 FROM repertoire_cards
                 WHERE repertoire_id = ?1 AND due_at <= datetime('now')
                 ORDER BY due_at, id LIMIT 1",
                params![id],
                row_to_repertoire_card,
            )
            .ok();
        Ok(card)
    }

    /// SM-2 style scheduling. A correct answer grows the interval, a wrong one
    /// resets it and slightly lowers the ease factor.
    pub fn review_repertoire_card(&self, card_id: i64, correct: bool) -> Result<RepertoireCard> {
        let conn = self.conn.lock().expect("db lock");
        let (interval, ease, reviews, lapses) = conn.query_row(
            "SELECT interval_days, ease, reviews, lapses FROM repertoire_cards WHERE id = ?1",
            params![card_id],
            |row| {
                Ok((
                    row.get::<_, f64>(0)?,
                    row.get::<_, f64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )?;
        let (interval, ease, lapses) = if correct {
            let ease = (ease + 0.1).min(3.0);
            let interval = match reviews {
                0 => 1.0,
                1 => 3.0,
                _ => (interval * ease).max(1.0),
            };
            (interval, ease, lapses)
        } else {
            let ease = (ease - 0.2).max(1.3);
            (1.0, ease, lapses + 1)
        };
        let reviews = reviews + 1;
        conn.execute(
            "UPDATE repertoire_cards
             SET interval_days = ?2, ease = ?3, reviews = ?4, lapses = ?5,
                 due_at = datetime('now', ?6)
             WHERE id = ?1",
            params![
                card_id,
                interval,
                ease,
                reviews,
                lapses,
                format!("+{} hours", (interval * 24.0).round() as i64)
            ],
        )?;
        Ok(conn.query_row(
            "SELECT id, repertoire_id, fen, uci, san, due_at, interval_days, ease, reviews, lapses
             FROM repertoire_cards WHERE id = ?1",
            params![card_id],
            row_to_repertoire_card,
        )?)
    }
}

pub(crate) fn row_to_repertoire_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<RepertoireCard> {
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

pub(crate) fn collect_repertoire_cards(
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
            let mv = SanPlus::from_ascii(node.san.as_bytes())?
                .san
                .to_move(&current)?;
            if current.turn() == want {
                let fen_key = Fen::from_position(&current, EnPassantMode::Legal)
                    .to_string()
                    .split_whitespace()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push((
                    fen_key,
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
