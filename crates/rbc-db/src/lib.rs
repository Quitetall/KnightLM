//! Game database for RustyBrickChess.
//!
//! This is a Tauri-free, SQLite-backed port of En Croissant's database module:
//! the same domain shape (`NormalizedGame`, collections, annotations, position
//! search, player/event catalogs) without `AppState`, `specta`, DuckDB or the
//! AIX extension. The public API is what the app and the frontend speak.

pub mod rating;
pub mod tournament;

use anyhow::{Context, Result};
use knightlm_core::state::{START_FEN, parse_chess, parse_variant_fen, variant_for_name};
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};
use shakmaty::{
    CastlingMode, Chess, EnPassantMode, Position, fen::Fen, san::SanPlus, uci::UciMove,
};
use std::collections::BTreeMap;

mod domain;
pub use domain::*;

mod evals;
mod explorer;
mod migrate;
mod positions;
mod puzzles;
mod repertoire;
mod tree;

pub use evals::{EvalRow, GameTags};
pub use explorer::{Continuation, Explorer, Opening, classify_opening};
pub use migrate::SCHEMA_VERSION;

/// A player's results over all their stored games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PlayerRecord {
    pub games: i64,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub unfinished: i64,
}
pub use puzzles::{Puzzle, PuzzleAttempt};
pub use repertoire::{Repertoire, RepertoireCard};

use migrate::*;
use positions::*;
use std::sync::{Arc, Mutex, OnceLock};
use tree::*;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS sessions (
    client  TEXT PRIMARY KEY,
    payload TEXT NOT NULL,
    updated INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS games (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    event        TEXT,
    site         TEXT,
    date         TEXT,
    round        TEXT,
    white        TEXT NOT NULL,
    white_elo    INTEGER,
    black        TEXT NOT NULL,
    black_elo    INTEGER,
    result       TEXT NOT NULL,
    fen          TEXT NOT NULL,
    moves        TEXT NOT NULL,
    movetext     TEXT,
    ply_count    INTEGER NOT NULL,
    time_control TEXT,
    other        TEXT,
    variant      TEXT,
    added_at     TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_games_white  ON games(white);
CREATE INDEX IF NOT EXISTS idx_games_black  ON games(black);
CREATE INDEX IF NOT EXISTS idx_games_event  ON games(event);
CREATE INDEX IF NOT EXISTS idx_games_result ON games(result);

CREATE TABLE IF NOT EXISTS positions (
    game_id INTEGER NOT NULL,
    ply     INTEGER NOT NULL,
    key     TEXT NOT NULL,
    uci     TEXT,
    PRIMARY KEY (game_id, ply)
);
CREATE INDEX IF NOT EXISTS idx_positions_key_game ON positions(key, game_id);

-- Aggregated catalogs so player/event lists stay instant on huge databases.
CREATE TABLE IF NOT EXISTS player_stats (
    name  TEXT PRIMARY KEY,
    elo   INTEGER,
    games INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS event_stats (
    name  TEXT PRIMARY KEY,
    games INTEGER NOT NULL
) WITHOUT ROWID;

-- Aggregated opening tree (first plies only) for instant explorer queries.
CREATE TABLE IF NOT EXISTS opening_moves (
    key   TEXT NOT NULL,
    uci   TEXT NOT NULL,
    games INTEGER NOT NULL,
    white INTEGER NOT NULL,
    draw  INTEGER NOT NULL,
    black INTEGER NOT NULL,
    PRIMARY KEY (key, uci)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS puzzles (
    id                TEXT PRIMARY KEY,
    fen               TEXT NOT NULL,
    moves             TEXT NOT NULL,
    rating            INTEGER NOT NULL,
    rating_deviation  INTEGER NOT NULL,
    popularity        INTEGER NOT NULL,
    nb_plays          INTEGER NOT NULL,
    themes            TEXT,
    game_url          TEXT,
    opening_tags      TEXT
);

CREATE TABLE IF NOT EXISTS collections (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL UNIQUE,
    description TEXT
);
CREATE TABLE IF NOT EXISTS collection_games (
    collection_id INTEGER NOT NULL,
    game_id       INTEGER NOT NULL,
    PRIMARY KEY (collection_id, game_id)
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS annotations (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id INTEGER NOT NULL,
    ply     INTEGER NOT NULL,
    path    TEXT,
    comment TEXT,
    nag     INTEGER,
    shapes  TEXT
);
CREATE INDEX IF NOT EXISTS idx_annotations_game ON annotations(game_id, ply);

CREATE TABLE IF NOT EXISTS evals (
    game_id INTEGER NOT NULL,
    ply     INTEGER NOT NULL,
    depth   INTEGER NOT NULL,
    cp      INTEGER,
    mate    INTEGER,
    PRIMARY KEY (game_id, ply, depth)
);

CREATE TABLE IF NOT EXISTS puzzle_attempts (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    puzzle_id     TEXT NOT NULL,
    solved        INTEGER NOT NULL,
    rating_before INTEGER NOT NULL,
    rating_after  INTEGER NOT NULL,
    at            TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS repertoires (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    color      TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS repertoire_cards (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    repertoire_id INTEGER NOT NULL,
    fen           TEXT NOT NULL,
    uci           TEXT NOT NULL,
    san           TEXT NOT NULL,
    due_at        TEXT NOT NULL DEFAULT (datetime('now')),
    interval_days REAL NOT NULL DEFAULT 0,
    ease          REAL NOT NULL DEFAULT 2.5,
    reviews       INTEGER NOT NULL DEFAULT 0,
    lapses        INTEGER NOT NULL DEFAULT 0,
    UNIQUE(repertoire_id, fen, uci)
);

CREATE TABLE IF NOT EXISTS explorer_cache (
    source     TEXT NOT NULL,
    fen        TEXT NOT NULL,
    body       TEXT NOT NULL,
    fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (source, fen)
);
"#;

const STANDARD_TAGS: &[&str] = &[
    "Event",
    "Site",
    "Date",
    "Round",
    "White",
    "Black",
    "Result",
    "WhiteElo",
    "BlackElo",
    "TimeControl",
    "FEN",
    "SetUp",
];

#[derive(Debug, Clone, Default)]
pub struct ArchiveGame {
    pub event: Option<String>,
    pub site: Option<String>,
    pub date: Option<String>,
    pub round: Option<String>,
    pub white: String,
    pub white_elo: Option<i32>,
    pub black: String,
    pub black_elo: Option<i32>,
    pub result: String,
    pub fen: String,
    pub moves: String,
    pub time_control: Option<String>,
    pub variant: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    pub event: Option<String>,
    pub site: Option<String>,
    pub date: Option<String>,
    pub round: Option<String>,
    pub white: String,
    pub white_elo: Option<i32>,
    pub black: String,
    pub black_elo: Option<i32>,
    pub result: String,
    pub fen: String,
    /// Main-line SAN, space separated.
    pub moves: String,
    /// Full PGN movetext tree (mainline + variations + comments + NAGs) as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movetext: Option<String>,
    pub ply_count: i64,
    pub time_control: Option<String>,
    pub other: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub added_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameQuery {
    pub white: Option<String>,
    pub black: Option<String>,
    pub result: Option<String>,
    pub event: Option<String>,
    pub player: Option<String>,
    pub collection_id: Option<i64>,
    /// Inclusive lower bound on the PGN date (`YYYY.MM.DD`).
    pub date_from: Option<String>,
    /// Inclusive upper bound on the PGN date (`YYYY.MM.DD`).
    pub date_to: Option<String>,
    /// Keep games where either side's Elo falls inside this range.
    pub elo_min: Option<i32>,
    pub elo_max: Option<i32>,
    /// Variant name; `standard` also matches games with no variant tag.
    pub variant: Option<String>,
    /// `newest` (default), `oldest`, `date`, `white`, `black`.
    pub sort: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    pub games: Vec<Game>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRow {
    pub name: String,
    pub elo: Option<i32>,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub name: String,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: i64,
    pub game_id: i64,
    pub ply: i64,
    #[serde(default)]
    pub path: Option<String>,
    pub comment: Option<String>,
    pub nag: Option<i64>,
    pub shapes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationInput {
    pub game_id: i64,
    pub ply: i64,
    /// Tree path ("0.1.2"); mainline only games may omit it.
    #[serde(default)]
    pub path: Option<String>,
    pub comment: Option<String>,
    pub nag: Option<i64>,
    pub shapes: Option<String>,
}

#[derive(Clone)]
pub struct Db {
    pub(crate) conn: Arc<Mutex<Connection>>,
    path: Arc<Mutex<std::path::PathBuf>>,
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("open {path}"))?;
        conn.execute_batch(SCHEMA).context("create schema")?;
        migrate(&conn)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Arc::new(Mutex::new(std::path::PathBuf::from(path))),
        };
        db.seed_puzzles()?;
        Ok(db)
    }

    pub fn open_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Arc::new(Mutex::new(std::path::PathBuf::from(":memory:"))),
        };
        db.seed_puzzles()?;
        Ok(db)
    }

    /// The database file this handle currently points at.
    pub fn path(&self) -> String {
        self.path
            .lock()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    /// Switch this handle (and every clone of it) to another SQLite file,
    /// creating and migrating it when needed.
    pub fn switch_to(&self, path: &std::path::Path) -> Result<()> {
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.execute_batch(SCHEMA).context("create schema")?;
        migrate(&conn)?;
        {
            let mut guard = self.conn.lock().expect("db lock");
            *guard = conn;
        }
        if let Ok(mut guard) = self.path.lock() {
            *guard = path.to_path_buf();
        }
        self.seed_puzzles()?;
        Ok(())
    }

    /// Import one or more PGN games. Every game is validated by the canonical
    /// reader (illegal moves are refused) before it is stored.
    pub fn import_pgn(&self, pgn: &str, collection: Option<i64>) -> Result<Vec<i64>> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())?;
        if games.is_empty() {
            anyhow::bail!("no games in PGN");
        }
        // Strict: every game is checked before any is written, and they are
        // stored together, so one illegal game leaves the database as it was.
        let prepared = games
            .into_iter()
            .map(prepare_import)
            .collect::<Result<Vec<_>>>()?;
        let ids = {
            let mut conn = self.conn.lock().expect("db lock");
            let tx = conn.savepoint()?;
            let ids = prepared
                .iter()
                .map(|game| store_import(&tx, game, collection, true))
                .collect::<Result<Vec<_>>>()?;
            tx.commit()?;
            ids
        };
        self.build_catalogs()?;
        Ok(ids)
    }

    /// Import as many games as possible, skipping unsupported ones (a mixed
    /// Chess.com/Lichess export may contain variants such as Chess960).
    pub fn import_pgn_lenient(
        &self,
        pgn: &str,
        collection: Option<i64>,
    ) -> Result<(Vec<i64>, usize)> {
        self.import_pgn_lenient_opts(pgn, collection, true)
    }

    /// Like [`Self::import_pgn_lenient`], optionally skipping the per-ply
    /// position index (bulk imports of large archives can turn it off).
    pub fn import_pgn_lenient_opts(
        &self,
        pgn: &str,
        collection: Option<i64>,
        index_positions: bool,
    ) -> Result<(Vec<i64>, usize)> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())?;
        let mut ids = Vec::new();
        let mut skipped = 0usize;
        for game in games {
            match self.import_one(game, collection, index_positions) {
                Ok(id) => ids.push(id),
                Err(_) => skipped += 1,
            }
        }
        self.build_catalogs()?;
        Ok((ids, skipped))
    }

    /// Open a transaction around many imports (bulk loading).
    /// Indexes that make filtering and statistics cheap on large archives.
    /// Imports of millions of games create these after loading, so the bulk
    /// insert does not pay for index maintenance per row.
    pub fn ensure_indexes(&self) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_games_white ON games(white);
             CREATE INDEX IF NOT EXISTS idx_games_black ON games(black);
             CREATE INDEX IF NOT EXISTS idx_games_result ON games(result);
             CREATE INDEX IF NOT EXISTS idx_games_date ON games(date);
             CREATE INDEX IF NOT EXISTS idx_games_event ON games(event);
             CREATE INDEX IF NOT EXISTS idx_games_white_elo ON games(white_elo);
             CREATE INDEX IF NOT EXISTS idx_games_black_elo ON games(black_elo);",
        )?;
        build_catalogs_locked(&conn)?;
        conn.execute_batch("ANALYZE")?;
        Ok(())
    }

    pub fn build_catalogs(&self) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        build_catalogs_locked(&conn)
    }

    /// Aggregate the first plies into `opening_moves` so the explorer answers
    /// from a small table instead of scanning positions on every request.
    pub fn build_opening_index(&self, plies: usize) -> Result<usize> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute_batch("DELETE FROM opening_moves")?;
        conn.execute(
            "INSERT INTO opening_moves (key, uci, games, white, draw, black)
             SELECT p1.key, p2.uci, COUNT(*),
                    SUM(CASE WHEN g.result = '1-0' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN g.result = '1/2-1/2' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN g.result = '0-1' THEN 1 ELSE 0 END)
             FROM positions p1
             JOIN positions p2 ON p2.game_id = p1.game_id AND p2.ply = p1.ply + 1
             JOIN games g ON g.id = p1.game_id
             WHERE p1.ply < ?1 AND p2.uci IS NOT NULL
             GROUP BY p1.key, p2.uci",
            params![plies as i64],
        )?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM opening_moves", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    /// Insert a game from an archive export (Parquet). Stores SAN moves; the
    /// per-ply position index is optional because archive imports are usually
    /// browse-only.
    pub fn insert_archive_game(
        &self,
        game: &ArchiveGame,
        index_positions_wanted: bool,
    ) -> Result<i64> {
        let variant = normalize_variant(game.variant.as_deref());
        let variant_value = (variant != "standard").then(|| variant.clone());
        let ply_count = game.moves.split_whitespace().count() as i64;
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT INTO games
             (event, site, date, round, white, white_elo, black, black_elo,
              result, fen, moves, movetext, ply_count, time_control, other, variant)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,NULL,?12,?13,NULL,?14)",
            params![
                game.event,
                game.site,
                game.date,
                game.round,
                game.white,
                game.white_elo,
                game.black,
                game.black_elo,
                game.result,
                game.fen,
                game.moves,
                ply_count,
                game.time_control,
                variant_value,
            ],
        )?;
        let id = conn.last_insert_rowid();
        if index_positions_wanted {
            let (mut pos, mode) = variant_start(&game.fen, Some(&variant))?;
            let mut ucis = Vec::new();
            for san in game.moves.split_whitespace() {
                let mv = SanPlus::from_ascii(san.as_bytes())?.san.to_move(&pos)?;
                ucis.push(UciMove::from_move(mv, mode).to_string());
                pos = pos.play(mv)?;
            }
            index_positions(&conn, id, &game.fen, &ucis, &variant)?;
        }
        Ok(id)
    }

    pub fn schema_version(&self) -> Result<i64> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key = 'version'",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0))
    }

    /// Store a UI session (tabs, active workspace) for one client.
    pub fn save_session(&self, client: &str, payload: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR REPLACE INTO sessions (client, payload, updated)
             VALUES (?1, ?2, unixepoch())",
            params![client, payload],
        )?;
        Ok(())
    }

    /// How many sessions the v4 reset moved into `legacy_sessions`.
    ///
    /// The table is kept for one release: it is what the reset notice counts,
    /// and what a person can still recover their old tabs from.
    pub fn legacy_session_count(&self) -> Result<i64> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn.query_row("SELECT COUNT(*) FROM legacy_sessions", [], |row| row.get(0))?)
    }

    pub fn load_session(&self, client: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("db lock");
        let payload = conn
            .query_row(
                "SELECT payload FROM sessions WHERE client = ?1",
                params![client],
                |row| row.get::<_, String>(0),
            )
            .ok();
        Ok(payload)
    }

    pub fn begin_bulk(&self) -> Result<()> {
        self.conn.lock().expect("db lock").execute_batch("BEGIN")?;
        Ok(())
    }

    pub fn commit_bulk(&self) -> Result<()> {
        self.conn.lock().expect("db lock").execute_batch("COMMIT")?;
        Ok(())
    }

    pub fn rollback_bulk(&self) -> Result<()> {
        self.conn
            .lock()
            .expect("db lock")
            .execute_batch("ROLLBACK")?;
        Ok(())
    }

    /// Store one game, all or nothing: the game row, its position index and
    /// its collection link are written together or not at all.
    fn import_one(
        &self,
        game: knightlm_notation::pgn::PgnGame,
        collection: Option<i64>,
        index_positions_wanted: bool,
    ) -> Result<i64> {
        let prepared = prepare_import(game)?;
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.savepoint()?;
        let id = store_import(&tx, &prepared, collection, index_positions_wanted)?;
        tx.commit()?;
        Ok(id)
    }
}

/// A parsed game checked and turned into the values one `games` row needs.
/// Nothing is written yet, so a strict import can check every game first.
struct PreparedImport {
    record: Option<knightlm_core::state::GameRecord>,
    variant: String,
    event: Option<String>,
    site: Option<String>,
    date: Option<String>,
    round: Option<String>,
    white: String,
    white_elo: Option<i32>,
    black: String,
    black_elo: Option<i32>,
    result: String,
    initial_fen: String,
    moves: String,
    movetext_json: String,
    ply_count: i64,
    time_control: Option<String>,
    other_json: Option<String>,
    variant_value: Option<String>,
}

fn prepare_import(game: knightlm_notation::pgn::PgnGame) -> Result<PreparedImport> {
    let tags = &game.tags;
    let variant = normalize_variant(tags.get("Variant").map(String::as_str));
    let replayable = matches!(
        variant.as_str(),
        "standard"
            | "chess960"
            | "atomic"
            | "antichess"
            | "kingofthehill"
            | "3check"
            | "crazyhouse"
            | "racingkings"
            | "horde"
    );
    let record = if replayable {
        Some(
            knightlm_notation::reader::to_game_record(&game, "import", "pending")
                .context("invalid game")?,
        )
    } else {
        None
    };
    let tag = |k: &str| tags.get(k).cloned();
    let elo = |k: &str| tags.get(k).and_then(|v| v.trim().parse::<i32>().ok());
    let san: Vec<String> = game.movetext.iter().map(|n| n.san.clone()).collect();
    let movetext_json = serde_json::to_string(&game.movetext)?;
    let initial_fen = record
        .as_ref()
        .map(|r| r.initial_fen.clone())
        .unwrap_or_else(|| {
            tags.get("FEN")
                .cloned()
                .map(|fen| {
                    if fen.split_whitespace().count() == 4 {
                        format!("{fen} 0 1")
                    } else {
                        fen
                    }
                })
                .unwrap_or_else(|| START_FEN.to_owned())
        });
    let variant_value = (variant != "standard").then(|| variant.clone());
    let result = game.result.clone().unwrap_or_else(|| "*".into());
    let other: BTreeMap<String, String> = tags
        .iter()
        .filter(|(k, _)| !STANDARD_TAGS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let other_json = if other.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&other)?)
    };
    Ok(PreparedImport {
        event: tag("Event"),
        site: tag("Site"),
        date: tag("Date"),
        round: tag("Round"),
        white: tag("White").unwrap_or_else(|| "?".into()),
        white_elo: elo("WhiteElo"),
        black: tag("Black").unwrap_or_else(|| "?".into()),
        black_elo: elo("BlackElo"),
        result,
        initial_fen,
        moves: san.join(" "),
        movetext_json,
        ply_count: san.len() as i64,
        time_control: tag("TimeControl"),
        other_json,
        variant_value,
        record,
        variant,
    })
}

fn store_import(
    conn: &Connection,
    p: &PreparedImport,
    collection: Option<i64>,
    index_positions_wanted: bool,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO games
         (event, site, date, round, white, white_elo, black, black_elo,
          result, fen, moves, movetext, ply_count, time_control, other, variant)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            p.event,
            p.site,
            p.date,
            p.round,
            p.white,
            p.white_elo,
            p.black,
            p.black_elo,
            p.result,
            p.initial_fen,
            p.moves,
            p.movetext_json,
            p.ply_count,
            p.time_control,
            p.other_json,
            p.variant_value,
        ],
    )
    .context("insert game")?;
    let id = conn.last_insert_rowid();
    if let Some(record) = p.record.as_ref().filter(|_| index_positions_wanted) {
        index_positions(conn, id, &record.initial_fen, &record.moves, &p.variant)?;
    }
    if let Some(cid) = collection {
        conn.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id) VALUES (?1, ?2)",
            params![cid, id],
        )?;
    }
    Ok(id)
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
        if let Some(variant) = q.variant.as_deref().filter(|v| !v.trim().is_empty()) {
            if variant == "standard" {
                filters.push("(variant IS NULL OR variant = '' OR variant = 'standard')".into());
            } else {
                filters.push("variant = ?".into());
                args.push(Value::Text(variant.to_owned()));
            }
        }
        let where_sql = if filters.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", filters.join(" AND "))
        };
        let conn = self.conn.lock().expect("db lock");
        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM games {where_sql}"),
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
            "SELECT id, event, site, date, round, white, white_elo, black, black_elo,
                    result, fen, moves, ply_count, time_control, other, variant, added_at,
                    NULL AS movetext
             FROM games {where_sql} ORDER BY {order} LIMIT ? OFFSET ?"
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
        let conn = self.conn.lock().expect("db lock");
        get_game(&conn, id)
    }

    /// One player's record over every game they played, counted in SQL (a
    /// listing is capped, a record must not be).
    pub fn player_record(&self, name: &str) -> Result<PlayerRecord> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(white = ?1), 0),
                    COALESCE(SUM(white <> ?1), 0),
                    COALESCE(SUM((white = ?1 AND result = '1-0') OR (white <> ?1 AND result = '0-1')), 0),
                    COALESCE(SUM(result = '1/2-1/2'), 0),
                    COALESCE(SUM(result = '*'), 0)
             FROM games WHERE white = ?1 OR black = ?1",
            params![name],
            |row| {
                let games: i64 = row.get(0)?;
                let wins: i64 = row.get(3)?;
                let draws: i64 = row.get(4)?;
                let unfinished: i64 = row.get(5)?;
                Ok(PlayerRecord {
                    games,
                    as_white: row.get(1)?,
                    as_black: row.get(2)?,
                    wins,
                    draws,
                    losses: games - wins - draws - unfinished,
                    unfinished,
                })
            },
        )?)
    }

    pub fn count(&self) -> Result<i64> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn.query_row("SELECT COUNT(*) FROM games", [], |row| row.get(0))?)
    }

    pub fn collections(&self) -> Result<Vec<Collection>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT c.id, c.name, c.description, COUNT(cg.game_id)
             FROM collections c
             LEFT JOIN collection_games cg ON cg.collection_id = c.id
             GROUP BY c.id, c.name, c.description
             ORDER BY c.name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Collection {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                games: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn rename_collection(&self, id: i64, name: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn.execute(
            "UPDATE collections SET name = ?2 WHERE id = ?1",
            params![id, name.trim()],
        )? > 0)
    }

    pub fn delete_collection(&self, id: i64) -> Result<bool> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM collection_games WHERE collection_id = ?1",
            params![id],
        )?;
        let removed = tx.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(removed > 0)
    }

    pub fn create_collection(&self, name: &str, description: Option<&str>) -> Result<Collection> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT INTO collections (name, description) VALUES (?1, ?2)",
            params![name, description],
        )?;
        let id = conn.last_insert_rowid();
        Ok(Collection {
            id,
            name: name.to_owned(),
            description: description.map(str::to_owned),
            games: 0,
        })
    }

    pub fn add_to_collection(&self, collection_id: i64, game_id: i64) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id) VALUES (?1, ?2)",
            params![collection_id, game_id],
        )?;
        Ok(())
    }

    pub fn players(&self) -> Result<Vec<PlayerRow>> {
        let conn = self.conn.lock().expect("db lock");
        let cached: i64 =
            conn.query_row("SELECT COUNT(*) FROM player_stats", [], |row| row.get(0))?;
        if cached == 0 {
            build_catalogs_locked(&conn)?;
        }
        let mut stmt = conn.prepare(
            "SELECT name, elo, games FROM player_stats ORDER BY games DESC, name LIMIT 500",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PlayerRow {
                name: row.get(0)?,
                elo: row.get(1)?,
                games: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn events(&self) -> Result<Vec<EventRow>> {
        let conn = self.conn.lock().expect("db lock");
        let cached: i64 =
            conn.query_row("SELECT COUNT(*) FROM event_stats", [], |row| row.get(0))?;
        if cached == 0 {
            build_catalogs_locked(&conn)?;
        }
        let mut stmt = conn
            .prepare("SELECT name, games FROM event_stats ORDER BY games DESC, name LIMIT 300")?;
        let rows = stmt.query_map([], |row| {
            Ok(EventRow {
                name: row.get(0)?,
                games: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Append an audit row and return its id.
    ///
    /// Append-only: nothing in this crate updates or deletes an audit row, which
    /// is what makes it worth reading later.
    pub fn append_audit(
        &self,
        actor: &str,
        action: &str,
        target_kind: &str,
        target_id: &str,
        detail_json: &str,
    ) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT INTO ai_audit (id, at, actor, action, target_kind, target_id, detail_json)
             VALUES (?1, unixepoch(), ?2, ?3, ?4, ?5, ?6)",
            params![id, actor, action, target_kind, target_id, detail_json],
        )?;
        Ok(id)
    }

    /// The audit log, newest first.
    pub fn audit_log(&self, limit: i64) -> Result<Vec<serde_json::Value>> {
        let conn = self.conn.lock().expect("db lock");
        let mut statement = conn.prepare(
            "SELECT id, at, actor, action, target_kind, target_id, detail_json
             FROM ai_audit ORDER BY at DESC LIMIT ?1",
        )?;
        let rows = statement
            .query_map(params![limit.clamp(1, 500)], |row| {
                Ok(serde_json::json!({
                    "id": row.get::<_, String>(0)?,
                    "at": row.get::<_, i64>(1)?,
                    "actor": row.get::<_, String>(2)?,
                    "action": row.get::<_, String>(3)?,
                    "target_kind": row.get::<_, String>(4)?,
                    "target_id": row.get::<_, String>(5)?,
                    "detail": serde_json::from_str::<serde_json::Value>(
                        &row.get::<_, String>(6)?
                    ).unwrap_or(serde_json::Value::Null),
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One setting, if it has been written.
    /// A connection for tests that need to ask SQLite a question directly -
    /// `EXPLAIN QUERY PLAN`, mostly. Not part of the domain surface.
    #[doc(hidden)]
    pub fn connection_for_test(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().expect("db lock")
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("db lock");
        Ok(conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .ok())
    }

    pub fn settings(&self) -> Result<BTreeMap<String, String>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    /// Remove a setting row entirely (no empty-string tombstone).
    pub fn delete_setting(&self, key: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// One annotation per node: saving again replaces the previous one.
    /// A node is identified by its tree path when given, otherwise by ply.
    pub fn add_annotation(&self, input: &AnnotationInput) -> Result<i64> {
        let guard = self.conn.lock().expect("db lock");
        // One transaction: these writes land together or not at all.
        let conn = guard.unchecked_transaction()?;
        match input.path.as_deref().filter(|p| !p.is_empty()) {
            Some(path) => conn.execute(
                "DELETE FROM annotations WHERE game_id = ?1 AND path = ?2",
                params![input.game_id, path],
            )?,
            None => conn.execute(
                "DELETE FROM annotations WHERE game_id = ?1 AND ply = ?2
                 AND (path IS NULL OR path = '')",
                params![input.game_id, input.ply],
            )?,
        };
        conn.execute(
            "INSERT INTO annotations (game_id, ply, path, comment, nag, shapes)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                input.game_id,
                input.ply,
                input.path,
                input.comment,
                input.nag,
                input.shapes
            ],
        )?;
        let id = conn.last_insert_rowid();
        conn.commit()?;
        Ok(id)
    }

    pub fn annotations(&self, game_id: i64) -> Result<Vec<Annotation>> {
        let conn = self.conn.lock().expect("db lock");
        game_annotations(&conn, game_id)
    }
}

impl Db {
    pub fn stats(&self) -> Result<Stats> {
        let conn = self.conn.lock().expect("db lock");
        let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |row| row.get(0))?) };
        let mut games = 0i64;
        let mut white_wins = 0i64;
        let mut draws = 0i64;
        let mut black_wins = 0i64;
        let mut unfinished = 0i64;
        {
            let mut stmt = conn.prepare("SELECT result, COUNT(*) FROM games GROUP BY result")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let result: Option<String> = row.get(0)?;
                let n: i64 = row.get(1)?;
                games += n;
                match result.as_deref() {
                    Some("1-0") => white_wins += n,
                    Some("0-1") => black_wins += n,
                    Some("1/2-1/2") => draws += n,
                    _ => unfinished += n,
                }
            }
        }
        let mut catalogs = conn.query_row("SELECT COUNT(*) FROM player_stats", [], |row| {
            row.get::<_, i64>(0)
        })?;
        if catalogs == 0 {
            build_catalogs_locked(&conn)?;
            catalogs = conn.query_row("SELECT COUNT(*) FROM player_stats", [], |row| row.get(0))?;
        }
        let players = catalogs;
        let events = count("SELECT COUNT(DISTINCT event) FROM games WHERE event IS NOT NULL")?;
        let collections = count("SELECT COUNT(*) FROM collections")?;
        let puzzles = count("SELECT COUNT(*) FROM puzzles")?;
        let mut stmt =
            conn.prepare("SELECT name, elo, games FROM player_stats ORDER BY games DESC LIMIT 8")?;
        let top_players = stmt
            .query_map([], |row| {
                Ok(PlayerRow {
                    name: row.get(0)?,
                    elo: row.get(1)?,
                    games: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt =
            conn.prepare("SELECT name, games FROM event_stats ORDER BY games DESC LIMIT 8")?;
        let top_events = stmt
            .query_map([], |row| {
                Ok(EventRow {
                    name: row.get(0)?,
                    games: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Stats {
            games,
            white_wins,
            draws,
            black_wins,
            unfinished,
            players,
            events,
            collections,
            puzzles,
            top_players,
            top_events,
        })
    }

    pub fn delete_game(&self, id: i64) -> Result<bool> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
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
        tx.commit()?;
        Ok(removed > 0)
    }

    /// Replace a game's mainline with validated SAN moves. Positions, cached
    /// evals and annotations are rebuilt/cleared because their plies changed.
    pub fn update_moves(&self, id: i64, san_moves: &str) -> Result<bool> {
        let Some(game) = self.get(id)? else {
            return Ok(false);
        };
        let variant_name = game.variant.clone().unwrap_or_else(|| "standard".into());
        let (mut pos, mode) = variant_start(&game.fen, Some(&variant_name))?;
        let mut nodes: Vec<knightlm_notation::pgn::PgnNode> = Vec::new();
        let mut ucis: Vec<String> = Vec::new();
        let mut sans: Vec<String> = Vec::new();
        for raw in san_moves.split_whitespace() {
            let token = raw.trim();
            if token.is_empty()
                || token.chars().all(|c| c.is_ascii_digit() || c == '.')
                || matches!(token, "1-0" | "0-1" | "1/2-1/2" | "*")
            {
                continue;
            }
            let parsed = SanPlus::from_ascii(token.as_bytes())
                .with_context(|| format!("invalid SAN: {token}"))?;
            let mv = parsed
                .san
                .to_move(&pos)
                .with_context(|| format!("illegal move: {token}"))?;
            ucis.push(UciMove::from_move(mv, mode).to_string());
            sans.push(SanPlus::from_move(pos.clone(), mv).to_string());
            nodes.push(knightlm_notation::pgn::PgnNode {
                san: SanPlus::from_move(pos.clone(), mv).to_string(),
                nags: Vec::new(),
                pre_comment: None,
                post_comment: None,
                variations: Vec::new(),
            });
            pos = pos.play(mv)?;
        }
        let movetext = serde_json::to_string(&nodes)?;
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE games SET moves = ?2, movetext = ?3, ply_count = ?4 WHERE id = ?1",
            params![id, sans.join(" "), movetext, sans.len() as i64],
        )?;
        for table in ["positions", "evals", "game_reviews", "annotations"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE game_id = ?1"),
                params![id],
            )?;
        }
        index_positions(
            &tx,
            id,
            &game.fen,
            &ucis,
            &game.variant.clone().unwrap_or_else(|| "standard".into()),
        )?;
        tx.commit()?;
        Ok(true)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub games: i64,
    pub white_wins: i64,
    pub draws: i64,
    pub black_wins: i64,
    pub unfinished: i64,
    pub players: i64,
    pub events: i64,
    pub collections: i64,
    pub puzzles: i64,
    pub top_players: Vec<PlayerRow>,
    pub top_events: Vec<EventRow>,
}

fn row_to_game(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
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

fn game_annotations(conn: &Connection, game_id: i64) -> Result<Vec<Annotation>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, ply, path, comment, nag, shapes FROM annotations
             WHERE game_id = ?1 ORDER BY ply, path, id",
    )?;
    let rows = stmt.query_map(params![game_id], |row| {
        Ok(Annotation {
            id: row.get(0)?,
            game_id: row.get(1)?,
            ply: row.get(2)?,
            path: row.get(3)?,
            comment: row.get(4)?,
            nag: row.get(5)?,
            shapes: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn get_game(conn: &Connection, id: i64) -> Result<Option<Game>> {
    let mut stmt = conn.prepare(
        "SELECT id, event, site, date, round, white, white_elo, black, black_elo,
                result, fen, moves, ply_count, time_control, other, variant, added_at, movetext
         FROM games WHERE id = ?1",
    )?;
    let mut rows = stmt.query_map(params![id], row_to_game)?;
    Ok(rows.next().transpose()?)
}

fn build_catalogs_locked(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM player_stats;
         INSERT INTO player_stats (name, elo, games)
         SELECT name, MAX(elo), COUNT(*) FROM (
             SELECT white AS name, white_elo AS elo FROM games
             UNION ALL
             SELECT black AS name, black_elo AS elo FROM games
         ) WHERE name IS NOT NULL
         GROUP BY name;
         DELETE FROM event_stats;
         INSERT INTO event_stats (name, games)
         SELECT event, COUNT(*) FROM games WHERE event IS NOT NULL GROUP BY event;",
    )?;
    Ok(())
}
