//! Board and study tools bound to the repository.
//!
//! This is the [`ToolHost`] the server gives the agent loop. Every write is
//! revision-checked and mutability-checked by `rbc-db`, and the chess rules
//! live here: a move is validated against the position the board's own move
//! list produces, never against whatever the model believes.
//!
//! The content shape is the one the repository already stores
//! (`{"moves":["e4"]}` and friends). Fields this build does not model are
//! carried through untouched, so a newer client's data never disappears
//! because an older tool rewrote the object.

// A refusal is a whole `ToolResult`, handed back as the answer; boxing it would
// move an allocation without making anything smaller.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;

use knightlm_core::state::START_FEN;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use shakmaty::{
    CastlingMode, Chess, EnPassantMode, Move, Position,
    fen::Fen,
    san::{San, SanPlus},
    uci::UciMove,
};

use crate::agent::ToolHost;
use crate::protocol::{ErrorInfo, ToolCall, ToolResult, result_code};
use crate::result::{applied, failed, internal, ok, refused, refused_with};
use rbc_db::{Board, BoardWriteError, Db};
pub use rbc_wire::PlyAnnotation;
use rbc_wire::{Arrow, Circle, DEFAULT_COLOR, PlyShape};

/// The stored shape of a board's content.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BoardContent {
    /// Moves from `start_fen`, in SAN order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<PlyAnnotation>,
    /// The shapes drawn at each position, as [`PlyShape`]s: the key is the
    /// position, "0" for the start. Kinds this build does not draw are kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ply_shapes: BTreeMap<String, Vec<Value>>,
    /// Shapes for the whole board, from before shapes were kept per position.
    /// They are still read; the tools draw per position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arrows: Vec<Arrow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub circles: Vec<Circle>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes_md: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
    /// Anything this build does not model, preserved verbatim.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl BoardContent {
    /// Read stored content, tolerating the empty string the server writes for a
    /// fresh board.
    pub fn parse(json: &str) -> Result<Self, ErrorInfo> {
        if json.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str(json).map_err(|error| {
            crate::provider::error(
                result_code::INTERNAL,
                format!("the board's stored content could not be read: {error}"),
                false,
            )
        })
    }

    /// The JSON to store.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    /// Play this content's moves from `start_fen`, showing `each` every ply as
    /// the position before it, the move and the position after it.
    pub(crate) fn replay(
        &self,
        start_fen: &str,
        mut each: impl FnMut(&Chess, Move, &Chess),
    ) -> Result<(Chess, CastlingMode), String> {
        let (mut position, mode) = parse_position(start_fen)?;
        for (index, text) in self.moves.iter().enumerate() {
            let mv = resolve_move(&position, text)
                .ok_or_else(|| format!("move {} ({text}) is not legal on this board", index + 1))?;
            let after = position
                .clone()
                .play(mv)
                .map_err(|error| format!("move {} ({text}): {error}", index + 1))?;
            each(&position, mv, &after);
            position = after;
        }
        Ok((position, mode))
    }

    /// The position after this content's moves.
    pub fn position(&self, start_fen: &str) -> Result<Chess, String> {
        let (position, _) = self.replay(start_fen, |_, _, _| {})?;
        Ok(position)
    }

    /// The content after playing `text`, without storing anything.
    ///
    /// This is what an approval shows: the board as it would be. It validates
    /// the move exactly as the real write does, so a preview cannot promise
    /// something `play_move` would refuse.
    pub fn with_move(&self, start_fen: &str, text: &str) -> Result<Self, String> {
        let (position, _) = self.replay(start_fen, |_, _, _| {})?;
        let (san, _) = play_text(&position, text)?;
        let mut next = self.clone();
        next.moves.push(san);
        Ok(next)
    }

    /// The content after `call`, a `play_move` or one of the content edit
    /// tools, without storing anything: what an approval shows, built by the
    /// same code the write runs.
    pub fn after_call(&self, start_fen: &str, call: &ToolCall) -> Result<Self, String> {
        if call.name == "play_move" {
            let text = call
                .arguments
                .get("move")
                .and_then(Value::as_str)
                .ok_or("play_move needs a move")?;
            return self.with_move(start_fen, text);
        }
        let edit = content_edit(call).map_err(|refusal| refusal.summary)?;
        let mut next = self.clone();
        (edit.change)(&mut next);
        Ok(next)
    }

    /// The current FEN.
    pub fn fen(&self, start_fen: &str) -> Result<String, String> {
        Ok(fen_of(&self.position(start_fen)?))
    }

    /// Draw `shape` where the tools draw, the position after the last move,
    /// in place of one there on the same squares.
    fn draw(&mut self, shape: PlyShape) {
        let same = |other: &Value| match (PlyShape::deserialize(other), &shape) {
            (Ok(PlyShape::Arrow(old)), PlyShape::Arrow(new)) => {
                old.from == new.from && old.to == new.to
            }
            (Ok(PlyShape::Circle(old)), PlyShape::Circle(new)) => old.square == new.square,
            _ => false,
        };
        let shapes = (self.ply_shapes)
            .entry(self.moves.len().to_string())
            .or_default();
        shapes.retain(|other| !same(other));
        shapes.push(json!(shape));
    }
}

// --- arguments ---------------------------------------------------------------
//
// One struct for each shape of arguments the tools take, with exactly the keys
// `tools.rs` declares for them.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayMove {
    board_id: String,
    #[serde(rename = "move")]
    text: String,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawArrow {
    board_id: String,
    from: String,
    to: String,
    color: Option<String>,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawCircle {
    board_id: String,
    square: String,
    color: Option<String>,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearShapes {
    board_id: String,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Annotate {
    board_id: String,
    ply: u32,
    nag: Option<String>,
    comment: Option<String>,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteNote {
    board_id: String,
    markdown: String,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBoard {
    workspace_id: String,
    fen: Option<String>,
    title: Option<String>,
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyBoard {
    board_id: String,
    workspace_id: Option<String>,
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneBoard {
    board_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListBoards {
    workspace_id: Option<String>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListStudies {
    #[serde(default)]
    offset: usize,
}

/// Rows a list tool answers with at once. A whole library would not fit a
/// small model's context, and every round of a turn sends it again.
const LIST_PAGE: usize = 50;

/// The rows from `offset`, at most [`LIST_PAGE`], and a summary that says how
/// many there are in all.
fn page(rows: Vec<Value>, offset: usize, noun: &str) -> (String, Value) {
    let total = rows.len();
    let shown: Vec<Value> = rows.into_iter().skip(offset).take(LIST_PAGE).collect();
    let summary = if shown.len() == total {
        format!("{total} {noun}")
    } else {
        format!(
            "{} of {total} {noun} from offset {offset}; pass offset to read others",
            shown.len()
        )
    };
    (summary, Value::Array(shown))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneStudy {
    study_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneChapter {
    study_id: String,
    chapter_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateStudy {
    title: String,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddChapter {
    study_id: String,
    title: String,
    fen: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBoardToChapter {
    study_id: String,
    chapter_id: String,
    fen: Option<String>,
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReorderChapters {
    study_id: String,
    chapter_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteStudyText {
    study_id: String,
    chapter_id: Option<String>,
    markdown: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishStudy {
    study_id: String,
    expected_version: i64,
}

pub(crate) fn args<T: DeserializeOwned>(call: &ToolCall) -> Result<T, ToolResult> {
    T::deserialize(&call.arguments).map_err(|error| {
        refused(
            call,
            result_code::INVALID_ARGUMENTS,
            format!("invalid arguments: {error}"),
        )
    })
}

// --- the host ------------------------------------------------------------------

/// A tool's answer. The `Err` is a refusal that ended the call early; the caller
/// of the tool sees both halves the same way.
type Answer = Result<ToolResult, ToolResult>;

/// The board tools, over one database.
pub struct BoardWriteHost<'a> {
    db: &'a Db,
    /// Who the writes are attributed to in the revision log.
    actor: &'a str,
}

impl<'a> BoardWriteHost<'a> {
    /// Bind the tools to a database and an actor name.
    pub fn new(db: &'a Db, actor: &'a str) -> Self {
        Self { db, actor }
    }

    /// The method behind a tool, when this host has one.
    fn handler(tool: &str) -> Option<fn(&Self, &ToolCall) -> Answer> {
        Some(match tool {
            "play_move" => Self::play_move,
            "draw_arrow" => Self::edit_tool,
            "draw_circle" => Self::edit_tool,
            "clear_shapes" => Self::edit_tool,
            "annotate" => Self::edit_tool,
            "write_note" => Self::edit_tool,
            "create_board" => Self::create_board,
            "copy_board" => Self::copy_board,
            "lock_board" => |host, call| host.set_mutability(call, "locked"),
            "unlock_board" => |host, call| host.set_mutability(call, "mutable"),
            "get_board" => Self::get_board,
            "list_boards" => Self::list_boards,
            "list_studies" => Self::list_studies,
            "get_study" => Self::get_study,
            "create_study" => Self::create_study,
            "add_chapter" => Self::add_chapter,
            "add_board_to_chapter" => Self::add_board_to_chapter,
            "reorder_chapters" => Self::reorder_chapters,
            "write_study_text" => Self::write_study_text,
            "publish_study" => Self::publish_study,
            "get_chapter" => Self::get_chapter,
            _ => return None,
        })
    }
}

impl ToolHost for BoardWriteHost<'_> {
    fn call(&mut self, call: &ToolCall) -> ToolResult {
        match Self::handler(&call.name) {
            Some(handler) => handler(self, call).unwrap_or_else(|refusal| refusal),
            None => refused(
                call,
                result_code::NOT_FOUND,
                format!("no tool called {}", call.name),
            ),
        }
    }

    fn serves(&self, tool: &str) -> bool {
        Self::handler(tool).is_some()
    }
}

impl BoardWriteHost<'_> {
    fn play_move(&self, call: &ToolCall) -> Answer {
        let a: PlayMove = args(call)?;
        // Validate against the move list, not the model's belief.
        let Replayed {
            board,
            mut content,
            position,
            ..
        } = Replayed::load(self.db, call, &a.board_id, |_, _, _| {})?;
        let (san, played) = play_text(&position, &a.text)
            .map_err(|message| refused(call, result_code::ILLEGAL, message))?;

        content.moves.push(san.clone());
        let summary = format!("played {san}");
        let mut result = self.commit(call, &board, a.expected_revision, &content, summary)?;
        let played = json!({
            "san": san,
            "fen": fen_of(&played),
            "plies": content.moves.len(),
        });
        result.data = result.data.map(|data| with(data, played));
        Ok(result)
    }

    /// `draw_arrow`, `draw_circle`, `clear_shapes`, `annotate` and `write_note`.
    fn edit_tool(&self, call: &ToolCall) -> Answer {
        let edit = content_edit(call)?;
        self.edit(call, &edit.board_id, edit.expected_revision, edit.change)
    }

    fn create_board(&self, call: &ToolCall) -> Answer {
        let a: CreateBoard = args(call)?;
        let fen = start_fen(call, a.fen)?;
        let title = a.title.as_deref().unwrap_or("Board");
        let kind = a.kind.as_deref().unwrap_or("analysis");
        let board = self
            .db
            .create_board("workspace", &a.workspace_id, kind, title, &fen, "")
            .map_err(|error| failed(call, "create the board", error))?;
        Ok(created(call, &board, json!({})))
    }

    fn copy_board(&self, call: &ToolCall) -> Answer {
        let a: CopyBoard = args(call)?;
        let source = load_board(self.db, call, &a.board_id)?;
        let board = self
            .db
            .copy_board(
                &source.id,
                a.workspace_id.as_ref().map(|_| "workspace"),
                a.workspace_id.as_deref(),
                a.title.as_deref(),
            )
            // The board is there, so what is left to refuse is a copy into a
            // published study.
            .map_err(|error| refused_by_db(call, result_code::CONFLICT, "copy the board", error))?;
        Ok(created(call, &board, json!({"copied_from": source.id})))
    }

    fn set_mutability(&self, call: &ToolCall, mutability: &str) -> Answer {
        let a: OneBoard = args(call)?;
        let board = load_board(self.db, call, &a.board_id)?;
        let board = self
            .db
            .set_board_mutability(&board.id, mutability)
            .map_err(|error| {
                refused_by_db(call, result_code::COPY_REQUIRED, "change mutability", error)
            })?;
        Ok(applied(
            call,
            board.revision as u64,
            format!("board is now {mutability}"),
            board_data(&board),
        ))
    }

    fn get_board(&self, call: &ToolCall) -> Answer {
        let a: OneBoard = args(call)?;
        let Replayed {
            board,
            content,
            position,
            ..
        } = Replayed::load(self.db, call, &a.board_id, |_, _, _| {})?;
        let data = with(
            board_data(&board),
            json!({
                "fen": fen_of(&position),
                "turn": if position.turn().is_white() { "white" } else { "black" },
                "moves": content.moves,
                "annotations": content.annotations,
                "ply_shapes": content.ply_shapes,
                "arrows": content.arrows,
                "circles": content.circles,
                "notes_md": content.notes_md,
            }),
        );
        Ok(applied(
            call,
            board.revision as u64,
            format!("read {}", board.title),
            data,
        ))
    }

    fn list_boards(&self, call: &ToolCall) -> Answer {
        let a: ListBoards = args(call)?;
        let workspaces = match a.workspace_id {
            Some(id) => vec![id],
            None => {
                let all = self
                    .db
                    .workspaces(false)
                    .map_err(|error| failed(call, "list workspaces", error))?;
                all.into_iter().map(|workspace| workspace.id).collect()
            }
        };
        let mut rows = Vec::new();
        for id in &workspaces {
            let boards = self
                .db
                .boards("workspace", id)
                .map_err(|error| failed(call, "list boards", error))?;
            // get_board has the start position; a list is for finding a board.
            rows.extend(boards.iter().map(|board| {
                let mut row = board_data(board);
                if let Some(row) = row.as_object_mut() {
                    row.remove("start_fen");
                }
                row
            }));
        }
        let (summary, rows) = page(rows, a.offset, "board(s)");
        Ok(ok(call, summary, rows))
    }

    fn list_studies(&self, call: &ToolCall) -> Answer {
        let a: ListStudies = args(call)?;
        let studies = self
            .db
            .studies()
            .map_err(|error| failed(call, "list studies", error))?;
        let rows: Vec<Value> = studies
            .iter()
            .map(|study| {
                json!({
                    "id": study.id,
                    "title": study.title,
                    "lifecycle": study.lifecycle,
                    "current_version": study.current_version,
                })
            })
            .collect();
        let (summary, rows) = page(rows, a.offset, "study/studies");
        Ok(ok(call, summary, rows))
    }

    fn get_study(&self, call: &ToolCall) -> Answer {
        let a: OneStudy = args(call)?;
        let study = self.study(call, &a.study_id)?;
        let chapters: Vec<Value> = self
            .db
            .chapters(&study.id)
            .map_err(|error| failed(call, "read the chapters", error))?
            .into_iter()
            .map(|chapter| {
                json!({
                    "id": chapter.id,
                    "title": chapter.title,
                    "ordinal": chapter.ordinal,
                    "primary_board_id": chapter.primary_board_id,
                })
            })
            .collect();
        Ok(ok(
            call,
            format!("read study {}", study.title),
            json!({
                "id": study.id,
                "title": study.title,
                "description_md": study.description_md,
                "lifecycle": study.lifecycle,
                "current_version": study.current_version,
                "chapters": chapters,
            }),
        ))
    }

    fn study(&self, call: &ToolCall, study_id: &str) -> Result<rbc_db::Study, ToolResult> {
        self.db
            .study(study_id)
            .map_err(|error| failed(call, "read the study", error))?
            .ok_or_else(|| {
                refused(
                    call,
                    result_code::NOT_FOUND,
                    format!("no study with id {study_id}"),
                )
            })
    }

    /// Refuse a write to a study that has been published or locked.
    ///
    /// A published study is a snapshot people cite; changing it underneath them
    /// is the same mistake as editing a locked board. The way forward is a copy,
    /// which `create_study` plus `add_chapter` can build, so the refusal says so.
    fn study_is_writable(&self, call: &ToolCall, study_id: &str) -> Result<(), ToolResult> {
        let study = self.study(call, study_id)?;
        // Two different decisions refuse a write: a manual lock ("do not change
        // this") and publishing ("this is a snapshot people cite"). Neither is
        // the version counter.
        let why = if study.locked {
            format!("study {study_id} is locked; unlock it to change it")
        } else if study.lifecycle == "published" {
            format!(
                "study {study_id} is published at version {}; make a copy to change it",
                study.current_version
            )
        } else {
            return Ok(());
        };
        Err(refused(call, result_code::CONFLICT, why))
    }

    fn add_chapter(&self, call: &ToolCall) -> Answer {
        let a: AddChapter = args(call)?;
        let fen = start_fen(call, a.fen)?;
        self.study_is_writable(call, &a.study_id)?;
        let (chapter, board) = self
            .db
            .add_chapter(&a.study_id, &a.title, &fen, "")
            .map_err(|error| failed(call, "add the chapter", error))?;
        Ok(ok(
            call,
            format!("added chapter {}", a.title),
            json!({
                "study_id": a.study_id,
                "chapter_id": chapter.id,
                "board_id": board.id,
                "revision": board.revision,
            }),
        ))
    }

    fn add_board_to_chapter(&self, call: &ToolCall) -> Answer {
        let a: AddBoardToChapter = args(call)?;
        let fen = start_fen(call, a.fen)?;
        self.study_is_writable(call, &a.study_id)?;
        let title = a.title.as_deref().unwrap_or("Board");
        let board = self
            .db
            .add_board_to_chapter(&a.study_id, &a.chapter_id, title, &fen, "{}")
            .map_err(|error| failed(call, "add the board", error))?;
        Ok(ok(
            call,
            format!("added board {title} to the chapter"),
            json!({
                "study_id": a.study_id,
                "chapter_id": a.chapter_id,
                "board_id": board.id,
                "revision": board.revision,
            }),
        ))
    }

    fn reorder_chapters(&self, call: &ToolCall) -> Answer {
        let a: ReorderChapters = args(call)?;
        self.study_is_writable(call, &a.study_id)?;
        self.db
            .reorder_chapters(&a.study_id, &a.chapter_ids)
            .map_err(|error| failed(call, "reorder the chapters", error))?;
        Ok(ok(
            call,
            format!("reordered {} chapters", a.chapter_ids.len()),
            json!({"study_id": a.study_id, "chapter_ids": a.chapter_ids}),
        ))
    }

    fn write_study_text(&self, call: &ToolCall) -> Answer {
        let a: WriteStudyText = args(call)?;
        self.study_is_writable(call, &a.study_id)?;
        self.db
            .write_study_text(&a.study_id, a.chapter_id.as_deref(), &a.markdown)
            .map_err(|error| failed(call, "write the text", error))?;
        Ok(ok(
            call,
            "wrote the study text",
            json!({"study_id": a.study_id, "chapter_id": a.chapter_id}),
        ))
    }

    fn publish_study(&self, call: &ToolCall) -> Answer {
        let a: PublishStudy = args(call)?;
        self.study_is_writable(call, &a.study_id)?;
        let version = self
            .db
            .publish_study(&a.study_id, a.expected_version)
            .map_err(|error| failed(call, "publish", error))?;
        Ok(ok(
            call,
            format!("published version {}", version.version),
            json!({
                "study_id": a.study_id,
                "version": version.version,
                "version_id": version.id,
            }),
        ))
    }

    fn get_chapter(&self, call: &ToolCall) -> Answer {
        let a: OneChapter = args(call)?;
        let chapter = self
            .db
            .chapters(&a.study_id)
            .map_err(|error| failed(call, "read the study", error))?
            .into_iter()
            .find(|chapter| chapter.id == a.chapter_id)
            .ok_or_else(|| {
                refused(
                    call,
                    result_code::NOT_FOUND,
                    format!("no chapter {} in study {}", a.chapter_id, a.study_id),
                )
            })?;
        Ok(ok(
            call,
            format!("chapter {}", chapter.title),
            json!(chapter),
        ))
    }

    fn create_study(&self, call: &ToolCall) -> Answer {
        let a: CreateStudy = args(call)?;
        let study = self
            .db
            .create_study(&a.title, a.description.as_deref().unwrap_or_default())
            .map_err(|error| failed(call, "create the study", error))?;
        Ok(ok(
            call,
            format!("created study {}", a.title),
            json!({"study_id": study.id, "title": study.title}),
        ))
    }

    /// Read, modify and store a board's content in one step.
    fn edit(
        &self,
        call: &ToolCall,
        board_id: &str,
        expected_revision: i64,
        edit: impl FnOnce(&mut BoardContent) -> String,
    ) -> Answer {
        let board = load_board(self.db, call, board_id)?;
        let mut content =
            BoardContent::parse(&board.content_json).map_err(|error| internal(call, error))?;
        let summary = edit(&mut content);
        self.commit(call, &board, expected_revision, &content, summary)
    }

    /// Store new content, reporting a conflict instead of overwriting.
    fn commit(
        &self,
        call: &ToolCall,
        board: &Board,
        expected_revision: i64,
        content: &BoardContent,
        summary: String,
    ) -> Answer {
        let written = self.db.update_board_content(
            &board.id,
            expected_revision,
            &content.to_json(),
            Some(self.actor),
        );
        match written {
            Ok(updated) => {
                let mut data = board_data(&updated);
                if let Ok(fen) = content.fen(&updated.start_fen) {
                    data = with(data, json!({"fen": fen}));
                }
                Ok(applied(call, updated.revision as u64, summary, data))
            }
            Err(BoardWriteError::Conflict { current }) => Err(refused_with(
                call,
                result_code::CONFLICT,
                format!("the board moved to revision {current}; re-read it and retry"),
                json!({"current_revision": current}),
            )),
            Err(BoardWriteError::CopyRequired) => Err(refused(
                call,
                result_code::COPY_REQUIRED,
                "the board is locked or published; copy it and edit the copy",
            )),
            Err(BoardWriteError::NotFound(id)) => Err(refused(
                call,
                result_code::NOT_FOUND,
                format!("no board with id {id}"),
            )),
            Err(error) => Err(refused(call, result_code::INTERNAL, error.to_string())),
        }
    }
}

/// One content edit, checked and ready to apply.
struct ContentEdit {
    board_id: String,
    expected_revision: i64,
    /// Changes the content and says what it did.
    change: Box<dyn FnOnce(&mut BoardContent) -> String>,
}

/// The edit a content tool makes, its arguments checked, before any board is
/// read: what the write host applies and what an approval previews.
fn content_edit(call: &ToolCall) -> Result<ContentEdit, ToolResult> {
    let edit = |board_id: String,
                expected_revision,
                change: Box<dyn FnOnce(&mut BoardContent) -> String>| {
        Ok(ContentEdit {
            board_id,
            expected_revision,
            change,
        })
    };
    match call.name.as_str() {
        "draw_arrow" => {
            let a: DrawArrow = args(call)?;
            if !square_ok(&a.from) || !square_ok(&a.to) {
                return Err(refused(
                    call,
                    result_code::INVALID_ARGUMENTS,
                    "from and to must be squares like e2 and e4",
                ));
            }
            edit(
                a.board_id,
                a.expected_revision,
                Box::new(move |content| {
                    let summary = format!("drew {}-{}", a.from, a.to);
                    content.draw(PlyShape::Arrow(Arrow {
                        from: a.from,
                        to: a.to,
                        color: a.color.unwrap_or_else(|| DEFAULT_COLOR.into()),
                    }));
                    summary
                }),
            )
        }
        "draw_circle" => {
            let a: DrawCircle = args(call)?;
            if !square_ok(&a.square) {
                return Err(refused(
                    call,
                    result_code::INVALID_ARGUMENTS,
                    "square must be a square like e4",
                ));
            }
            edit(
                a.board_id,
                a.expected_revision,
                Box::new(move |content| {
                    let summary = format!("circled {}", a.square);
                    content.draw(PlyShape::Circle(Circle {
                        square: a.square,
                        color: a.color.unwrap_or_else(|| DEFAULT_COLOR.into()),
                    }));
                    summary
                }),
            )
        }
        "clear_shapes" => {
            let a: ClearShapes = args(call)?;
            edit(
                a.board_id,
                a.expected_revision,
                Box::new(|content| {
                    let mut cleared = content.arrows.len() + content.circles.len();
                    content.arrows.clear();
                    content.circles.clear();
                    for shapes in content.ply_shapes.values_mut() {
                        let before = shapes.len();
                        shapes.retain(|shape| PlyShape::deserialize(shape).is_err());
                        cleared += before - shapes.len();
                    }
                    content.ply_shapes.retain(|_, shapes| !shapes.is_empty());
                    format!("cleared {cleared} shape(s)")
                }),
            )
        }
        "annotate" => {
            let a: Annotate = args(call)?;
            if a.nag.is_none() && a.comment.is_none() {
                return Err(refused(
                    call,
                    result_code::INVALID_ARGUMENTS,
                    "give a nag or a comment",
                ));
            }
            edit(
                a.board_id,
                a.expected_revision,
                Box::new(move |content| {
                    content
                        .annotations
                        .retain(|annotation| annotation.ply != a.ply);
                    content.annotations.push(PlyAnnotation {
                        ply: a.ply,
                        nag: a.nag,
                        comment: a.comment,
                    });
                    content.annotations.sort_by_key(|annotation| annotation.ply);
                    format!("annotated ply {}", a.ply)
                }),
            )
        }
        "write_note" => {
            let a: WriteNote = args(call)?;
            edit(
                a.board_id,
                a.expected_revision,
                Box::new(move |content| {
                    content.notes_md = a.markdown;
                    "updated the notes".to_string()
                }),
            )
        }
        other => Err(refused(
            call,
            result_code::NOT_FOUND,
            format!("{other} does not edit a board's content"),
        )),
    }
}

// --- helpers ---------------------------------------------------------------

/// The database turning the call down, answered with `code`. Any other error
/// is the database failing, which is internal.
fn refused_by_db(call: &ToolCall, code: &str, what: &str, error: anyhow::Error) -> ToolResult {
    let code = if error.downcast_ref::<rbc_db::Refusal>().is_some() {
        code
    } else {
        result_code::INTERNAL
    };
    refused(call, code, format!("could not {what}: {error}"))
}

/// Load the board a call targets.
fn load_board(db: &Db, call: &ToolCall, board_id: &str) -> Result<Board, ToolResult> {
    db.board(board_id)
        .map_err(|error| failed(call, "read the board", error))?
        .ok_or_else(|| {
            refused(
                call,
                result_code::NOT_FOUND,
                format!("no board with id {board_id}"),
            )
        })
}

/// A stored board with its moves played.
pub(crate) struct Replayed {
    pub board: Board,
    pub content: BoardContent,
    pub position: Chess,
    /// The castling mode of the board's start position.
    pub mode: CastlingMode,
}

impl Replayed {
    /// Load `board_id` and play its moves, showing each ply to `each` as
    /// [`BoardContent::replay`] does.
    pub fn load(
        db: &Db,
        call: &ToolCall,
        board_id: &str,
        each: impl FnMut(&Chess, Move, &Chess),
    ) -> Result<Self, ToolResult> {
        let board = load_board(db, call, board_id)?;
        let content =
            BoardContent::parse(&board.content_json).map_err(|error| internal(call, error))?;
        let (position, mode) = content
            .replay(&board.start_fen, each)
            .map_err(|message| refused(call, result_code::INTERNAL, message))?;
        Ok(Self {
            board,
            content,
            position,
            mode,
        })
    }
}

/// The start position a new board gets: the standard one unless a legal one was
/// given. Models often send an empty text for an option they leave out.
fn start_fen(call: &ToolCall, fen: Option<String>) -> Result<String, ToolResult> {
    let Some(fen) = fen.filter(|fen| !fen.trim().is_empty()) else {
        return Ok(START_FEN.to_string());
    };
    parse_position(&fen)
        .map_err(|message| refused(call, result_code::INVALID_ARGUMENTS, message))?;
    Ok(fen)
}

pub(crate) fn parse_position(fen: &str) -> Result<(Chess, CastlingMode), String> {
    knightlm_core::state::parse_chess(fen).map_err(|error| format!("invalid FEN: {error}"))
}

/// The legal move `text` names: UCI with either castling form, or SAN however
/// disambiguated. Check and annotation marks are ignored.
pub(crate) fn resolve_move(position: &Chess, text: &str) -> Option<Move> {
    let wanted = text
        .trim()
        .trim_end_matches(['!', '?', '+', '#'])
        .as_bytes();
    UciMove::from_ascii(wanted)
        .ok()
        .and_then(|uci| uci.to_move(position).ok())
        .or_else(|| San::from_ascii(wanted).ok()?.to_move(position).ok())
}

/// Play one move given as SAN or UCI: its SAN, and the position after it.
fn play_text(position: &Chess, text: &str) -> Result<(String, Chess), String> {
    let mv = resolve_move(position, text)
        .ok_or_else(|| format!("{text} is not a legal move in this position"))?;
    let san = SanPlus::from_move(position.clone(), mv).to_string();
    let played = position
        .clone()
        .play(mv)
        .map_err(|error| format!("{text}: {error}"))?;
    Ok((san, played))
}

pub(crate) fn fen_of(position: &Chess) -> String {
    Fen::from_position(position, EnPassantMode::Legal).to_string()
}

pub(crate) fn square_ok(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 2 && (b'a'..=b'h').contains(&bytes[0]) && (b'1'..=b'8').contains(&bytes[1])
}

fn board_data(board: &Board) -> Value {
    json!({
        "board_id": board.id,
        "title": board.title,
        "parent_kind": board.parent_kind,
        "parent_id": board.parent_id,
        "kind": board.kind,
        "variant": board.variant,
        "start_fen": board.start_fen,
        "revision": board.revision,
        "mutability": board.mutability,
        "lifecycle": board.lifecycle,
    })
}

/// A JSON object with the keys of another added.
pub(crate) fn with(mut object: Value, more: Value) -> Value {
    if let (Value::Object(object), Value::Object(more)) = (&mut object, more) {
        object.extend(more);
    }
    object
}

/// A newly created or copied board, reported as an applied write.
fn created(call: &ToolCall, board: &Board, more: Value) -> ToolResult {
    applied(
        call,
        board.revision as u64,
        format!("created board {}", board.title),
        with(board_data(board), more),
    )
}

#[cfg(test)]
mod list_tests {
    use super::*;

    /// A library of a thousand boards is listed a page at a time, small
    /// enough to send a model every round, and the page says how many in all.
    #[test]
    fn a_large_library_is_listed_a_page_at_a_time() {
        let db = Db::open_memory().unwrap();
        for workspace in 0..5 {
            let workspace = db
                .create_workspace(&format!("Prep {workspace}"), "analysis")
                .unwrap();
            for board in 0..200 {
                db.create_board(
                    "workspace",
                    &workspace.id,
                    "analysis",
                    &format!("Board {board}"),
                    START_FEN,
                    "",
                )
                .unwrap();
            }
        }
        let mut host = BoardWriteHost::new(&db, "test");
        let mut list = |arguments: Value| {
            let result = ToolHost::call(&mut host, &ToolCall::new("c", "list_boards", arguments));
            assert!(result.ok, "{}", result.summary);
            result
        };
        let first = list(json!({}));
        let size = serde_json::to_string(&first).unwrap().len();
        assert!(size < 20_000, "{size} bytes for one list");
        assert!(first.summary.contains("of 1000"), "{}", first.summary);
        let rows = first.data.as_ref().unwrap().as_array().unwrap();
        assert_eq!(rows.len(), LIST_PAGE);
        assert!(rows[0].get("start_fen").is_none(), "{}", rows[0]);
        let last = list(json!({"offset": 990}));
        assert_eq!(last.data.unwrap().as_array().unwrap().len(), 10);
    }
}
