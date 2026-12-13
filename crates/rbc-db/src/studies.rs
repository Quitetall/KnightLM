//! Studies: chapters of boards and notes, published as versions, branched and
//! copied as drafts, and each reader's progress through them.

use anyhow::{Context, Result};
use knightlm_core::state::START_FEN;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::boards::{insert_board, read_board, read_boards, store_content};
use crate::compare::end_comparison_with;
use crate::refusal::not_found;
use crate::study_pgn::board_game;
use crate::{Db, NOW, Refusal};
use rbc_wire::Board;
use rbc_wire::{Chapter, PracticeRun, Study, StudyProgress, StudyVersion, StudyVersionSummary};

/// A study as an import brings it, written whole by [`Db::import_study`].
#[derive(Debug, Clone)]
pub struct NewStudy {
    pub title: String,
    pub description_md: String,
    pub tags: Vec<String>,
    /// The study's metadata object, as [`Study::metadata_json`] holds it.
    pub metadata_json: String,
    pub chapters: Vec<NewChapter>,
}

#[derive(Debug, Clone)]
pub struct NewChapter {
    pub title: String,
    pub notes_md: String,
    /// The chapter's boards, in order. A chapter given none gets an empty one
    /// at the start position: every chapter shows a board.
    pub boards: Vec<NewBoard>,
    /// Which of `boards` is the chapter's primary.
    pub primary: usize,
}

#[derive(Debug, Clone)]
pub struct NewBoard {
    pub title: String,
    /// `standard` or `chess960`.
    pub variant: String,
    pub start_fen: String,
    pub content_json: String,
}

impl NewBoard {
    /// An empty board from `start_fen`, in the variant that position is.
    fn empty(title: &str, start_fen: &str) -> Self {
        Self {
            title: title.to_owned(),
            variant: study_variant(start_fen).to_owned(),
            start_fen: start_fen.to_owned(),
            content_json: "{}".to_owned(),
        }
    }

    /// A copy of a stored board, for another chapter.
    fn copy_of(board: &Board) -> Self {
        Self {
            title: board.title.clone(),
            variant: board.variant.clone(),
            start_fen: board.start_fen.clone(),
            content_json: board.content_json.clone(),
        }
    }
}

/// `start_fen`, if a board can start there: a standard or Chess960 position.
/// Stored unchecked, a bad one leaves a board nobody can open.
fn playable(start_fen: &str) -> Result<()> {
    knightlm_core::state::parse_chess(start_fen)
        .map(drop)
        .map_err(|error| {
            Refusal::Invalid(format!("not a valid position ({error:#}): {start_fen}")).into()
        })
}

/// The variant a study board from `start_fen` is played in: Chess960 when the
/// position only reads with its castling rules, standard chess otherwise.
pub(crate) fn study_variant(start_fen: &str) -> &'static str {
    match knightlm_core::state::parse_chess(start_fen) {
        Ok((_, mode)) if mode.is_chess960() => "chess960",
        _ => "standard",
    }
}

fn study_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Study> {
    Ok(Study {
        id: row.get(0)?,
        title: row.get(1)?,
        description_md: row.get(2)?,
        lifecycle: row.get(3)?,
        current_version: row.get(4)?,
        tags_json: row.get(5)?,
        metadata_json: row.get(6)?,
        created: row.get(7)?,
        updated: row.get(8)?,
        locked: row.get::<_, i64>(9)? != 0,
    })
}

fn chapter_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chapter> {
    Ok(Chapter {
        id: row.get(0)?,
        study_id: row.get(1)?,
        ordinal: row.get(2)?,
        title: row.get(3)?,
        primary_board_id: row.get(4)?,
        board_ids_json: row.get(5)?,
        notes_md: row.get(6)?,
        metadata_json: row.get(7)?,
    })
}

fn progress_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StudyProgress> {
    Ok(StudyProgress {
        study_id: row.get(0)?,
        chapter_id: row.get(1)?,
        board_id: row.get(2)?,
        user: row.get(3)?,
        completed: row.get::<_, i64>(4)? != 0,
        attempts: row.get(5)?,
        score: row.get(6)?,
        hints: row.get(7)?,
        mastery: row.get(8)?,
        last_seen: row.get(9)?,
    })
}

fn version_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StudyVersion> {
    Ok(StudyVersion {
        id: row.get(0)?,
        study_id: row.get(1)?,
        version: row.get(2)?,
        bundle_json: row.get(3)?,
        created: row.get(4)?,
    })
}

const STUDY_COLUMNS: &str = "id, title, description_md, lifecycle, current_version, \
    tags_json, metadata_json, created, updated, locked";

const CHAPTER_COLUMNS: &str = "id, study_id, ordinal, title, primary_board_id, \
    board_ids_json, notes_md, metadata_json";

const VERSION_COLUMNS: &str = "id, study_id, version, bundle_json, created";

/// Store a board in a chapter; `kind` says whether it is the primary.
fn insert_study_board(
    tx: &Connection,
    chapter_id: &str,
    kind: &str,
    board: &NewBoard,
) -> Result<Board> {
    let mut stored = insert_board(
        tx,
        "study_chapter",
        chapter_id,
        kind,
        &board.title,
        &board.start_fen,
        &board.content_json,
    )?;
    // insert_board reads the variant from the start position alone; an imported
    // bundle can name another (a Chess960 game from the standard arrangement),
    // and the bundle's word is kept.
    if stored.variant != board.variant {
        tx.execute(
            "UPDATE boards SET variant = ?1 WHERE id = ?2",
            params![board.variant, stored.id],
        )?;
        stored.variant = board.variant.clone();
    }
    Ok(stored)
}

/// Add a chapter with its primary board at the end of a study.
fn insert_chapter(
    tx: &Connection,
    study_id: &str,
    title: &str,
    notes_md: &str,
    primary: &NewBoard,
) -> Result<(Chapter, Board)> {
    let chapter_id = Uuid::new_v4().to_string();
    let board = insert_study_board(tx, &chapter_id, "study_primary", primary)?;
    tx.execute(
        "INSERT INTO study_chapters
             (id, study_id, ordinal, title, primary_board_id, board_ids_json,
              notes_md, metadata_json)
             VALUES (?1, ?2,
                     (SELECT COALESCE(MAX(ordinal), 0) + 1 FROM study_chapters WHERE study_id = ?2),
                     ?3, ?4, ?5, ?6, '{}')",
        params![
            chapter_id,
            study_id,
            title,
            board.id,
            json!([board.id]).to_string(),
            notes_md
        ],
    )?;
    Ok((read_chapter(tx, study_id, &chapter_id)?, board))
}

/// Add a further board to a chapter.
fn insert_chapter_board(
    tx: &Connection,
    study_id: &str,
    chapter_id: &str,
    board: &NewBoard,
) -> Result<Board> {
    let chapter = read_chapter(tx, study_id, chapter_id)?;
    let board = insert_study_board(tx, chapter_id, "study_additional", board)?;
    let mut ids = chapter.board_ids();
    ids.push(board.id.clone());
    tx.execute(
        "UPDATE study_chapters SET board_ids_json = ?1 WHERE id = ?2",
        params![json!(ids).to_string(), chapter_id],
    )?;
    Ok(board)
}

fn insert_study(
    conn: &Connection,
    title: &str,
    description_md: &str,
    tags_json: &str,
    metadata_json: &str,
) -> Result<Study> {
    let id = Uuid::new_v4().to_string();
    conn.execute(
        &format!(
            "INSERT INTO studies
                 (id, title, description_md, lifecycle, current_version, tags_json,
                  metadata_json, created, updated)
                 VALUES (?1, ?2, ?3, 'draft', 1, ?4, ?5, {NOW}, {NOW})"
        ),
        params![id, title, description_md, tags_json, metadata_json],
    )?;
    read_study(conn, &id)?.context("study just inserted")
}

/// A chapter with the boards it shows or owns, as a published bundle holds them.
#[derive(Serialize, Deserialize)]
struct ChapterContent {
    chapter: Chapter,
    boards: Vec<Board>,
}

/// The boards a chapter owns, then the ones it only shows.
fn read_chapter_boards(conn: &Connection, chapter: &Chapter) -> Result<Vec<Board>> {
    let mut boards = read_boards(conn, "study_chapter", &chapter.id)?;
    for id in chapter.board_ids() {
        if boards.iter().all(|board| board.id != id) {
            boards.extend(read_board(conn, &id)?);
        }
    }
    Ok(boards)
}

fn study_content(conn: &Connection, study_id: &str) -> Result<Vec<ChapterContent>> {
    read_chapters(conn, study_id)?
        .into_iter()
        .map(|chapter| {
            let boards = read_chapter_boards(conn, &chapter)?;
            Ok(ChapterContent { chapter, boards })
        })
        .collect()
}

/// A new draft with copies of these chapters. The boards are copied, not shared:
/// a published chapter's boards are read-only, and a draft must be editable.
fn clone_study(
    tx: &Connection,
    title: &str,
    description_md: &str,
    tags_json: &str,
    metadata_json: &str,
    chapters: &[ChapterContent],
) -> Result<Study> {
    let study = insert_study(tx, title, description_md, tags_json, metadata_json)?;
    for content in chapters {
        let chapter = &content.chapter;
        let mut ids = vec![chapter.primary_board_id.clone()];
        ids.extend(chapter.board_ids());
        ids.extend(content.boards.iter().map(|board| board.id.clone()));
        let mut boards: Vec<Board> = Vec::new();
        for id in ids {
            if boards.iter().any(|board| board.id == id) {
                continue;
            }
            // Older versions hold a duplicated chapter's boards only under the
            // original chapter, or not at all once that one was deleted.
            let held = chapters
                .iter()
                .flat_map(|content| &content.boards)
                .find(|board| board.id == id);
            match held {
                Some(board) => boards.push(board.clone()),
                None => boards.extend(read_board(tx, &id)?),
            }
        }
        let mut boards = boards.iter().map(NewBoard::copy_of);
        let primary = boards
            .next()
            .unwrap_or_else(|| NewBoard::empty(&chapter.title, START_FEN));
        let (copy, _) = insert_chapter(tx, &study.id, &chapter.title, &chapter.notes_md, &primary)?;
        for board in boards {
            insert_chapter_board(tx, &study.id, &copy.id, &board)?;
        }
    }
    Ok(study)
}

pub(crate) fn read_study(conn: &Connection, id: &str) -> Result<Option<Study>> {
    Ok(conn
        .query_row(
            &format!("SELECT {STUDY_COLUMNS} FROM studies WHERE id = ?1"),
            params![id],
            study_row,
        )
        .optional()?)
}

fn read_chapters(conn: &Connection, study_id: &str) -> Result<Vec<Chapter>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {CHAPTER_COLUMNS} FROM study_chapters
             WHERE study_id = ?1 ORDER BY ordinal, rowid"
    ))?;
    Ok(stmt
        .query_map(params![study_id], chapter_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn read_chapter(conn: &Connection, study_id: &str, chapter_id: &str) -> Result<Chapter> {
    conn.query_row(
        &format!("SELECT {CHAPTER_COLUMNS} FROM study_chapters WHERE id = ?1 AND study_id = ?2"),
        params![chapter_id, study_id],
        chapter_row,
    )
    .optional()?
    .ok_or_else(|| Refusal::NotFound(format!("no chapter {chapter_id} in study {study_id}")).into())
}

/// Whether `board`, shown by a chapter of `study_id`, is that study's alone: a
/// chapter of it holds the board, or lists it while the chapter that held it
/// is gone, and no other study's chapters or versions name it.
fn only_in_study(conn: &Connection, study_id: &str, board: &Board) -> Result<bool> {
    if board.parent_kind != "study_chapter" {
        return Ok(false);
    }
    let holder: Option<String> = conn
        .query_row(
            "SELECT study_id FROM study_chapters WHERE id = ?1",
            params![board.parent_id],
            |row| row.get(0),
        )
        .optional()?;
    if holder.is_some_and(|holder| holder != study_id) {
        return Ok(false);
    }
    let named_elsewhere: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM study_chapters WHERE study_id != ?1
                 AND (primary_board_id = ?2 OR instr(board_ids_json, ?2) > 0))
             OR EXISTS (SELECT 1 FROM study_versions WHERE study_id != ?1
                 AND instr(bundle_json, ?2) > 0)",
        params![study_id, board.id],
        |row| row.get(0),
    )?;
    Ok(!named_elsewhere)
}

/// The study, if it may be edited now. Every write to a study's fields and
/// chapters asks here under the write's own lock, whoever is writing. Writes to
/// the boards in its chapters do not.
fn editable_study(conn: &Connection, id: &str) -> Result<Study> {
    let study = read_study(conn, id)?.ok_or_else(|| not_found("study", id))?;
    anyhow::ensure!(
        !study.locked,
        Refusal::Invalid("study is locked; unlock it to edit it".into())
    );
    anyhow::ensure!(
        study.lifecycle != "published",
        Refusal::Invalid("published study is read-only; branch a draft to edit it".into())
    );
    Ok(study)
}

impl Db {
    /// Every board a chapter shows. [`Self::boards`] misses those of a duplicated
    /// chapter, which belong to the original one.
    pub fn chapter_boards(&self, chapter: &Chapter) -> Result<Vec<Board>> {
        read_chapter_boards(&self.conn(), chapter)
    }

    pub fn create_study(&self, title: &str, description_md: &str) -> Result<Study> {
        self.write(|tx| insert_study(tx, title, description_md, "[]", "{}"))
    }

    pub fn study(&self, id: &str) -> Result<Option<Study>> {
        let conn = self.conn();
        read_study(&conn, id)
    }

    pub fn studies(&self) -> Result<Vec<Study>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {STUDY_COLUMNS} FROM studies ORDER BY updated DESC, created DESC"
        ))?;
        Ok(stmt
            .query_map([], study_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn chapters(&self, study_id: &str) -> Result<Vec<Chapter>> {
        let conn = self.conn();
        read_chapters(&conn, study_id)
    }

    pub fn add_chapter(
        &self,
        study_id: &str,
        title: &str,
        start_fen: &str,
        notes_md: &str,
    ) -> Result<(Chapter, Board)> {
        playable(start_fen)?;
        self.write(|tx| {
            editable_study(tx, study_id)?;
            let primary = NewBoard::empty(title, start_fen);
            let added = insert_chapter(tx, study_id, title, notes_md, &primary)?;
            tx.execute(
                "UPDATE studies SET updated = CAST(strftime('%s','now') AS INTEGER)
                     WHERE id = ?1",
                params![study_id],
            )?;
            Ok(added)
        })
    }

    /// Create a study with all its chapters and boards, or nothing if any of
    /// it fails. A board's content is its first edit, recorded as made by the
    /// import.
    pub fn import_study(&self, study: &NewStudy) -> Result<Study> {
        self.write(|tx| {
            let created = insert_study(
                tx,
                &study.title,
                &study.description_md,
                &serde_json::to_string(&study.tags)?,
                &study.metadata_json,
            )?;
            for chapter in &study.chapters {
                let Some((first, rest)) = chapter.boards.split_first() else {
                    let empty = NewBoard::empty(&chapter.title, START_FEN);
                    insert_chapter(tx, &created.id, &chapter.title, &chapter.notes_md, &empty)?;
                    continue;
                };
                let unwritten = |board: &NewBoard| NewBoard {
                    content_json: "{}".into(),
                    ..board.clone()
                };
                let (added, board) = insert_chapter(
                    tx,
                    &created.id,
                    &chapter.title,
                    &chapter.notes_md,
                    &unwritten(first),
                )?;
                let mut stored = vec![(board, first)];
                for extra in rest {
                    let board =
                        insert_chapter_board(tx, &created.id, &added.id, &unwritten(extra))?;
                    stored.push((board, extra));
                }
                for (board, new) in &stored {
                    store_content(
                        tx,
                        &board.id,
                        board.revision,
                        &new.content_json,
                        Some("import"),
                    )?;
                }
                let primary = stored.get(chapter.primary).ok_or_else(|| {
                    Refusal::Invalid(format!(
                        "chapter {} has no board {} to make its primary",
                        chapter.title, chapter.primary
                    ))
                })?;
                tx.execute(
                    "UPDATE study_chapters SET primary_board_id = ?1 WHERE id = ?2",
                    params![primary.0.id, added.id],
                )?;
            }
            Ok(created)
        })
    }

    pub fn add_board_to_chapter(
        &self,
        study_id: &str,
        chapter_id: &str,
        title: &str,
        start_fen: &str,
        content_json: &str,
    ) -> Result<Board> {
        playable(start_fen)?;
        let board = NewBoard {
            content_json: content_json.to_owned(),
            ..NewBoard::empty(title, start_fen)
        };
        self.write(|tx| {
            editable_study(tx, study_id)?;
            insert_chapter_board(tx, study_id, chapter_id, &board)
        })
    }

    /// Put the named chapters first, in this order; the rest follow in the order
    /// they had, so a partial list cannot leave two chapters on one ordinal.
    pub fn reorder_chapters(&self, study_id: &str, chapter_ids: &[String]) -> Result<()> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            let mut rest: Vec<String> = read_chapters(tx, study_id)?
                .into_iter()
                .map(|chapter| chapter.id)
                .collect();
            for id in chapter_ids {
                let Some(at) = rest.iter().position(|other| other == id) else {
                    anyhow::bail!(Refusal::Invalid(format!(
                        "chapter {id} is not in study {study_id}, or is listed twice"
                    )));
                };
                rest.remove(at);
            }
            for (index, id) in chapter_ids.iter().chain(&rest).enumerate() {
                tx.execute(
                    "UPDATE study_chapters SET ordinal = ?1 WHERE id = ?2",
                    params![(index + 1) as i64, id],
                )?;
            }
            Ok(())
        })
    }

    /// Update a study's own fields: title, description and tags. Only
    /// `publish_study` changes its lifecycle, because that also makes a version.
    ///
    /// `None` leaves a field as it is, so a caller can change one thing without
    /// having to send the whole object back.
    pub fn update_study(
        &self,
        id: &str,
        title: Option<&str>,
        description_md: Option<&str>,
        tags: Option<&[String]>,
    ) -> Result<Study> {
        self.write(|tx| {
            let mut study = editable_study(tx, id)?;
            if let Some(title) = title {
                study.title = title.to_string();
            }
            if let Some(description) = description_md {
                study.description_md = description.to_string();
            }
            if let Some(tags) = tags {
                study.tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
            }
            tx.execute(
                "UPDATE studies SET title = ?1, description_md = ?2, tags_json = ?3,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?4",
                params![study.title, study.description_md, study.tags_json, id],
            )?;
            Ok(study)
        })
    }

    /// Lock or unlock a study.
    ///
    /// A lock refuses changes to the study's fields, chapters, notes and order,
    /// and refuses to publish it. It is independent of publishing: a draft can be
    /// locked and unlocked again. The moves on its boards stay editable; a board
    /// has its own lock, `set_board_mutability`.
    pub fn lock_study(&self, id: &str, locked: bool) -> Result<Study> {
        self.write(|tx| {
            tx.execute(
                "UPDATE studies SET locked = ?1,
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?2",
                params![i64::from(locked), id],
            )?;
            read_study(tx, id)?.ok_or_else(|| not_found("study", id).into())
        })
    }

    /// Make a published study a draft again, to change it and publish its next
    /// version. The versions it has stay as they were published. A locked
    /// study is refused; a draft is left as it is.
    pub fn reopen_study(&self, id: &str) -> Result<Study> {
        self.write(|tx| {
            let study = read_study(tx, id)?.ok_or_else(|| not_found("study", id))?;
            anyhow::ensure!(
                !study.locked,
                Refusal::Invalid("study is locked; unlock it to edit it".into())
            );
            if study.lifecycle == "draft" {
                return Ok(study);
            }
            tx.execute(
                "UPDATE studies SET lifecycle = 'draft',
                 updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?1",
                params![id],
            )?;
            read_study(tx, id)?.context("study just reopened")
        })
    }

    /// Branch a new draft study from a published version: its description, tags,
    /// chapters and boards as the version froze them, and a `branched_from`
    /// record in its metadata so the lineage is a fact in the data rather than a
    /// convention.
    pub fn branch_study_from_version(&self, study_id: &str, version: i64) -> Result<Study> {
        #[derive(Deserialize)]
        struct Bundle {
            #[serde(default)]
            study: Frozen,
            chapters: Vec<ChapterContent>,
        }
        // Versions published before the bundle carried the study have none of
        // it; the parent's current fields stand in for them.
        #[derive(Deserialize, Default)]
        struct Frozen {
            description_md: Option<String>,
            tags_json: Option<String>,
        }
        self.write(|tx| {
            let parent = read_study(tx, study_id)?.ok_or_else(|| not_found("study", study_id))?;
            let bundle: String = tx
                .query_row(
                    "SELECT bundle_json FROM study_versions WHERE study_id = ?1 AND version = ?2",
                    params![study_id, version],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| {
                    Refusal::NotFound(format!("no version {version} of study {study_id}"))
                })?;
            let bundle: Bundle = serde_json::from_str(&bundle)?;
            clone_study(
                tx,
                &format!("{} (draft)", parent.title),
                bundle
                    .study
                    .description_md
                    .as_deref()
                    .unwrap_or(&parent.description_md),
                bundle
                    .study
                    .tags_json
                    .as_deref()
                    .unwrap_or(&parent.tags_json),
                &json!({"branched_from": {"study_id": study_id, "version": version}}).to_string(),
                &bundle.chapters,
            )
        })
    }

    /// Delete a study a person asked to delete, draft or published: its
    /// chapters, the versions published from it, its progress, a Compare
    /// scope that names it, and the boards that are its alone, with their
    /// revisions. A board another study's chapters or versions name is kept.
    /// A locked study is refused: unlocking it first is the confirmation.
    pub fn delete_study(&self, id: &str) -> Result<bool> {
        self.write(|tx| {
            let Some(study) = read_study(tx, id)? else {
                return Ok(false);
            };
            anyhow::ensure!(
                !study.locked,
                Refusal::Invalid("study is locked; unlock it to delete it".into())
            );
            let mut boards = Vec::new();
            for chapter in read_chapters(tx, id)? {
                for board in read_chapter_boards(tx, &chapter)? {
                    if !boards.contains(&board.id) && only_in_study(tx, id, &board)? {
                        boards.push(board.id);
                    }
                }
            }
            for table in ["study_chapters", "study_versions", "study_progress"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE study_id = ?1"),
                    params![id],
                )?;
            }
            for board in &boards {
                tx.execute(
                    "DELETE FROM board_revisions WHERE board_id = ?1",
                    params![board],
                )?;
                tx.execute("DELETE FROM boards WHERE id = ?1", params![board])?;
            }
            tx.execute("DELETE FROM studies WHERE id = ?1", params![id])?;
            end_comparison_with(tx, id)?;
            Ok(true)
        })
    }

    /// Change a chapter's title or markdown notes.
    pub fn update_chapter(
        &self,
        study_id: &str,
        chapter_id: &str,
        title: Option<&str>,
        notes_md: Option<&str>,
    ) -> Result<Chapter> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            if let Some(title) = title {
                tx.execute(
                    "UPDATE study_chapters SET title = ?1 WHERE id = ?2 AND study_id = ?3",
                    params![title, chapter_id, study_id],
                )?;
            }
            if let Some(notes) = notes_md {
                tx.execute(
                    "UPDATE study_chapters SET notes_md = ?1 WHERE id = ?2 AND study_id = ?3",
                    params![notes, chapter_id, study_id],
                )?;
            }
            read_chapter(tx, study_id, chapter_id)
        })
    }

    /// Remove a chapter; its boards stay in the database.
    pub fn delete_chapter(&self, study_id: &str, chapter_id: &str) -> Result<bool> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            // Its progress goes with it, as a deleted study's does: nothing reads
            // the rows of a chapter that is gone, so they would only pile up.
            tx.execute(
                "DELETE FROM study_progress WHERE study_id = ?1 AND chapter_id = ?2",
                params![study_id, chapter_id],
            )?;
            let removed = tx.execute(
                "DELETE FROM study_chapters WHERE id = ?1 AND study_id = ?2",
                params![chapter_id, study_id],
            )?;
            Ok(removed > 0)
        })
    }

    /// Copy a chapter, its notes and its board links, placed after the original.
    ///
    /// The boards themselves are shared, not cloned: duplicating a chapter is
    /// "show me this again", and two chapters pointing at one board is how a
    /// person would expect an edit to either to be visible in both.
    pub fn duplicate_chapter(&self, study_id: &str, chapter_id: &str) -> Result<Chapter> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            let original = read_chapter(tx, study_id, chapter_id)?;
            let ordinal = original.ordinal + 1;
            // Make room: everything at or after the new ordinal shifts down.
            tx.execute(
                "UPDATE study_chapters SET ordinal = ordinal + 1
                     WHERE study_id = ?1 AND ordinal >= ?2",
                params![study_id, ordinal],
            )?;
            let id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO study_chapters
                 (id, study_id, ordinal, title, primary_board_id, board_ids_json, notes_md, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    study_id,
                    ordinal,
                    format!("{} (copy)", original.title),
                    original.primary_board_id,
                    original.board_ids_json,
                    original.notes_md,
                    "{}"
                ],
            )?;
            read_chapter(tx, study_id, &id)
        })
    }

    /// Make one of a chapter's boards its primary.
    pub fn set_chapter_primary_board(
        &self,
        study_id: &str,
        chapter_id: &str,
        board_id: &str,
    ) -> Result<Chapter> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            let mut chapter = read_chapter(tx, study_id, chapter_id)?;
            anyhow::ensure!(
                chapter.board_ids().iter().any(|id| id == board_id),
                Refusal::Invalid(format!("board {board_id} is not in chapter {chapter_id}"))
            );
            tx.execute(
                "UPDATE study_chapters SET primary_board_id = ?1 WHERE id = ?2 AND study_id = ?3",
                params![board_id, chapter_id, study_id],
            )?;
            chapter.primary_board_id = board_id.to_owned();
            Ok(chapter)
        })
    }

    /// Replace a study's description, or one chapter's markdown notes.
    ///
    /// The two live in different columns and mean different things: a study's
    /// description introduces the whole thing, a chapter's notes belong to that
    /// chapter. Passing a chapter id picks the second.
    pub fn write_study_text(
        &self,
        study_id: &str,
        chapter_id: Option<&str>,
        markdown: &str,
    ) -> Result<()> {
        self.write(|tx| {
            editable_study(tx, study_id)?;
            match chapter_id {
                Some(chapter_id) => {
                    read_chapter(tx, study_id, chapter_id)?;
                    tx.execute(
                        "UPDATE study_chapters SET notes_md = ?1 WHERE id = ?2 AND study_id = ?3",
                        params![markdown, chapter_id, study_id],
                    )?;
                }
                None => {
                    tx.execute(
                        "UPDATE studies SET description_md = ?1,
                         updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?2",
                        params![markdown, study_id],
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Publish the study as its next version, one past the highest it has, so
    /// its first is version 1. It is read-only from then until it is reopened.
    pub fn publish_study(&self, study_id: &str, expected_version: i64) -> Result<StudyVersion> {
        self.write(|tx| {
            let study = editable_study(tx, study_id)?;
            anyhow::ensure!(
                study.current_version == expected_version,
                Refusal::Conflict(format!(
                    "study version conflict (current {})",
                    study.current_version
                ))
            );
            let bundle = json!({
                "schema": "rbc-study/1",
                "study": study,
                "chapters": study_content(tx, study_id)?,
            });
            let version: i64 = tx.query_row(
                "SELECT COALESCE(MAX(version), 0) + 1 FROM study_versions WHERE study_id = ?1",
                params![study_id],
                |row| row.get(0),
            )?;
            let id = Uuid::new_v4().to_string();
            tx.execute(
                &format!(
                    "INSERT INTO study_versions
                         (id, study_id, version, bundle_json, provenance, created, published)
                         VALUES (?1, ?2, ?3, ?4, NULL, {NOW}, {NOW})"
                ),
                params![id, study_id, version, bundle.to_string()],
            )?;
            tx.execute(
                "UPDATE studies SET lifecycle = 'published', current_version = ?1,
                     updated = CAST(strftime('%s','now') AS INTEGER) WHERE id = ?2",
                params![version, study_id],
            )?;
            Ok(tx.query_row(
                &format!("SELECT {VERSION_COLUMNS} FROM study_versions WHERE id = ?1"),
                params![id],
                version_row,
            )?)
        })
    }

    pub fn study_versions(&self, study_id: &str) -> Result<Vec<StudyVersion>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {VERSION_COLUMNS} FROM study_versions WHERE study_id = ?1 ORDER BY version"
        ))?;
        Ok(stmt
            .query_map(params![study_id], version_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The study as one PGN game per chapter board, the chapter's primary
    /// first, with comments, NAGs, shapes and notes, and the study and
    /// chapter named in each game's tags as a Lichess study export names them.
    pub fn study_pgn(&self, study_id: &str) -> Result<String> {
        let conn = self.conn();
        let study = read_study(&conn, study_id)?.ok_or_else(|| not_found("study", study_id))?;
        let mut games = Vec::new();
        for chapter in read_chapters(&conn, study_id)? {
            let mut boards = read_chapter_boards(&conn, &chapter)?;
            boards.sort_by_key(|board| board.id != chapter.primary_board_id);
            for board in &boards {
                let name = if board.id == chapter.primary_board_id {
                    chapter.title.clone()
                } else {
                    format!("{}: {}", chapter.title, board.title)
                };
                let event = format!("{}: {name}", study.title);
                let tags = [
                    ("Event", event.as_str()),
                    ("Site", "RustyBrickChess"),
                    ("Result", "*"),
                    ("StudyName", study.title.as_str()),
                    ("ChapterName", name.as_str()),
                ];
                games.push(board_game(&tags, board));
            }
        }
        Ok(games.join("\n"))
    }

    /// A study's published versions, oldest first, without what each froze.
    pub fn study_version_list(&self, study_id: &str) -> Result<Vec<StudyVersionSummary>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, version, created FROM study_versions WHERE study_id = ?1 ORDER BY version",
        )?;
        Ok(stmt
            .query_map(params![study_id], |row| {
                Ok(StudyVersionSummary {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    created: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn copy_study(&self, study_id: &str) -> Result<Study> {
        self.write(|tx| {
            let study = read_study(tx, study_id)?.ok_or_else(|| not_found("study", study_id))?;
            let chapters = study_content(tx, study_id)?;
            let mut metadata: serde_json::Value =
                serde_json::from_str(&study.metadata_json).unwrap_or_else(|_| json!({}));
            if let Some(object) = metadata.as_object_mut() {
                object.insert("copied_from".into(), json!(study.id));
                object.insert("copied_version".into(), json!(study.current_version));
            }
            clone_study(
                tx,
                &format!("{} (copy)", study.title),
                &study.description_md,
                &study.tags_json,
                &metadata.to_string(),
                &chapters,
            )
        })
    }

    /// Record a reader's progress. A published study takes progress too: it is
    /// the reader's state, not the study's content. A `None` keeps what is
    /// stored, so ticking a chapter does not wipe its practice results, and a
    /// tick alone keeps `last_seen`, which readers use to find the board
    /// practised last.
    #[allow(clippy::too_many_arguments)]
    pub fn set_study_progress(
        &self,
        study_id: &str,
        chapter_id: &str,
        board_id: &str,
        user: &str,
        completed: bool,
        attempts: Option<i64>,
        score: Option<f64>,
        hints: Option<i64>,
        mastery: Option<f64>,
    ) -> Result<()> {
        self.write(|tx| {
            read_chapter(tx, study_id, chapter_id)?;
            tx.execute(
                &format!(
                    "INSERT INTO study_progress
                     (study_id, chapter_id, board_id, user, completed, attempts, score, hints,
                      mastery, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, 0), ?7, COALESCE(?8, 0), ?9, {NOW})
                     ON CONFLICT(study_id, chapter_id, board_id, user) DO UPDATE SET
                       completed = excluded.completed,
                       attempts = COALESCE(?6, attempts),
                       score = COALESCE(?7, score),
                       hints = COALESCE(?8, hints),
                       mastery = COALESCE(?9, mastery),
                       last_seen = CASE WHEN COALESCE(?6, ?7, ?8, ?9) IS NULL
                                   THEN last_seen ELSE excluded.last_seen END"
                ),
                params![
                    study_id, chapter_id, board_id, user, completed, attempts, score, hints,
                    mastery
                ],
            )?;
            Ok(())
        })
    }

    /// Record a finished practice run on one board of a chapter: the board is
    /// done, it has one more attempt, and its score is the share of the
    /// reader's moves found at the first try, with the hints that took.
    pub fn record_practice(&self, study_id: &str, run: &PracticeRun) -> Result<StudyProgress> {
        anyhow::ensure!(
            run.missed <= run.moves,
            Refusal::Invalid("a practice run cannot miss more moves than it has".into())
        );
        let score =
            (run.moves > 0).then(|| f64::from(run.moves - run.missed) / f64::from(run.moves));
        self.write(|tx| {
            let chapter = read_chapter(tx, study_id, &run.chapter_id)?;
            anyhow::ensure!(
                read_chapter_boards(tx, &chapter)?
                    .iter()
                    .any(|board| board.id == run.board_id),
                Refusal::Invalid(format!(
                    "board {} is not in chapter {}",
                    run.board_id, run.chapter_id
                ))
            );
            tx.execute(
                &format!(
                    "INSERT INTO study_progress
                     (study_id, chapter_id, board_id, user, completed, attempts, score, hints,
                      mastery, last_seen)
                     VALUES (?1, ?2, ?3, ?4, 1, 1, ?5, ?6, NULL, {NOW})
                     ON CONFLICT(study_id, chapter_id, board_id, user) DO UPDATE SET
                       completed = 1,
                       attempts = attempts + 1,
                       score = COALESCE(excluded.score, score),
                       hints = excluded.hints,
                       last_seen = excluded.last_seen"
                ),
                params![
                    study_id,
                    run.chapter_id,
                    run.board_id,
                    run.user,
                    score,
                    run.hints
                ],
            )?;
            let mut rows = tx.prepare(
                "SELECT study_id, chapter_id, board_id, user, completed, attempts, score, hints,
                        mastery, last_seen
                 FROM study_progress
                 WHERE study_id = ?1 AND chapter_id = ?2 AND board_id = ?3 AND user = ?4",
            )?;
            Ok(rows.query_row(
                params![study_id, run.chapter_id, run.board_id, run.user],
                progress_row,
            )?)
        })
    }

    /// A reader's progress through the chapters the study still has.
    pub fn study_progress(&self, study_id: &str, user: &str) -> Result<Vec<StudyProgress>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT study_id, chapter_id, board_id, user, completed, attempts, score, hints,
                    mastery, last_seen
             FROM study_progress WHERE study_id = ?1 AND user = ?2
               AND chapter_id IN (SELECT id FROM study_chapters WHERE study_id = ?1)
             ORDER BY chapter_id, board_id",
        )?;
        Ok(stmt
            .query_map(params![study_id, user], progress_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
