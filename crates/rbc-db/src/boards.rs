//! Boards, in a workspace or a study chapter.
//!
//! Every write that changes board content is revision-checked. Locked or
//! published content returns `copy_required`; the caller must copy it.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::fmt;
use uuid::Uuid;

use crate::refusal::not_found;
use crate::{Db, NOW, Refusal};
use rbc_wire::{Board, BoardRevision};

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

/// The variant a board plays, read from where it starts: Chess960 when the
/// start position needs Chess960 castling, standard chess otherwise.
fn variant_of(start_fen: &str) -> &'static str {
    match knightlm_core::state::parse_chess(start_fen) {
        Ok((_, shakmaty::CastlingMode::Chess960)) => "chess960",
        _ => "standard",
    }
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
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'mutable', 'draft',
                             ?8, '{{}}', {NOW}, {NOW})"
        ),
        params![
            id,
            parent_kind,
            parent_id,
            kind,
            title,
            variant_of(start_fen),
            start_fen,
            content_json
        ],
    )?;
    keep_revision(conn, &id, 1, content_json, None)?;
    read_board(conn, &id)?.context("board just inserted")
}

/// Keep revision `revision` of a board with who made it. Kept revisions are
/// never changed or pruned: they are the board's history.
fn keep_revision(
    conn: &Connection,
    id: &str,
    revision: i64,
    content_json: &str,
    actor: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO board_revisions (board_id, revision, content_json, actor, created)
         VALUES (?1, ?2, ?3, ?4, CAST(strftime('%s','now') AS INTEGER))",
        params![id, revision, content_json, actor],
    )?;
    Ok(())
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
    keep_revision(tx, id, next, content_json, actor)?;
    read_board(tx, id)?.ok_or_else(|| BoardWriteError::NotFound(id.to_owned()))
}

/// A copy of `board` (as given: its content and revision may be an older
/// one) under a parent, a new board at revision 1 that names its source.
fn insert_copy(
    tx: &Connection,
    board: Board,
    parent_kind: Option<&str>,
    parent_id: Option<&str>,
    title: Option<&str>,
) -> Result<Board> {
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
    keep_revision(tx, &new_id, 1, &board.content_json, None)?;
    read_board(tx, &new_id)?.context("copied board just inserted")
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
            insert_copy(tx, board, parent_kind, parent_id, title)
        })
    }

    /// The board's kept revisions, newest first, without their content.
    pub fn board_revisions(&self, id: &str) -> Result<Vec<BoardRevision>> {
        let conn = self.conn();
        anyhow::ensure!(read_board(&conn, id)?.is_some(), not_found("board", id));
        let mut stmt = conn.prepare(
            "SELECT revision, actor, created FROM board_revisions
             WHERE board_id = ?1 ORDER BY revision DESC",
        )?;
        let rows = stmt
            .query_map(params![id], |row| {
                Ok(BoardRevision {
                    revision: row.get(0)?,
                    actor: row.get(1)?,
                    created: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// A new board beside board `id` holding what its revision `revision`
    /// held. The board and its history are left as they are.
    pub fn copy_board_revision(&self, id: &str, revision: i64, title: &str) -> Result<Board> {
        self.write(|tx| {
            let mut board = read_board(tx, id)?.ok_or_else(|| not_found("board", id))?;
            board.content_json = tx
                .query_row(
                    "SELECT content_json FROM board_revisions WHERE board_id = ?1 AND revision = ?2",
                    params![id, revision],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| {
                    Refusal::NotFound(format!("board {id} has no revision {revision}"))
                })?;
            board.revision = revision;
            insert_copy(tx, board, None, None, Some(title))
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

#[cfg(test)]
mod tests {
    use crate::Db;
    use knightlm_core::state::START_FEN;

    #[test]
    fn a_board_takes_its_variant_from_its_start_position() {
        let db = Db::open_memory().unwrap();
        let ws = db.create_workspace("W", "analysis").unwrap();
        let board = |fen: &str| {
            db.create_board("workspace", &ws.id, "analysis", "B", fen, "")
                .unwrap()
        };
        let chess960 = board("bqnbrkrn/pppppppp/8/8/8/8/PPPPPPPP/BQNBRKRN w KQkq - 0 1");
        assert_eq!(chess960.variant, "chess960");
        assert_eq!(db.board(&chess960.id).unwrap().unwrap().variant, "chess960");
        assert_eq!(board(START_FEN).variant, "standard");
        assert_eq!(board("8/8/8/8/8/2k5/5R2/7K w - - 0 1").variant, "standard");
        let copy = db.copy_board(&chess960.id, None, None, None).unwrap();
        assert_eq!(copy.variant, "chess960", "a copy keeps it");
    }

    #[test]
    fn a_boards_history_lists_every_revision_and_an_old_one_opens_as_a_copy() {
        let db = Db::open_memory().unwrap();
        let ws = db.create_workspace("W", "analysis").unwrap();
        let board = db
            .create_board(
                "workspace",
                &ws.id,
                "analysis",
                "B",
                START_FEN,
                r#"{"moves":[]}"#,
            )
            .unwrap();
        db.update_board_content(&board.id, 1, r#"{"moves":["e4"]}"#, Some("person"))
            .unwrap();
        db.update_board_content(&board.id, 2, r#"{"moves":["e4","e5"]}"#, Some("assistant"))
            .unwrap();

        let history = db.board_revisions(&board.id).unwrap();
        let shown: Vec<_> = history
            .iter()
            .map(|row| (row.revision, row.actor.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [(3, Some("assistant")), (2, Some("person")), (1, None)]
        );

        let copy = db.copy_board_revision(&board.id, 2, "B at r2").unwrap();
        assert_eq!(copy.content_json, r#"{"moves":["e4"]}"#);
        assert_eq!((copy.revision, copy.title.as_str()), (1, "B at r2"));
        assert_eq!(copy.parent_id, ws.id);
        assert!(copy.metadata_json.contains(r#""copied_revision":2"#));
        let original = db.board(&board.id).unwrap().unwrap();
        assert_eq!(original.revision, 3, "the original is not rewritten");
        assert_eq!(db.board_revisions(&board.id).unwrap().len(), 3);
        assert_eq!(db.board_revisions(&copy.id).unwrap().len(), 1);

        let missing = db.copy_board_revision(&board.id, 9, "X").unwrap_err();
        assert!(matches!(
            missing.downcast::<crate::Refusal>().unwrap(),
            crate::Refusal::NotFound(_)
        ));
        assert!(db.board_revisions("nope").is_err());
    }
}
