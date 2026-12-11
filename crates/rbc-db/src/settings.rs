//! Settings, and the UI session each client saves.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

use crate::Db;

impl Db {
    /// Store a UI session (tabs, active workspace) for one client.
    pub fn save_session(&self, client: &str, payload: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO sessions (client, payload, updated)
                 VALUES (?1, ?2, unixepoch())",
                params![client, payload],
            )?;
            Ok(())
        })
    }

    /// How many sessions the v4 reset moved into `legacy_sessions`.
    ///
    /// The table is kept for one release: it is what the reset notice counts,
    /// and what a person can still recover their old tabs from.
    pub fn legacy_session_count(&self) -> Result<i64> {
        let conn = self.conn();
        Ok(conn.query_row("SELECT COUNT(*) FROM legacy_sessions", [], |row| row.get(0))?)
    }

    pub fn load_session(&self, client: &str) -> Result<Option<String>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT payload FROM sessions WHERE client = ?1",
                params![client],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// One setting, if it has been written.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        read_setting(&self.conn(), key)
    }

    /// One setting, storing what `make` returns first when it is missing or
    /// blank. Callers that race to set it all get the value that was stored.
    ///
    /// It takes the write lock even when the setting is there, so a caller
    /// that asks often reads it with [`Self::setting`] first.
    pub fn setting_or_insert_with(
        &self,
        key: &str,
        make: impl FnOnce() -> Result<String>,
    ) -> Result<String> {
        self.write(|tx| {
            if let Some(value) = read_setting(tx, key)?.filter(|value| !value.trim().is_empty()) {
                return Ok(value);
            }
            let value = make()?;
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![key, value],
            )?;
            Ok(value)
        })
    }

    pub fn settings(&self) -> Result<BTreeMap<String, String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.set_settings(&[(key, Some(value))])
    }

    /// Remove a setting row entirely (no empty-string tombstone).
    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.set_settings(&[(key, None)])
    }

    /// Write several settings together, all or none: a value stores its key,
    /// `None` removes the row.
    pub fn set_settings(&self, changes: &[(&str, Option<&str>)]) -> Result<()> {
        self.write(|tx| {
            for (key, value) in changes {
                match value {
                    Some(value) => tx.execute(
                        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                        params![key, value],
                    )?,
                    None => tx.execute("DELETE FROM settings WHERE key = ?1", params![key])?,
                };
            }
            Ok(())
        })
    }
}

pub(crate) fn read_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}
