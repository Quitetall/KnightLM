//! Game database for RustyBrickChess.
//!
//! This is a Tauri-free, SQLite-backed port of En Croissant's database module:
//! the same domain shape (`NormalizedGame`, collections, annotations, position
//! search, player/event catalogs) without `AppState`, `specta`, DuckDB or the
//! AIX extension. The public API is what the app and the frontend speak.
//!
//! One module per kind of record. Each holds its types, the `Db` methods for
//! them, and the `&Connection` helpers those methods share.

pub mod rating;
pub mod tournament;

mod ai;
mod annotations;
mod approvals;
mod boards;
mod catalogs;
mod collections;
mod compare;
mod evals;
mod explorer;
mod games;
mod import;
mod matches;
mod migrate;
mod positions;
mod providers;
mod puzzles;
mod refusal;
mod repertoire;
mod settings;
mod studies;
mod study_pgn;
mod tree;
mod workspaces;

pub use ai::{AiEventRow, AiTurnInput, SessionProfile};
pub use annotations::AnnotationInput;
pub use approvals::{AiApproval, AiApprovalInput};
pub use boards::BoardWriteError;
pub use explorer::{Opening, classify_opening};
pub use games::PlayerRecord;
pub use import::ArchiveGame;
pub use migrate::SCHEMA_VERSION;
pub use positions::normalize_variant;
pub use providers::ProviderRow;
pub use rbc_wire::{
    AiMatch, AiSession, AiTurn, Annotation, Board, Chapter, Collection, Continuation, EvalRow,
    EventRow, Explorer, Game, GameQuery, GameTags, PlayerRow, Puzzle, PuzzleAttempt, QueryResponse,
    Repertoire, RepertoireCard, Stats, Study, StudyProgress, StudyVersion, Workspace,
};
pub use refusal::Refusal;
pub use studies::{NewBoard, NewChapter, NewStudy};
pub use study_pgn::study_board_from_pgn;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use migrate::{migrate, stored_version};
use puzzles::seed_puzzles;

/// SQLite's clock in whole seconds, the unit of the `created` and `updated`
/// columns.
pub(crate) const NOW: &str = "CAST(strftime('%s','now') AS INTEGER)";

pub(crate) const SCHEMA: &str = r#"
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

/// Connections that only read, beside the one that writes. More would rarely
/// be busy at once in a local app.
const READERS: usize = 3;

/// Bytes of write-ahead log kept on disk between checkpoints.
const JOURNAL_SIZE_LIMIT: i64 = 64 << 20;

#[derive(Clone)]
pub struct Db {
    // Declared before `conn` so they close first: the last connection to close
    // checkpoints the write-ahead log and deletes it, and a read-only one cannot.
    readers: Arc<Mutex<Readers>>,
    conn: Arc<Mutex<Connection>>,
}

/// The idle read-only connections. `generation` changes when `switch_to` replaces
/// them, so one checked out before is dropped instead of coming back.
struct Readers {
    generation: u64,
    idle: Vec<Connection>,
}

/// A connection for reading: one of the readers, or the writer when none is
/// free (a database in memory or not in WAL mode has none).
pub(crate) enum Reader<'a> {
    Pooled {
        db: &'a Db,
        generation: u64,
        conn: Option<Connection>,
    },
    Writer(MutexGuard<'a, Connection>),
}

impl std::ops::Deref for Reader<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Reader::Pooled { conn, .. } => conn.as_ref().unwrap_or_else(|| unreachable!()),
            Reader::Writer(conn) => conn,
        }
    }
}

impl std::ops::DerefMut for Reader<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        match self {
            Reader::Pooled { conn, .. } => conn.as_mut().unwrap_or_else(|| unreachable!()),
            Reader::Writer(conn) => conn,
        }
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if let Reader::Pooled {
            db,
            generation,
            conn,
        } = self
        {
            let mut readers = db.readers();
            let Some(conn) = conn.take() else { return };
            if readers.generation == *generation {
                readers.idle.push(conn);
                return;
            }
            drop(readers);
            // `switch_to` closed this file's writer while this read was running,
            // so the log was not folded back then, and a read-only connection
            // cannot fold it. Whichever of these closes last does.
            let path = conn.path().map(str::to_owned);
            drop(conn);
            if let Some(path) = path.filter(|path| !path.is_empty())
                && let Ok(writer) = Connection::open_with_flags(
                    path,
                    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )
            {
                let _ = writer.query_row("PRAGMA schema_version", [], |_| Ok(()));
            }
        }
    }
}

/// Copy the SQLite database at `from` into a new file `to`, with the commits
/// still only in its write-ahead log, as one consistent snapshot. Fails if the
/// log cannot be read.
pub fn copy_database(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
    let source = Connection::open_with_flags(
        from,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open {}", from.display()))?;
    let to = to.to_str().context("the copy's path is not UTF-8")?;
    source.execute("VACUUM INTO ?1", [to])?;
    Ok(())
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        Self::open_file(std::path::Path::new(path))
    }

    fn open_file(path: &std::path::Path) -> Result<Self> {
        let mut conn =
            Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        // Readers then never wait for the writer, nor it for them, and a commit
        // appends to the log instead of writing a journal and syncing three times.
        // A file system that cannot share memory keeps the mode it had.
        let wal = conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
            .is_ok_and(|mode| mode.eq_ignore_ascii_case("wal"));
        if wal {
            // In WAL mode this cannot corrupt the file; a power cut can lose the
            // last commits, which FULL would have kept.
            conn.pragma_update(None, "synchronous", "NORMAL")?;
            // The log is reused, not shrunk, after a checkpoint; without a limit a
            // large import leaves it at its peak size until the database closes.
            conn.pragma_update(None, "journal_size_limit", JOURNAL_SIZE_LIMIT)?;
        }
        // Another process may be writing the same file. SQLite waits for it when a
        // transaction starts by writing, but not when one that has read goes on to
        // write: that fails at once. So every transaction takes the write lock first.
        conn.set_transaction_behavior(TransactionBehavior::Immediate);
        conn.execute_batch(SCHEMA).context("create schema")?;
        migrate(&conn)?;
        seed_puzzles(&mut conn)?;
        // Without WAL a reader's lock would hold up every commit until it ends.
        let idle = if wal {
            (0..READERS)
                .map(|_| {
                    Connection::open_with_flags(
                        path,
                        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                    )
                    .with_context(|| format!("open {} to read", path.display()))
                })
                .collect::<Result<_>>()?
        } else {
            Vec::new()
        };
        Ok(Self {
            readers: Arc::new(Mutex::new(Readers {
                generation: 0,
                idle,
            })),
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn open_memory() -> Result<Self> {
        Self::open(":memory:")
    }

    /// The connection, and the only place that locks it.
    ///
    /// A panic while another caller held the lock poisons it. The connection is
    /// still sound, because rusqlite's transactions and savepoints roll back as
    /// they unwind, so take it back instead of panicking on every later call.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| {
            let conn = poisoned.into_inner();
            // Only after a panic: a bulk load keeps its BEGIN open between calls
            // on purpose, and that must not be rolled back here.
            if !conn.is_autocommit()
                && let Err(e) = conn.execute_batch("ROLLBACK")
            {
                eprintln!("rbc-db: rollback after a panic failed: {e}");
            }
            self.conn.clear_poison();
            conn
        })
    }

    /// A connection for work that only reads, so a long read does not hold up
    /// the writer or other readers. Each statement sees what was committed when
    /// it started; a bulk load's open transaction is not visible.
    pub(crate) fn read(&self) -> Reader<'_> {
        let mut readers = self.readers();
        match readers.idle.pop() {
            Some(conn) => Reader::Pooled {
                db: self,
                generation: readers.generation,
                conn: Some(conn),
            },
            None => {
                drop(readers);
                Reader::Writer(self.conn())
            }
        }
    }

    /// The pool holds only idle connections, so a panic elsewhere leaves it sound.
    fn readers(&self) -> MutexGuard<'_, Readers> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Run `work` as one transaction under the lock, committed if it succeeds
    /// and rolled back if it fails. Every write goes through here, so a statement
    /// added to one lands with the rest or not at all, and nothing another
    /// caller writes can fall between a read and the write that depends on it.
    ///
    /// The transaction takes the write lock first (see `open_file`). A bulk load
    /// keeps a transaction open between calls, so the imports that run inside
    /// one use a savepoint instead.
    pub(crate) fn write<R, E: From<rusqlite::Error>>(
        &self,
        work: impl FnOnce(&Connection) -> std::result::Result<R, E>,
    ) -> std::result::Result<R, E> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let out = work(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// The database file this handle currently points at, or nothing for one
    /// held in memory.
    pub fn path(&self) -> String {
        self.conn().path().unwrap_or_default().to_owned()
    }

    /// Switch this handle (and every clone of it) to another SQLite file,
    /// creating and migrating it when needed. A file that cannot be made ready
    /// leaves the handle where it was.
    pub fn switch_to(&self, path: &std::path::Path) -> Result<()> {
        let ready = Self::open_file(path)?;
        let mut conn = self.conn();
        std::mem::swap(&mut *conn, &mut *ready.conn());
        let mut readers = self.readers();
        std::mem::swap(&mut readers.idle, &mut ready.readers().idle);
        readers.generation += 1;
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        stored_version(&self.conn())
    }

    /// A connection for tests that need to ask SQLite a question directly -
    /// `EXPLAIN QUERY PLAN`, mostly. Not part of the domain surface.
    #[doc(hidden)]
    pub fn connection_for_test(&self) -> MutexGuard<'_, Connection> {
        self.conn()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rbc-db-lib-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn db(&self, file: &str) -> Db {
            Db::open(self.0.join(file).to_str().unwrap()).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const GAME: &str = "[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n";

    #[test]
    fn a_file_is_written_ahead_and_read_beside_the_writer() {
        let scratch = Scratch::new("wal");
        let db = scratch.db("a.db");
        let mode: String = db
            .connection_for_test()
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let limit: i64 = db
            .connection_for_test()
            .query_row("PRAGMA journal_size_limit", [], |row| row.get(0))
            .unwrap();
        assert_eq!(limit, JOURNAL_SIZE_LIMIT);
        assert!(matches!(db.read(), Reader::Pooled { .. }));
        assert!(matches!(
            Db::open_memory().unwrap().read(),
            Reader::Writer(_)
        ));
    }

    #[test]
    fn a_write_does_not_wait_for_a_read_in_progress() {
        let scratch = Scratch::new("concurrent");
        let db = scratch.db("a.db");
        db.import_pgn(&GAME.repeat(3), None).unwrap();
        let reader = db.read();
        let mut stmt = reader.prepare("SELECT id FROM games").unwrap();
        let mut rows = stmt.query([]).unwrap();
        assert!(rows.next().unwrap().is_some());

        let (done, finished) = std::sync::mpsc::channel();
        let writer = db.clone();
        std::thread::spawn(move || {
            writer.set_setting("k", "v").unwrap();
            let _ = done.send(writer.setting("k").unwrap());
        });
        let seen = finished.recv_timeout(Duration::from_secs(10));
        assert_eq!(seen.unwrap().as_deref(), Some("v"));
        assert!(rows.next().unwrap().is_some());
    }

    #[test]
    fn a_read_sees_the_write_before_it_and_follows_a_switch() {
        let scratch = Scratch::new("switch");
        let db = scratch.db("a.db");
        let clone = db.clone();
        db.import_pgn(GAME, None).unwrap();
        assert_eq!(clone.count().unwrap(), 1);
        let held = clone.read();
        db.switch_to(&scratch.0.join("b.db")).unwrap();
        assert_eq!(db.count().unwrap(), 0);
        assert_eq!(clone.count().unwrap(), 0);
        drop(held);
        for _ in 0..=READERS {
            assert_eq!(clone.count().unwrap(), 0);
        }
        assert_eq!(db.readers().idle.len(), READERS);
    }

    #[test]
    fn a_read_running_through_a_switch_still_folds_the_old_log_back() {
        let scratch = Scratch::new("held");
        let db = scratch.db("a.db");
        db.import_pgn(&GAME.repeat(2), None).unwrap();
        {
            let held = db.read();
            let mut stmt = held.prepare("SELECT id FROM games").unwrap();
            let mut rows = stmt.query([]).unwrap();
            assert!(rows.next().unwrap().is_some());
            db.switch_to(&scratch.0.join("b.db")).unwrap();
            assert!(scratch.0.join("a.db-wal").exists());
            assert!(rows.next().unwrap().is_some());
        }
        assert!(!scratch.0.join("a.db-wal").exists());
        drop(db);
        assert_eq!(scratch.db("a.db").count().unwrap(), 2);
    }

    #[test]
    fn a_copy_includes_what_is_still_only_in_the_log() {
        let scratch = Scratch::new("copy");
        let db = scratch.db("a.db");
        db.import_pgn(GAME, None).unwrap();
        assert!(scratch.0.join("a.db-wal").exists());
        copy_database(&scratch.0.join("a.db"), &scratch.0.join("b.db")).unwrap();
        assert_eq!(scratch.db("b.db").count().unwrap(), 1);
        assert!(copy_database(&scratch.0.join("a.db"), &scratch.0.join("b.db")).is_err());
    }

    #[test]
    fn a_library_page_agrees_with_its_total_while_games_arrive() {
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        let scratch = Scratch::new("snapshot");
        let db = scratch.db("a.db");
        db.import_pgn(GAME, None).unwrap();
        let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        for conn in &mut db.readers().idle {
            let (db, fired) = (db.clone(), fired.clone());
            let arrive = move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(_, sql) = event
                    && sql.contains("ORDER BY")
                    && !fired.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    db.import_pgn(GAME, None).unwrap();
                }
            };
            conn.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(arrive))
                .unwrap();
        }
        let page = db.query(&GameQuery::default()).unwrap();
        assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!((page.total, page.games.len()), (1, 1));
        assert_eq!(db.query(&GameQuery::default()).unwrap().total, 2);
        for conn in &mut db.readers().idle {
            conn.trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
                .unwrap();
        }
    }

    #[test]
    fn closing_the_database_leaves_no_log_behind() {
        let scratch = Scratch::new("close");
        let db = scratch.db("a.db");
        db.import_pgn(GAME, None).unwrap();
        assert_eq!(db.count().unwrap(), 1);
        drop(db);
        assert!(!scratch.0.join("a.db-wal").exists());
        assert_eq!(scratch.db("a.db").count().unwrap(), 1);
    }
}
