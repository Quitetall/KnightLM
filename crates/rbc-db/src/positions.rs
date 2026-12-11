//! Position keys and position search.

use anyhow::{Context, Result};
use knightlm_core::state::parse_chess;
use rusqlite::{Connection, params};
use shakmaty::{Chess, EnPassantMode, Position, fen::Fen, uci::UciMove};

use crate::games::{GAME_COLUMNS, get_game, row_to_game};
use crate::refusal::invalid;
use crate::tree::variant_start;
use crate::{Db, Refusal};
use rbc_wire::Game;

/// The most games a position search returns (the newest ones).
const SEARCH_LIMIT: usize = 500;

impl Db {
    /// Exact position search within a variant.
    pub fn search_position_variant(&self, fen: &str, variant: &str) -> Result<Vec<Game>> {
        let (pos, _) = variant_start(fen, Some(variant)).map_err(invalid)?;
        games_at_key(&self.conn(), &position_key_variant(&pos, variant))
    }

    /// Partial position search: every position that contains all the given
    /// pieces. The query's side to move, castling and en-passant fields are
    /// ignored; empty squares are wildcards.
    pub fn search_position_partial(&self, fen: &str) -> Result<Vec<Game>> {
        let required: Vec<(usize, char)> = board_squares(fen)
            .into_iter()
            .enumerate()
            .filter_map(|(square, piece)| Some((square, piece?)))
            .collect();
        if required.is_empty() {
            anyhow::bail!(Refusal::Invalid(
                "partial search needs at least one piece".into()
            ));
        }
        let conn = self.conn();
        let positions: i64 =
            conn.query_row("SELECT COALESCE(MAX(rowid), 0) FROM positions", [], |row| {
                row.get(0)
            })?;
        if positions > 5_000_000 {
            anyhow::bail!(Refusal::Invalid(
                "partial search is limited to 5M indexed positions; use an exact FEN on this database"
                    .into()
            ));
        }
        let mut stmt = conn.prepare("SELECT DISTINCT game_id, key FROM positions")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        // The newest 500 matching games, like the exact searches: an empty
        // board with one king matches nearly every game, and loading them all
        // built a response of the whole database.
        let mut ids = std::collections::BTreeSet::new();
        for row in rows {
            let (id, key) = row?;
            if board_contains(&key, &required) {
                ids.insert(id);
                if ids.len() > SEARCH_LIMIT {
                    ids.pop_first();
                }
            }
        }
        let mut games = Vec::new();
        for id in ids.into_iter().rev() {
            if let Some(g) = get_game(&conn, id)? {
                games.push(g);
            }
        }
        Ok(games)
    }

    /// Games whose move sequence reaches the given position (4- or 6-field FEN).
    pub fn search_position(&self, fen: &str) -> Result<Vec<Game>> {
        games_at_key(&self.conn(), &normalize_key(fen)?)
    }
}

/// The newest [`SEARCH_LIMIT`] games that reach the position `key`.
fn games_at_key(conn: &Connection, key: &str) -> Result<Vec<Game>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {GAME_COLUMNS}, NULL
         FROM games
         JOIN (SELECT DISTINCT game_id FROM positions WHERE key = ?1
               ORDER BY game_id DESC LIMIT {SEARCH_LIMIT}) ON game_id = id
         ORDER BY id DESC"
    ))?;
    let games = stmt
        .query_map(params![key], row_to_game)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(games)
}

pub(crate) fn index_positions(
    conn: &Connection,
    game_id: i64,
    initial_fen: &str,
    ucis: &[String],
    variant: &str,
) -> Result<()> {
    let (mut pos, _) = variant_start(initial_fen, Some(variant))?;
    conn.execute(
        "INSERT OR REPLACE INTO positions (game_id, ply, key, uci) VALUES (?1, 0, ?2, NULL)",
        params![game_id, position_key_variant(&pos, variant)],
    )?;
    for (i, uci) in ucis.iter().enumerate() {
        let mv = UciMove::from_ascii(uci.as_bytes())?
            .to_move(&pos)
            .context("illegal move while indexing")?;
        pos = pos.play(mv)?;
        conn.execute(
            "INSERT OR REPLACE INTO positions (game_id, ply, key, uci) VALUES (?1, ?2, ?3, ?4)",
            params![
                game_id,
                (i + 1) as i64,
                position_key_variant(&pos, variant),
                uci
            ],
        )?;
    }
    Ok(())
}

pub(crate) fn position_key_variant(
    pos: &shakmaty::variant::VariantPosition,
    variant: &str,
) -> String {
    let key = position_key(pos);
    if variant == "standard" || variant == "chess960" {
        key
    } else {
        format!("{variant}|{key}")
    }
}

/// A position's first four FEN fields: the move counters do not tell two
/// positions apart.
pub(crate) fn position_key(pos: &impl Position) -> String {
    Fen::from_position(pos, EnPassantMode::Legal)
        .to_string()
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The piece on every square a FEN's board field names.
fn board_squares(fen: &str) -> [Option<char>; 64] {
    let mut squares = [None; 64];
    let mut rank: i32 = 7;
    let mut file = 0usize;
    for ch in fen.split_whitespace().next().unwrap_or_default().chars() {
        match ch {
            '/' => {
                rank -= 1;
                file = 0;
            }
            '1'..='8' => file += ch.to_digit(10).unwrap_or(0) as usize,
            _ => {
                if (0..8).contains(&rank) && file < 8 {
                    squares[rank as usize * 8 + file] = Some(ch);
                    file += 1;
                }
            }
        }
    }
    squares
}

fn board_contains(key: &str, required: &[(usize, char)]) -> bool {
    let squares = board_squares(key);
    required
        .iter()
        .all(|(square, piece)| squares[*square] == Some(*piece))
}

/// A four-field FEN with the move counters it leaves out.
pub(crate) fn complete_fen(fen: &str) -> String {
    let fen = fen.trim();
    if fen.split_whitespace().count() == 4 {
        format!("{fen} 0 1")
    } else {
        fen.to_owned()
    }
}

/// A standard position from a caller's 4- or 6-field FEN.
pub(crate) fn parse_position(fen: &str) -> Result<Chess> {
    let full = complete_fen(fen);
    anyhow::ensure!(
        full.split_whitespace().count() == 6,
        Refusal::Invalid("FEN needs 4 or 6 fields".into())
    );
    let (pos, _) = parse_chess(&full).context(Refusal::Invalid("invalid FEN".into()))?;
    Ok(pos)
}

pub(crate) fn normalize_key(fen: &str) -> Result<String> {
    Ok(position_key(&parse_position(fen)?))
}

/// The name a variant is stored under, from any of the spellings PGN sources use.
pub fn normalize_variant(value: Option<&str>) -> String {
    let value = value.unwrap_or("standard").trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "standard" | "from position" | "chess" => "standard".into(),
        "chess960" | "chess 960" | "fischer random" | "fischerrandom" => "chess960".into(),
        "king of the hill" | "kingofthehill" => "kingofthehill".into(),
        "three-check" | "three check" | "threecheck" | "3check" => "3check".into(),
        other => other.to_owned(),
    }
}
