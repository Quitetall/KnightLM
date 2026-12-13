//! Schema migrations.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::explorer::build_opening_index;

/// Current schema version. Bump this and add a `migrate_vN` step for changes
/// that `CREATE ... IF NOT EXISTS` cannot express.
pub const SCHEMA_VERSION: i64 = 16;

/// One schema step: brings the database from the version before it to its own.
type MigrationStep = fn(&Connection) -> Result<()>;

/// The version a database says it is at; 0 when it says none.
pub(crate) fn stored_version(conn: &Connection) -> Result<i64> {
    Ok(conn
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key = 'version'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

/// Additive migrations for databases created by older builds.
pub(crate) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_meta (
             key TEXT PRIMARY KEY, value TEXT NOT NULL
         ) WITHOUT ROWID;",
    )?;
    let version = stored_version(conn)?;
    // Each step commits together with the version it reaches, so a step that
    // fails leaves the database at the last finished step, and the next start
    // runs only what is left. (Recording the version once at the end re-ran
    // every step after a failure: v4 then cleared saved sessions again.)
    let steps: [(i64, MigrationStep); 16] = [
        (1, migrate_v1),
        (2, migrate_v2),
        (3, migrate_v3),
        (4, migrate_v4),
        (5, migrate_v5),
        (6, migrate_v6),
        (7, migrate_v7),
        (8, migrate_v8),
        (9, migrate_v9),
        (10, migrate_v10),
        (11, migrate_v11),
        (12, migrate_v12),
        (13, migrate_v13),
        (14, migrate_v14),
        (15, migrate_v15),
        (16, migrate_v16),
    ];
    debug_assert_eq!(steps.last().map(|(v, _)| *v), Some(SCHEMA_VERSION));
    for (target, step) in steps {
        if version >= target {
            continue;
        }
        // Another process may be opening the same file: leave out a step it has
        // done while this one waited for the write lock.
        let tx = conn.unchecked_transaction()?;
        if stored_version(&tx)? >= target {
            continue;
        }
        step(&tx).with_context(|| format!("schema migration to v{target}"))?;
        tx.execute(
            "INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('version', ?1)",
            params![target.to_string()],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// `ALTER TABLE ... ADD COLUMN` has no IF NOT EXISTS: add the column unless the
/// table has it. Any other failure is an error, so the step is not recorded as
/// done with a column missing.
fn add_column(conn: &Connection, table: &str, column: &str, declaration: &str) -> Result<()> {
    let present: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        params![table, column],
        |row| row.get(0),
    )?;
    if !present {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
        ))
        .with_context(|| format!("add column {table}.{column}"))?;
    }
    Ok(())
}

/// v1: columns added after the first release and annotation de-duplication.
pub(crate) fn migrate_v1(conn: &Connection) -> Result<()> {
    add_column(conn, "positions", "uci", "TEXT")?;
    add_column(conn, "games", "movetext", "TEXT")?;
    add_column(conn, "games", "variant", "TEXT")?;
    add_column(conn, "annotations", "path", "TEXT")?;
    conn.execute(
        "DELETE FROM annotations WHERE id NOT IN
         (SELECT MAX(id) FROM annotations GROUP BY game_id, ply, COALESCE(path, ''))",
        [],
    )?;
    Ok(())
}

/// v2: indexes and aggregate tables introduced with large-database support.
pub(crate) fn migrate_v2(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_games_white ON games(white);
         CREATE INDEX IF NOT EXISTS idx_games_black ON games(black);
         CREATE INDEX IF NOT EXISTS idx_games_result ON games(result);
         CREATE INDEX IF NOT EXISTS idx_games_date ON games(date);
         CREATE INDEX IF NOT EXISTS idx_games_event ON games(event);
         CREATE INDEX IF NOT EXISTS idx_games_white_elo ON games(white_elo);
         CREATE INDEX IF NOT EXISTS idx_games_black_elo ON games(black_elo);
         CREATE INDEX IF NOT EXISTS idx_positions_key_game ON positions(key, game_id);
         DROP INDEX IF EXISTS idx_positions_key;
         CREATE TABLE IF NOT EXISTS opening_moves (
             key TEXT NOT NULL, uci TEXT NOT NULL, games INTEGER NOT NULL,
             white INTEGER NOT NULL, draw INTEGER NOT NULL, black INTEGER NOT NULL,
             PRIMARY KEY (key, uci)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS player_stats (
             name TEXT PRIMARY KEY, elo INTEGER, games INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS event_stats (
             name TEXT PRIMARY KEY, games INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// v3: server-side UI sessions per client.
pub(crate) fn migrate_v3(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sessions (
             client TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// v4: multi-board workspaces, studies, AI sessions/matches/ratings and the
/// reset of the old single-payload session rows.
pub(crate) fn migrate_v4(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspaces (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             kind TEXT NOT NULL,
             position INTEGER NOT NULL DEFAULT 0,
             active_board_id TEXT,
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL,
             archived INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_workspaces_position ON workspaces(position);

         CREATE TABLE IF NOT EXISTS boards (
             id TEXT PRIMARY KEY,
             parent_kind TEXT NOT NULL,
             parent_id TEXT NOT NULL,
             kind TEXT NOT NULL,
             title TEXT NOT NULL,
             variant TEXT NOT NULL DEFAULT 'standard',
             start_fen TEXT NOT NULL,
             revision INTEGER NOT NULL DEFAULT 1,
             mutability TEXT NOT NULL DEFAULT 'mutable',
             lifecycle TEXT NOT NULL DEFAULT 'draft',
             content_json TEXT NOT NULL DEFAULT '{}',
             metadata_json TEXT NOT NULL DEFAULT '{}',
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_boards_parent ON boards(parent_kind, parent_id);
         CREATE INDEX IF NOT EXISTS idx_boards_parent_kind ON boards(parent_kind);

         CREATE TABLE IF NOT EXISTS board_revisions (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             board_id TEXT NOT NULL,
             revision INTEGER NOT NULL,
             content_json TEXT NOT NULL,
             actor TEXT,
             created INTEGER NOT NULL,
             UNIQUE(board_id, revision)
         );
         CREATE INDEX IF NOT EXISTS idx_board_revisions_board ON board_revisions(board_id, revision);

         CREATE TABLE IF NOT EXISTS studies (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             description_md TEXT NOT NULL DEFAULT '',
             lifecycle TEXT NOT NULL DEFAULT 'draft',
             current_version INTEGER NOT NULL DEFAULT 1,
             tags_json TEXT NOT NULL DEFAULT '[]',
             metadata_json TEXT NOT NULL DEFAULT '{}',
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL
         );

         CREATE TABLE IF NOT EXISTS study_chapters (
             id TEXT PRIMARY KEY,
             study_id TEXT NOT NULL,
             ordinal INTEGER NOT NULL,
             title TEXT NOT NULL,
             primary_board_id TEXT NOT NULL,
             board_ids_json TEXT NOT NULL DEFAULT '[]',
             notes_md TEXT NOT NULL DEFAULT '',
             metadata_json TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS idx_study_chapters_study ON study_chapters(study_id, ordinal);

         CREATE TABLE IF NOT EXISTS study_versions (
             id TEXT PRIMARY KEY,
             study_id TEXT NOT NULL,
             version INTEGER NOT NULL,
             bundle_json TEXT NOT NULL,
             provenance TEXT,
             created INTEGER NOT NULL,
             published INTEGER NOT NULL,
             UNIQUE(study_id, version)
         );
         CREATE INDEX IF NOT EXISTS idx_study_versions_study ON study_versions(study_id, version);

         CREATE TABLE IF NOT EXISTS study_progress (
             study_id TEXT NOT NULL,
             chapter_id TEXT NOT NULL,
             board_id TEXT NOT NULL,
             user TEXT NOT NULL,
             completed INTEGER NOT NULL DEFAULT 0,
             attempts INTEGER NOT NULL DEFAULT 0,
             score REAL,
             hints INTEGER NOT NULL DEFAULT 0,
             mastery REAL,
             last_seen INTEGER NOT NULL,
             PRIMARY KEY (study_id, chapter_id, board_id, user)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_study_progress_user ON study_progress(user, study_id);

         CREATE TABLE IF NOT EXISTS legacy_sessions (
             client TEXT PRIMARY KEY,
             payload TEXT NOT NULL,
             updated INTEGER NOT NULL
         ) WITHOUT ROWID;

         CREATE TABLE IF NOT EXISTS ai_sessions (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             mode TEXT NOT NULL,
             home_board_id TEXT,
             target_board_id TEXT,
             model_json TEXT NOT NULL DEFAULT '{}',
             context_spec_json TEXT NOT NULL DEFAULT '{}',
             permissions_json TEXT NOT NULL DEFAULT '{}',
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL,
             archived INTEGER NOT NULL DEFAULT 0
         );

         CREATE TABLE IF NOT EXISTS ai_turns (
             id TEXT PRIMARY KEY,
             session_id TEXT NOT NULL,
             seq INTEGER NOT NULL,
             role TEXT NOT NULL,
             content TEXT NOT NULL DEFAULT '',
             reasoning TEXT,
             tool_calls_json TEXT NOT NULL DEFAULT '[]',
             tool_results_json TEXT NOT NULL DEFAULT '[]',
             context_json TEXT NOT NULL DEFAULT '{}',
             context_sha256 TEXT NOT NULL DEFAULT '',
             spec_version TEXT NOT NULL DEFAULT '',
             template_version TEXT NOT NULL DEFAULT '',
             tool_schema_version TEXT NOT NULL DEFAULT '',
             engine_fingerprint TEXT,
             model_json TEXT NOT NULL DEFAULT '{}',
             tokens_in INTEGER NOT NULL DEFAULT 0,
             tokens_out INTEGER NOT NULL DEFAULT 0,
             latency_ms INTEGER NOT NULL DEFAULT 0,
             error_json TEXT,
             created INTEGER NOT NULL,
             UNIQUE(session_id, seq)
         );
         CREATE INDEX IF NOT EXISTS idx_ai_turns_session ON ai_turns(session_id, seq);

         CREATE TABLE IF NOT EXISTS ai_matches (
             id TEXT PRIMARY KEY,
             session_id TEXT,
             white_json TEXT NOT NULL DEFAULT '{}',
             black_json TEXT NOT NULL DEFAULT '{}',
             config_json TEXT NOT NULL DEFAULT '{}',
             state_json TEXT NOT NULL DEFAULT '{}',
             pgn TEXT NOT NULL DEFAULT '',
             result_json TEXT,
             termination TEXT,
             rated INTEGER NOT NULL DEFAULT 0,
             created INTEGER NOT NULL,
             ended INTEGER
         );
         CREATE INDEX IF NOT EXISTS idx_ai_matches_session ON ai_matches(session_id);

         CREATE TABLE IF NOT EXISTS ai_approvals (
             id TEXT PRIMARY KEY,
             origin TEXT NOT NULL,
             session_id TEXT,
             target_kind TEXT NOT NULL,
             target_id TEXT NOT NULL,
             action TEXT NOT NULL,
             changeset_json TEXT NOT NULL DEFAULT '{}',
             status TEXT NOT NULL DEFAULT 'pending',
             created INTEGER NOT NULL,
             resolved INTEGER
         );
         CREATE INDEX IF NOT EXISTS idx_ai_approvals_status ON ai_approvals(status, created);

         INSERT OR IGNORE INTO legacy_sessions (client, payload, updated)
             SELECT client, payload, updated FROM sessions;
         DELETE FROM sessions;",
    )?;
    Ok(())
}

/// v5: the replayable event log behind `GET .../stream`.
///
/// One row per emitted event, ordered by `event_id` within a stream. A stream
/// is a session or a match, named by `stream_kind`; the id is the client's
/// reconnect cursor.
pub(crate) fn migrate_v5(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_events (
             stream_kind TEXT NOT NULL,
             stream_id TEXT NOT NULL,
             event_id INTEGER NOT NULL,
             payload_json TEXT NOT NULL,
             created INTEGER NOT NULL,
             PRIMARY KEY (stream_kind, stream_id, event_id)
         );
         CREATE INDEX IF NOT EXISTS idx_ai_events_stream
             ON ai_events(stream_kind, stream_id, event_id);",
    )?;
    Ok(())
}

/// v14: the player and event catalogs and the opening index are now kept in step
/// with every write, so make them right once: an older build left both stale.
/// The catalogs are rebuilt by the next read.
///
/// Also drops the v4 tables that v7 (ratings), v8 (tournaments) and v12
/// (providers) replaced. Nothing ever wrote to them; one that holds rows stays.
pub(crate) fn migrate_v14(conn: &Connection) -> Result<()> {
    conn.execute_batch("DELETE FROM player_stats; DELETE FROM event_stats;")?;
    let indexed: bool =
        conn.query_row("SELECT EXISTS(SELECT 1 FROM opening_moves)", [], |row| {
            row.get(0)
        })?;
    if indexed {
        // Only a bulk import builds this index, so there may be a million games to
        // go through, and nothing else shows what a start is waiting for.
        eprintln!(
            "rbc-db: counting the openings of every game again, once; this can take a few minutes"
        );
        build_opening_index(conn)?;
    }
    for table in [
        "ai_tournaments",
        "ai_ratings",
        "ai_rating_history",
        "ai_providers",
    ] {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            params![table],
            |row| row.get(0),
        )?;
        if !exists {
            continue;
        }
        let rows: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })?;
        if rows == 0 {
            conn.execute_batch(&format!("DROP TABLE {table}"))?;
        }
    }
    Ok(())
}

/// v16: indexes for the library's length sort and variant filter, which read
/// every game twice per page without them, and no second copy of the ai_events
/// primary key, which doubled the index writes on its fastest-growing table.
pub(crate) fn migrate_v16(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_games_length ON games(ply_count DESC, id DESC);
         CREATE INDEX IF NOT EXISTS idx_games_variant ON games(variant);
         DROP INDEX IF EXISTS idx_ai_events_stream;",
    )?;
    Ok(())
}

/// v15: what an approved write did when it was replayed, so a client polling
/// the approval learns the revision it made or why it was refused.
pub(crate) fn migrate_v15(conn: &Connection) -> Result<()> {
    add_column(conn, "ai_approvals", "result_json", "TEXT")
}

/// v13: the latest engine review of each game, so accuracy and mistakes outlive
/// the session that worked them out.
pub(crate) fn migrate_v13(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_reviews (
             game_id INTEGER PRIMARY KEY,
             depth INTEGER NOT NULL,
             report_json TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// v12: the provider registry. A row names where a provider is and which secret
/// it needs; the secret itself is never stored here. `key_ref` is a name to look
/// up at call time - an environment variable, or a keyring entry.
pub(crate) fn migrate_v12(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS providers (
             id TEXT PRIMARY KEY,
             label TEXT NOT NULL,
             kind TEXT NOT NULL DEFAULT 'openai_compatible',
             base_url TEXT NOT NULL,
             key_ref TEXT,
             models_json TEXT NOT NULL DEFAULT '[]',
             caps_json TEXT NOT NULL DEFAULT '{}',
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL
         );
         CREATE UNIQUE INDEX IF NOT EXISTS providers_label ON providers(label);",
    )?;
    Ok(())
}

/// v11: a manual lock on a study, independent of whether it is published.
///
/// Lifecycle already says whether a study has versions; a lock says "do not
/// change this", which is a different decision and can be taken at any time.
pub(crate) fn migrate_v11(conn: &Connection) -> Result<()> {
    add_column(conn, "studies", "locked", "INTEGER NOT NULL DEFAULT 0")
}

/// v10: the audit log. `ToolResult.audit_id` has been a field since the protocol
/// landed with nothing behind it; every approval transition and every write a
/// person approved now leaves a row here.
pub(crate) fn migrate_v10(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_audit (
             id TEXT PRIMARY KEY,
             at INTEGER NOT NULL,
             actor TEXT NOT NULL,
             action TEXT NOT NULL,
             target_kind TEXT NOT NULL DEFAULT '',
             target_id TEXT NOT NULL DEFAULT '',
             detail_json TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS idx_ai_audit_at ON ai_audit(at DESC);",
    )?;
    Ok(())
}

/// v9: a session's own spend ceiling, so a runaway conversation stops on its own
/// budget rather than only on the provider's kindness.
pub(crate) fn migrate_v9(conn: &Connection) -> Result<()> {
    add_column(conn, "ai_sessions", "token_budget", "INTEGER")?;
    add_column(
        conn,
        "ai_sessions",
        "tokens_used",
        "INTEGER NOT NULL DEFAULT 0",
    )
}

/// v8: tournaments — the state a restart has to resume from, and the standings
/// projection a leaderboard reads without replaying anything.
pub(crate) fn migrate_v8(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS tournaments (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             format TEXT NOT NULL,
             status TEXT NOT NULL,
             state_json TEXT NOT NULL DEFAULT '{}',
             pgn TEXT NOT NULL DEFAULT '',
             created INTEGER NOT NULL,
             updated INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS tournament_standings (
             tournament_id TEXT NOT NULL,
             competitor TEXT NOT NULL,
             points REAL NOT NULL,
             played INTEGER NOT NULL,
             wins INTEGER NOT NULL,
             buchholz REAL NOT NULL,
             sonneborn_berger REAL NOT NULL,
             calculated INTEGER NOT NULL,
             PRIMARY KEY (tournament_id, competitor)
         );",
    )?;
    Ok(())
}

/// v7: the rating pool — the games that feed it, the immutable ledger, the
/// materialised current table, and the anchors that never move.
pub(crate) fn migrate_v7(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rating_games (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             period INTEGER NOT NULL,
             competitor TEXT NOT NULL,
             opponent TEXT NOT NULL,
             score REAL NOT NULL,
             ruleset TEXT NOT NULL,
             created INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS rating_ledger (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             period INTEGER NOT NULL,
             competitor TEXT NOT NULL,
             opponent TEXT NOT NULL,
             score REAL NOT NULL,
             before_rating REAL NOT NULL,
             before_deviation REAL NOT NULL,
             before_volatility REAL NOT NULL,
             after_rating REAL NOT NULL,
             after_deviation REAL NOT NULL,
             after_volatility REAL NOT NULL,
             created INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS rating_ledger_period
             ON rating_ledger (period, competitor);
         CREATE TABLE IF NOT EXISTS ratings (
             competitor TEXT PRIMARY KEY,
             rating REAL NOT NULL,
             deviation REAL NOT NULL,
             volatility REAL NOT NULL,
             games INTEGER NOT NULL DEFAULT 0,
             period INTEGER NOT NULL DEFAULT 0,
             updated INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS rating_anchors (
             competitor TEXT PRIMARY KEY,
             rating REAL NOT NULL,
             deviation REAL NOT NULL,
             volatility REAL NOT NULL
         );",
    )?;
    Ok(())
}

/// v6: the approval queue's own fields.
///
/// The v4 table knew an approval's origin, target, action and changeset. The
/// service also needs the tool that asked, the one-line summary a queue shows,
/// and when an untouched request stops being actionable.
pub(crate) fn migrate_v6(conn: &Connection) -> Result<()> {
    add_column(conn, "ai_approvals", "tool", "TEXT NOT NULL DEFAULT ''")?;
    add_column(conn, "ai_approvals", "summary", "TEXT NOT NULL DEFAULT ''")?;
    add_column(conn, "ai_approvals", "expires", "INTEGER")?;
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_ai_approvals_session
             ON ai_approvals(session_id, status, created);",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA;

    #[test]
    fn v4_moves_sessions_to_legacy_and_clears_active() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('version', '3')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (client, payload, updated) VALUES ('c1', '{\"tabs\":[]}', 1)",
            [],
        )
        .unwrap();
        migrate(&conn).unwrap();
        assert_eq!(stored_version(&conn).unwrap(), SCHEMA_VERSION);
        let active: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(active, 0);
        let legacy: String = conn
            .query_row(
                "SELECT payload FROM legacy_sessions WHERE client = 'c1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(legacy, "{\"tabs\":[]}");
        for table in [
            "workspaces",
            "boards",
            "board_revisions",
            "studies",
            "study_chapters",
            "study_versions",
            "study_progress",
            "ai_sessions",
            "ai_turns",
            "ai_matches",
            "ai_approvals",
        ] {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    /// A step that only tolerated "column already there" used to swallow every
    /// other failure too, and was then recorded as done.
    #[test]
    fn a_column_is_added_once_and_a_failure_is_an_error() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (id INTEGER)").unwrap();
        add_column(&conn, "t", "extra", "TEXT").unwrap();
        add_column(&conn, "t", "extra", "TEXT").unwrap();
        conn.execute("INSERT INTO t (id, extra) VALUES (1, 'x')", [])
            .unwrap();
        assert!(add_column(&conn, "no_such_table", "extra", "TEXT").is_err());
    }

    #[test]
    fn a_version_that_cannot_be_read_is_an_error_not_a_new_database() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE schema_meta (key TEXT, other TEXT)")
            .unwrap();
        assert!(stored_version(&conn).is_err());
    }

    #[test]
    fn v16_indexes_length_and_variant_and_keeps_one_event_index() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        let index = |name: &str| -> bool {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
                [name],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert!(index("idx_games_length"));
        assert!(index("idx_games_variant"));
        assert!(!index("idx_ai_events_stream"));
        assert!(index("sqlite_autoindex_ai_events_1"));
    }

    #[test]
    fn v14_drops_only_empty_replaced_tables_and_corrects_the_counts() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(
            "UPDATE schema_meta SET value = '13' WHERE key = 'version';
             CREATE TABLE ai_ratings (model_id TEXT);
             CREATE TABLE ai_providers (id TEXT);
             INSERT INTO ai_providers VALUES ('kept');
             INSERT INTO player_stats VALUES ('Deleted long ago', NULL, 3);
             INSERT INTO games (white, black, result, fen, moves, ply_count)
                 VALUES ('A', 'B', '1-0', 'f', 'e4', 1);
             INSERT INTO positions VALUES (1, 0, 'k', NULL), (1, 1, 'k2', 'e2e4');
             INSERT INTO opening_moves VALUES ('stale', 'a2a3', 9, 9, 0, 0);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let text = |sql: &str| -> Option<String> {
            conn.query_row(sql, [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        let table = |name: &str| {
            text(&format!(
                "SELECT name FROM sqlite_master WHERE name = '{name}'"
            ))
        };
        assert_eq!(table("ai_ratings"), None);
        assert_eq!(text("SELECT id FROM ai_providers").as_deref(), Some("kept"));
        assert_eq!(text("SELECT name FROM player_stats"), None);
        assert_eq!(
            text("SELECT group_concat(key || uci || games || white) FROM opening_moves").as_deref(),
            Some("ke2e411")
        );
    }
}
