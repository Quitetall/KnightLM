//! Named collections of games.

use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{Db, Refusal};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub games: i64,
}

impl Db {
    pub fn collections(&self) -> Result<Vec<Collection>> {
        let conn = self.conn();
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
        let name = collection_name(name)?;
        self.write(|tx| {
            let renamed = tx
                .execute(
                    "UPDATE collections SET name = ?2 WHERE id = ?1",
                    params![id, name],
                )
                .map_err(|e| collection_name_taken(e, name))?;
            Ok(renamed > 0)
        })
    }

    pub fn delete_collection(&self, id: i64) -> Result<bool> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM collection_games WHERE collection_id = ?1",
                params![id],
            )?;
            let removed = tx.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
            Ok(removed > 0)
        })
    }

    pub fn create_collection(&self, name: &str, description: Option<&str>) -> Result<Collection> {
        let name = collection_name(name)?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO collections (name, description) VALUES (?1, ?2)",
                params![name, description],
            )
            .map_err(|e| collection_name_taken(e, name))?;
            Ok(Collection {
                id: tx.last_insert_rowid(),
                name: name.to_owned(),
                description: description.map(str::to_owned),
                games: 0,
            })
        })
    }

    pub fn add_to_collection(&self, collection_id: i64, game_id: i64) -> Result<()> {
        self.write(|tx| {
            let both_exist: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM collections WHERE id = ?1)
                    AND EXISTS(SELECT 1 FROM games WHERE id = ?2)",
                params![collection_id, game_id],
                |row| row.get(0),
            )?;
            anyhow::ensure!(
                both_exist,
                Refusal::NotFound("no such collection or game".into())
            );
            tx.execute(
                "INSERT OR IGNORE INTO collection_games (collection_id, game_id) VALUES (?1, ?2)",
                params![collection_id, game_id],
            )?;
            Ok(())
        })
    }
}

/// A collection's name as it is stored.
fn collection_name(name: &str) -> Result<&str> {
    let name = name.trim();
    anyhow::ensure!(
        !name.is_empty(),
        Refusal::Invalid("a collection needs a name".into())
    );
    Ok(name)
}

/// The name is the only constraint a write to `collections` can break.
fn collection_name_taken(error: rusqlite::Error, name: &str) -> anyhow::Error {
    if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
        Refusal::Conflict(format!("a collection named \"{name}\" already exists")).into()
    } else {
        error.into()
    }
}
