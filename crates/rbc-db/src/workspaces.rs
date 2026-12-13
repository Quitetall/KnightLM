//! Workspaces: the sets of boards a person works in.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::refusal::not_found;
use crate::{Db, NOW, Refusal};
use rbc_wire::Workspace;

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

    /// Closed workspaces that still hold boards, the most recently closed
    /// first: the ones worth reopening.
    pub fn archived_workspaces(&self) -> Result<Vec<Workspace>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, title, kind, position, active_board_id, created, updated, archived
             FROM workspaces w WHERE archived = 1 AND EXISTS
                 (SELECT 1 FROM boards b WHERE b.parent_kind = 'workspace' AND b.parent_id = w.id)
             ORDER BY updated DESC, rowid DESC",
        )?;
        let rows = stmt
            .query_map([], workspace_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn rename_workspace(&self, id: &str, title: &str) -> Result<Workspace> {
        let title = title.trim();
        anyhow::ensure!(
            !title.is_empty(),
            Refusal::Invalid("a workspace needs a title".into())
        );
        self.change_workspace(
            id,
            &format!("UPDATE workspaces SET title = ?2, updated = {NOW} WHERE id = ?1"),
            title,
        )
    }

    /// Close (archive) or reopen a workspace. Its boards are untouched either way.
    pub fn set_workspace_archived(&self, id: &str, archived: bool) -> Result<Workspace> {
        self.change_workspace(
            id,
            &format!("UPDATE workspaces SET archived = ?2, updated = {NOW} WHERE id = ?1"),
            i64::from(archived),
        )
    }

    fn change_workspace(
        &self,
        id: &str,
        sql: &str,
        value: impl rusqlite::ToSql,
    ) -> Result<Workspace> {
        self.write(|tx| {
            if tx.execute(sql, params![id, value])? == 0 {
                anyhow::bail!(not_found("workspace", id));
            }
            read_workspace(tx, id)?.context("workspace just updated")
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Db, Refusal};
    use knightlm_core::state::START_FEN;

    fn refusal(error: anyhow::Error) -> Refusal {
        error.downcast::<Refusal>().expect("a refusal")
    }

    #[test]
    fn a_renamed_workspace_keeps_its_new_title() {
        let db = Db::open_memory().unwrap();
        let ws = db.create_workspace("Old", "analysis").unwrap();
        assert_eq!(db.rename_workspace(&ws.id, "  New ").unwrap().title, "New");
        assert_eq!(db.workspace(&ws.id).unwrap().unwrap().title, "New");
        assert!(matches!(
            refusal(db.rename_workspace(&ws.id, " ").unwrap_err()),
            Refusal::Invalid(_)
        ));
        assert!(matches!(
            refusal(db.rename_workspace("nope", "X").unwrap_err()),
            Refusal::NotFound(_)
        ));
    }

    #[test]
    fn closing_a_workspace_keeps_its_boards_and_lists_it_until_reopened() {
        let db = Db::open_memory().unwrap();
        let ws = db.create_workspace("Prep", "analysis").unwrap();
        let empty = db.create_workspace("Empty", "database").unwrap();
        let board = db
            .create_board("workspace", &ws.id, "analysis", "B", START_FEN, "{}")
            .unwrap();
        db.set_workspace_archived(&ws.id, true).unwrap();
        db.set_workspace_archived(&empty.id, true).unwrap();

        let open: Vec<_> = db.workspaces(false).unwrap();
        assert!(open.is_empty(), "closed workspaces are not open ones");
        let archived: Vec<_> = db
            .archived_workspaces()
            .unwrap()
            .into_iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(
            archived,
            vec![ws.id.clone()],
            "only one with boards is offered"
        );
        assert_eq!(db.boards("workspace", &ws.id).unwrap()[0].id, board.id);

        db.set_workspace_archived(&ws.id, false).unwrap();
        assert!(db.archived_workspaces().unwrap().is_empty());
        assert_eq!(db.workspaces(false).unwrap()[0].id, ws.id);
        assert!(matches!(
            refusal(db.set_workspace_archived("nope", true).unwrap_err()),
            Refusal::NotFound(_)
        ));
    }
}
