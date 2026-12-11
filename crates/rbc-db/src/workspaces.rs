//! Workspaces: the sets of boards a person works in.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Db, NOW};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub position: i64,
    pub active_board_id: Option<String>,
    pub created: i64,
    pub updated: i64,
    pub archived: bool,
}

fn workspace_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Workspace> {
    Ok(Workspace {
        id: row.get(0)?,
        title: row.get(1)?,
        kind: row.get(2)?,
        position: row.get(3)?,
        active_board_id: row.get(4)?,
        created: row.get(5)?,
        updated: row.get(6)?,
        archived: row.get::<_, i64>(7)? != 0,
    })
}

fn read_workspace(conn: &Connection, id: &str) -> Result<Option<Workspace>> {
    Ok(conn
        .query_row(
            "SELECT id, title, kind, position, active_board_id, created, updated, archived
             FROM workspaces WHERE id = ?1",
            params![id],
            workspace_row,
        )
        .optional()?)
}

impl Db {
    pub fn create_workspace(&self, title: &str, kind: &str) -> Result<Workspace> {
        let id = Uuid::new_v4().to_string();
        self.write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO workspaces (id, title, kind, position, active_board_id,
                     created, updated, archived)
                     VALUES (?1, ?2, ?3,
                             (SELECT COALESCE(MAX(position), -1) + 1 FROM workspaces),
                             NULL, {NOW}, {NOW}, 0)"
                ),
                params![id, title, kind],
            )?;
            read_workspace(tx, &id)?.context("workspace just inserted")
        })
    }

    pub fn workspace(&self, id: &str) -> Result<Option<Workspace>> {
        read_workspace(&self.conn(), id)
    }

    pub fn workspaces(&self, include_archived: bool) -> Result<Vec<Workspace>> {
        let conn = self.conn();
        let sql = if include_archived {
            "SELECT id, title, kind, position, active_board_id, created, updated, archived
             FROM workspaces ORDER BY position, created"
        } else {
            "SELECT id, title, kind, position, active_board_id, created, updated, archived
             FROM workspaces WHERE archived = 0 ORDER BY position, created"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt
            .query_map([], workspace_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
