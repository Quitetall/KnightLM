//! Comments, NAGs and shapes on the moves of a stored game.

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::Db;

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

impl Db {
    /// One annotation per node: saving again replaces the previous one.
    /// A node is identified by its tree path when given, otherwise by ply.
    /// `None` when there is no such game.
    pub fn add_annotation(&self, input: &AnnotationInput) -> Result<Option<i64>> {
        self.write(|tx| {
            let game: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM games WHERE id = ?1)",
                [input.game_id],
                |row| row.get(0),
            )?;
            if !game {
                return Ok(None);
            }
            match input.path.as_deref().filter(|p| !p.is_empty()) {
                Some(path) => tx.execute(
                    "DELETE FROM annotations WHERE game_id = ?1 AND path = ?2",
                    params![input.game_id, path],
                )?,
                None => tx.execute(
                    "DELETE FROM annotations WHERE game_id = ?1 AND ply = ?2
                     AND (path IS NULL OR path = '')",
                    params![input.game_id, input.ply],
                )?,
            };
            tx.execute(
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
            Ok(Some(tx.last_insert_rowid()))
        })
    }

    pub fn annotations(&self, game_id: i64) -> Result<Vec<Annotation>> {
        let conn = self.conn();
        game_annotations(&conn, game_id)
    }
}

pub(crate) fn game_annotations(conn: &Connection, game_id: i64) -> Result<Vec<Annotation>> {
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
