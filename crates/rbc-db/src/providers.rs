//! Configured model providers.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Db, NOW, Refusal};

// A row here is configuration, never a secret: `key_ref` names an environment
// variable or a keyring entry, and the value is resolved at call time.

/// One configured provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderRow {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub base_url: String,
    pub key_ref: Option<String>,
    pub models_json: String,
    pub created: i64,
    pub updated: i64,
}

/// Labels are unique; the person is told which one is taken.
fn label_taken(error: rusqlite::Error, label: &str) -> anyhow::Error {
    if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
        Refusal::Conflict(format!("a provider labelled `{label}` already exists")).into()
    } else {
        error.into()
    }
}

const PROVIDER_COLUMNS: &str = "id, label, kind, base_url, key_ref, models_json, created, updated";

fn provider_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProviderRow> {
    Ok(ProviderRow {
        id: row.get(0)?,
        label: row.get(1)?,
        kind: row.get(2)?,
        base_url: row.get(3)?,
        key_ref: row.get(4)?,
        models_json: row.get(5)?,
        created: row.get(6)?,
        updated: row.get(7)?,
    })
}

fn read_provider(conn: &Connection, id: &str) -> Result<Option<ProviderRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = ?1"),
            params![id],
            provider_row,
        )
        .optional()?)
}

impl Db {
    pub fn list_providers(&self) -> Result<Vec<ProviderRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {PROVIDER_COLUMNS} FROM providers ORDER BY label COLLATE NOCASE"
        ))?;
        let rows = stmt
            .query_map([], provider_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn provider(&self, id: &str) -> Result<Option<ProviderRow>> {
        read_provider(&self.conn(), id)
    }

    pub fn add_provider(
        &self,
        label: &str,
        kind: &str,
        base_url: &str,
        key_ref: Option<&str>,
    ) -> Result<ProviderRow> {
        let id = Uuid::new_v4().to_string();
        self.write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO providers (id, label, kind, base_url, key_ref, created, updated)
                     VALUES (?1, ?2, ?3, ?4, ?5, {NOW}, {NOW})"
                ),
                params![id, label, kind, base_url, key_ref],
            )
            .map_err(|e| label_taken(e, label))?;
            read_provider(tx, &id)?.context("provider just inserted")
        })
    }

    /// Change the fields given and keep the rest as they are now.
    pub fn update_provider(
        &self,
        id: &str,
        label: Option<&str>,
        base_url: Option<&str>,
        key_ref: Option<Option<&str>>,
    ) -> Result<Option<ProviderRow>> {
        self.write(|tx| {
            let Some(current) = read_provider(tx, id)? else {
                return Ok(None);
            };
            let label = label.unwrap_or(&current.label);
            let base_url = base_url.unwrap_or(&current.base_url);
            let key_ref = key_ref.unwrap_or(current.key_ref.as_deref());
            tx.execute(
                &format!(
                    "UPDATE providers SET label = ?2, base_url = ?3, key_ref = ?4, updated = {NOW}
                     WHERE id = ?1"
                ),
                params![id, label, base_url, key_ref],
            )
            .map_err(|e| label_taken(e, label))?;
            read_provider(tx, id)
        })
    }

    /// Store the cards of the models an endpoint reported.
    pub fn set_provider_models(&self, id: &str, models_json: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                &format!("UPDATE providers SET models_json = ?2, updated = {NOW} WHERE id = ?1"),
                params![id, models_json],
            )?;
            Ok(())
        })
    }

    /// Record what kind of server a provider is (`openai_compatible`, `knightlm`).
    /// `kind` is free text in the table, so a new kind needs no migration.
    pub fn set_provider_kind(&self, id: &str, kind: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                &format!("UPDATE providers SET kind = ?2, updated = {NOW} WHERE id = ?1"),
                params![id, kind],
            )?;
            Ok(())
        })
    }

    pub fn delete_provider(&self, id: &str) -> Result<bool> {
        self.write(|tx| Ok(tx.execute("DELETE FROM providers WHERE id = ?1", [id])? > 0))
    }
}
