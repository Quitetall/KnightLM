//! Boards, in a workspace or a study chapter.
//!
//! Every write that changes board content is revision-checked. Locked or
//! published content returns `copy_required`; the caller must copy it.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt;
use uuid::Uuid;

use crate::refusal::not_found;
use crate::{Db, NOW, Refusal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardWriteError {
    NotFound(String),
    Conflict { current: i64 },
    CopyRequired,
    Db(String),
}

impl fmt::Display for BoardWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "board {id} not found"),
            Self::Conflict { current } => {
                write!(f, "board revision conflict (current {current})")
            }
            Self::CopyRequired => write!(f, "board is locked or published; copy it to edit"),
            Self::Db(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for BoardWriteError {}

impl From<rusqlite::Error> for BoardWriteError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Db(value.to_string())
    }
}

impl From<anyhow::Error> for BoardWriteError {
    fn from(value: anyhow::Error) -> Self {
        Self::Db(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    pub parent_kind: String,
    pub parent_id: String,
    pub kind: String,
    pub title: String,
    pub variant: String,
    pub start_fen: String,
    pub revision: i64,
    pub mutability: String,
    pub lifecycle: String,
    pub content_json: String,
    pub metadata_json: String,
    pub created: i64,
    pub updated: i64,
}

fn board_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Board> {
    Ok(Board {
        id: row.get(0)?,
        parent_kind: row.get(1)?,
        parent_id: row.get(2)?,
        kind: row.get(3)?,
        title: row.get(4)?,
        variant: row.get(5)?,
        start_fen: row.get(6)?,
        revision: row.get(7)?,
        mutability: row.get(8)?,
        lifecycle: row.get(9)?,
        content_json: row.get(10)?,
        metadata_json: row.get(11)?,
        created: row.get(12)?,
        updated: row.get(13)?,
    })
}

const BOARD_COLUMNS: &str = "id, parent_kind, parent_id, kind, title, variant, start_fen, \
    revision, mutability, lifecycle, content_json, metadata_json, created, updated";

pub(crate) fn insert_board(
    conn: &Connection,
    parent_kind: &str,
    parent_id: &str,
    kind: &str,
    title: &str,
    start_fen: &str,
    content_json: &str,
) -> Result<Board> {
    let id = Uuid::new_v4().to_string();
    conn.execute(
        &format!(
            "INSERT INTO boards
                     (id, parent_kind, parent_id, kind, title, variant, start_fen,
                      revision, mutability, lifecycle, content_json, metadata_json,
                      created, updated)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'standard', ?6, 1, 'mutable', 'draft',
                             ?7, '{{}}', {NOW}, {NOW})"
        ),
        params![
            id,
            parent_kind,
            parent_id,
            kind,
            title,
            start_fen,
            content_json
        ],
    )?;
    read_board(conn, &id)?.context("board just inserted")
}

pub(crate) fn read_board(conn: &Connection, id: &str) -> Result<Option<Board>> {
    Ok(conn
        .query_row(
            &format!("SELECT {BOARD_COLUMNS} FROM boards WHERE id = ?1"),
            params![id],
            board_row,
        )
        .optional()?)
}

pub(crate) fn read_boards(
    conn: &Connection,
    parent_kind: &str,
    parent_id: &str,
) -> Result<Vec<Board>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {BOARD_COLUMNS} FROM boards
             WHERE parent_kind = ?1 AND parent_id = ?2 ORDER BY created, rowid"
    ))?;
    let rows = stmt
        .query_map(params![parent_kind, parent_id], board_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn published_chapter(
    conn: &Connection,
    parent_kind: &str,
    parent_id: &str,
) -> rusqlite::Result<bool> {
    if parent_kind != "study_chapter" {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM study_chapters c JOIN studies s ON s.id = c.study_id
         WHERE c.id = ?1 AND s.lifecycle = 'published')",
        params![parent_id],
        |row| row.get(0),
    )
}

/// The board, if the caller may write to it: it exists, nothing freezes it or the
/// parent it is moving to, and it is still at the revision the caller read.
fn writable_board(
    conn: &Connection,
    id: &str,
    expected_revision: i64,
    new_parent: Option<(&str, &str)>,
) -> std::result::Result<Board, BoardWriteError> {
    let board = read_board(conn, id)?.ok_or_else(|| BoardWriteError::NotFound(id.to_owned()))?;
    if board.mutability == "locked"
        || board.lifecycle == "published"
        || published_chapter(conn, &board.parent_kind, &board.parent_id)?
        || new_parent.map_or(Ok(false), |(kind, id)| published_chapter(conn, kind, id))?
    {
        return Err(BoardWriteError::CopyRequired);
    }
    if board.revision != expected_revision {
        return Err(BoardWriteError::Conflict {
            current: board.revision,
        });
    }
    Ok(board)
}

/// Store new content on a board read at `expected_revision`, as its next
/// revision, and keep that revision with who made it.
pub(crate) fn store_content(
    tx: &Connection,
    id: &str,
    expected_revision: i64,
    content_json: &str,
    actor: Option<&str>,
) -> std::result::Result<Board, BoardWriteError> {
    let next = writable_board(tx, id, expected_revision, None)?.revision + 1;
    tx.execute(
        "UPDATE boards SET content_json = ?1, revision = ?2,
         updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?3",
        params![content_json, next, id],
    )?;
    tx.execute(
        "INSERT INTO board_revisions (board_id, revision, content_json, actor, created)
         VALUES (?1, ?2, ?3, ?4, CAST(strftime('%s','now') AS INTEGER))",
        params![id, next, content_json, actor],
    )?;
    read_board(tx, id)?.ok_or_else(|| BoardWriteError::NotFound(id.to_owned()))
}

impl Db {
    pub fn create_board(
        &self,
        parent_kind: &str,
        parent_id: &str,
        kind: &str,
        title: &str,
        start_fen: &str,
        content_json: &str,
    ) -> Result<Board> {
        self.write(|tx| {
            anyhow::ensure!(
                !published_chapter(tx, parent_kind, parent_id)?,
                Refusal::Invalid("published study is read-only".into())
            );
            insert_board(
                tx,
                parent_kind,
                parent_id,
                kind,
                title,
                start_fen,
                content_json,
            )
        })
    }

    pub fn board(&self, id: &str) -> Result<Option<Board>> {
        read_board(&self.conn(), id)
    }

    pub fn boards(&self, parent_kind: &str, parent_id: &str) -> Result<Vec<Board>> {
        let conn = self.conn();
        read_boards(&conn, parent_kind, parent_id)
    }

    pub fn update_board_content(
        &self,
        id: &str,
        expected_revision: i64,
        content_json: &str,
        actor: Option<&str>,
    ) -> std::result::Result<Board, BoardWriteError> {
        self.write(|tx| store_content(tx, id, expected_revision, content_json, actor))
    }

    pub fn copy_board(
        &self,
        id: &str,
        parent_kind: Option<&str>,
        parent_id: Option<&str>,
        title: Option<&str>,
    ) -> Result<Board> {
        self.write(|tx| {
            let board = read_board(tx, id)?.ok_or_else(|| not_found("board", id))?;
            let new_id = Uuid::new_v4().to_string();
            let mut metadata: serde_json::Value =
                serde_json::from_str(&board.metadata_json).unwrap_or_else(|_| json!({}));
            if let Some(object) = metadata.as_object_mut() {
                object.insert("copied_from".into(), json!(board.id));
                object.insert("copied_revision".into(), json!(board.revision));
            }
            let parent_kind = parent_kind.unwrap_or(&board.parent_kind);
            let parent_id = parent_id.unwrap_or(&board.parent_id);
            let title = title.unwrap_or(&board.title);
            anyhow::ensure!(
                !published_chapter(tx, parent_kind, parent_id)?,
                Refusal::Invalid("published study is read-only; copy to a draft workspace".into())
            );
            tx.execute(
                &format!(
                    "INSERT INTO boards
                     (id, parent_kind, parent_id, kind, title, variant, start_fen,
                      revision, mutability, lifecycle, content_json, metadata_json,
                      created, updated)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'mutable', 'draft', ?8, ?9,
                             {NOW}, {NOW})"
                ),
                params![
                    new_id,
                    parent_kind,
                    parent_id,
                    board.kind,
                    title,
                    board.variant,
                    board.start_fen,
                    board.content_json,
                    metadata.to_string()
                ],
            )?;
            read_board(tx, &new_id)?.context("copied board just inserted")
        })
    }

    pub fn set_board_mutability(&self, id: &str, mutability: &str) -> Result<Board> {
        anyhow::ensure!(
            matches!(mutability, "mutable" | "locked"),
            Refusal::Invalid("mutability must be mutable or locked".into())
        );
        self.write(|tx| {
            let board = read_board(tx, id)?.ok_or_else(|| not_found("board", id))?;
            anyhow::ensure!(
                !published_chapter(tx, &board.parent_kind, &board.parent_id)?,
                Refusal::Invalid("published study is read-only; copy the board to edit it".into())
            );
            tx.execute(
                "UPDATE boards SET mutability = ?1,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?2",
                params![mutability, id],
            )?;
            read_board(tx, id)?.context("board just updated")
        })
    }

    pub fn reparent_board(
        &self,
        id: &str,
        parent_kind: &str,
        parent_id: &str,
        expected_revision: i64,
    ) -> std::result::Result<Board, BoardWriteError> {
        self.write(|tx| {
            let board = writable_board(tx, id, expected_revision, Some((parent_kind, parent_id)))?;
            tx.execute(
                "UPDATE boards SET parent_kind = ?1, parent_id = ?2, revision = ?3,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?4",
                params![parent_kind, parent_id, board.revision + 1, id],
            )?;
            read_board(tx, id)?.ok_or_else(|| BoardWriteError::NotFound(id.to_owned()))
        })
    }
}
