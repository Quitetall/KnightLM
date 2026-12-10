//! Position keys and position search.
use super::*;

/// The most games a position search returns (the newest ones).
const SEARCH_LIMIT: usize = 500;

impl Db {
    /// Games whose move sequence reaches the given position (4- or 6-field FEN).
    /// Exact position search within a variant.
    pub fn search_position_variant(&self, fen: &str, variant: &str) -> Result<Vec<Game>> {
        let (pos, _) = variant_start(fen, Some(variant))?;
        let key = position_key_variant(&pos, variant);
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT g.id, g.event, g.site, g.date, g.round, g.white, g.white_elo,
                    g.black, g.black_elo, g.result, g.fen, g.moves, g.ply_count,
                    g.time_control, g.other, g.variant, g.added_at, NULL
             FROM games g
             JOIN (SELECT DISTINCT game_id FROM positions WHERE key = ?1
                   ORDER BY game_id DESC LIMIT 500) p ON p.game_id = g.id
             ORDER BY g.id DESC",
        )?;
        let games = stmt
            .query_map(params![key], row_to_game)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(games)
    }

    /// Partial position search: every position that contains all the given
    /// pieces. The query's side to move, castling and en-passant fields are
    /// ignored; empty squares are wildcards.
    pub fn search_position_partial(&self, fen: &str) -> Result<Vec<Game>> {
        let board = fen.split_whitespace().next().unwrap_or_default();
        let mut required: Vec<(usize, char)> = Vec::new();
        let mut rank: i32 = 7;
        let mut file = 0usize;
        for ch in board.chars() {
            match ch {
                '/' => {
                    rank -= 1;
                    file = 0;
                }
                '1'..='8' => file += ch.to_digit(10).unwrap_or(0) as usize,
                _ => {
                    if (0..8).contains(&rank) && file < 8 {
                        required.push((rank as usize * 8 + file, ch));
                        file += 1;
                    }
                }
            }
        }
        if required.is_empty() {
            anyhow::bail!("partial search needs at least one piece");
        }
        let conn = self.conn.lock().expect("db lock");
        let positions: i64 =
            conn.query_row("SELECT COALESCE(MAX(rowid), 0) FROM positions", [], |row| {
                row.get(0)
            })?;
        if positions > 5_000_000 {
            anyhow::bail!(
                "partial search is limited to 5M indexed positions; use an exact FEN on this database"
            );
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

    pub fn search_position(&self, fen: &str) -> Result<Vec<Game>> {
        let key = normalize_key(fen)?;
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT g.id, g.event, g.site, g.date, g.round, g.white, g.white_elo,
                    g.black, g.black_elo, g.result, g.fen, g.moves, g.ply_count,
                    g.time_control, g.other, g.variant, g.added_at, NULL
             FROM games g
             JOIN (SELECT DISTINCT game_id FROM positions WHERE key = ?1
                   ORDER BY game_id DESC LIMIT 500) p ON p.game_id = g.id
             ORDER BY g.id DESC",
        )?;
        let games = stmt
            .query_map(params![key], row_to_game)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(games)
    }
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
    let key = Fen::from_position(pos, EnPassantMode::Legal)
        .to_string()
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    if variant == "standard" || variant == "chess960" {
        key
    } else {
        format!("{variant}|{key}")
    }
}

pub(crate) fn position_key(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal)
        .to_string()
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn board_contains(key: &str, required: &[(usize, char)]) -> bool {
    let board = key.split_whitespace().next().unwrap_or_default();
    let mut squares: [Option<char>; 64] = [None; 64];
    let mut rank: i32 = 7;
    let mut file = 0usize;
    for ch in board.chars() {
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
    required
        .iter()
        .all(|(idx, piece)| squares.get(*idx).and_then(|p| *p) == Some(*piece))
}

pub(crate) fn normalize_key(fen: &str) -> Result<String> {
    let fields: Vec<&str> = fen.split_whitespace().collect();
    let full = if fields.len() == 4 {
        format!("{} 0 1", fen.trim())
    } else if fields.len() == 6 {
        fen.trim().to_owned()
    } else {
        anyhow::bail!("FEN needs 4 or 6 fields");
    };
    let (pos, _) = parse_chess(&full).context("invalid FEN")?;
    Ok(position_key(&pos))
}

pub(crate) fn normalize_variant(value: Option<&str>) -> String {
    let value = value.unwrap_or("standard").trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "standard" | "from position" | "chess" => "standard".into(),
        "chess960" | "chess 960" | "fischer random" | "fischerrandom" => "chess960".into(),
        "king of the hill" | "kingofthehill" => "kingofthehill".into(),
        "three-check" | "three check" | "threecheck" | "3check" => "3check".into(),
        other => other.to_owned(),
    }
}
