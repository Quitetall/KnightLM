//! The `.rbcstudy` bundle: a study as one portable JSON document.
//!
//! The shape is the one the design fixes, so a bundle written by one build can be
//! read by another (and by a person with an editor):
//!
//! ```json
//! {"schema":"rbc-study/1", "id":"…", "title":"…", "description_md":"…",
//!  "tags":[], "lineage":{"from":"…","version":3},
//!  "chapters":[{"id":"…","ordinal":1,"title":"…","primary_board_id":"…",
//!               "boards":[{"id":"…","title":"…","variant":"standard","fen":"…",
//!                          "pgn":"…","annotations":[],"ply_shapes":{},"notes_md":"…"}],
//!               "notes_md":"…"}],
//!  "lua":null}
//! ```
//!
//! A board's moves are its `pgn`; every other key of the board's content
//! (annotations, ply_shapes, the older arrows and circles, notes_md, metadata)
//! sits beside it as stored. The PGN holds moves only, so a build that reads
//! nothing else still gets the moves.
//!
//! Three rules make it a format rather than a dump:
//!
//! - **Round-tripping is lossless for what we know.** Export then import produces
//!   the same chapters, boards, primaries, titles, positions, moves, notes, tags
//!   and lineage.
//! - **What we do not know survives.** A bundle from a newer build carries fields
//!   this one has never heard of; they are kept under `other` (`content`, for a
//!   board, which stores them with the board) and written back out, so an old
//!   build editing a bundle does not silently delete a new field.
//! - **Nothing here is authoritative.** The database is; a bundle is a copy for
//!   moving a study between installations.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};

use rbc_db::{Db, NewBoard, NewChapter, NewStudy, Refusal};
use rbc_wire::StudyImported;

use crate::board::BoardContent;
use crate::diff::{content_of, string_list};
use crate::game::{pgn_movetext, pgn_setup_tags, pgn_tag};

/// What this build writes.
pub const SCHEMA: &str = "rbc-study/1";

/// A parsed bundle.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    pub schema: String,
    pub id: Option<String>,
    pub title: String,
    pub description_md: String,
    pub tags: Vec<String>,
    pub lineage: Option<Lineage>,
    pub chapters: Vec<BundleChapter>,
    /// Fields this build does not understand, kept so an edit does not drop them.
    pub other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lineage {
    pub from: String,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BundleChapter {
    pub id: Option<String>,
    pub ordinal: i64,
    pub title: String,
    pub primary_board_id: Option<String>,
    pub boards: Vec<BundleBoard>,
    pub notes_md: String,
    pub other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BundleBoard {
    pub id: Option<String>,
    pub title: Option<String>,
    pub variant: Option<String>,
    pub pgn: String,
    pub fen: Option<String>,
    /// The rest of the board's content: every key but its moves, which are
    /// the PGN, including keys this build does not know.
    pub content: Map<String, Value>,
}

/// Every field a bundle of this build is allowed to consume.
const KNOWN_TOP: &[&str] = &[
    "schema",
    "id",
    "title",
    "description_md",
    "tags",
    "lineage",
    "chapters",
    "lua",
];
const KNOWN_CHAPTER: &[&str] = &[
    "id",
    "ordinal",
    "title",
    "primary_board_id",
    "boards",
    "notes_md",
];
const KNOWN_BOARD: &[&str] = &["id", "title", "variant", "pgn", "fen"];

/// Export a study as a bundle. A study that does not exist is
/// [`Refusal::NotFound`].
pub fn export(db: &Db, study_id: &str) -> Result<Value> {
    let study = db
        .study(study_id)?
        .ok_or_else(|| Refusal::NotFound(format!("study {study_id} not found")))?;
    let tags: Vec<String> = serde_json::from_str(&study.tags_json).unwrap_or_default();
    let lineage = serde_json::from_str::<Value>(&study.metadata_json)
        .ok()
        .and_then(|metadata| metadata.get("branched_from").cloned())
        .and_then(|from| {
            Some(Lineage {
                from: from.get("study_id")?.as_str()?.to_string(),
                version: from.get("version")?.as_i64()?,
            })
        });

    let mut chapters = Vec::new();
    for chapter in db.chapters(study_id)? {
        let mut boards = Vec::new();
        for board in db.chapter_boards(&chapter)? {
            let content = content_of(&board.content_json);
            let pgn = board_pgn(&chapter.title, &board, &string_list(&content, "moves"));
            let mut content = match content {
                Value::Object(content) => content,
                _ => Map::new(),
            };
            content.remove("moves");
            boards.push(BundleBoard {
                id: Some(board.id),
                title: Some(board.title),
                variant: Some(board.variant),
                pgn,
                fen: Some(board.start_fen),
                content,
            });
        }
        chapters.push(BundleChapter {
            id: Some(chapter.id),
            ordinal: chapter.ordinal,
            title: chapter.title,
            primary_board_id: Some(chapter.primary_board_id),
            boards,
            notes_md: chapter.notes_md,
            other: BTreeMap::new(),
        });
    }

    Ok(to_json(&Bundle {
        schema: SCHEMA.into(),
        id: Some(study.id),
        title: study.title,
        description_md: study.description_md,
        tags,
        lineage,
        chapters,
        other: BTreeMap::new(),
    }))
}

/// A board as one PGN game, with the study and chapter in its headers.
fn board_pgn(chapter_title: &str, board: &rbc_db::Board, moves: &[String]) -> String {
    let mut pgn: String = [
        ("Event", board.title.as_str()),
        ("Site", "RustyBrickChess study"),
        ("Round", chapter_title),
        ("White", &board.title),
        ("Black", ""),
        ("Result", "*"),
    ]
    .into_iter()
    .map(|(name, value)| pgn_tag(name, value))
    .collect();
    if board.variant == "chess960" {
        pgn.push_str(&pgn_tag("Variant", "Chess960"));
    }
    pgn.push_str(&pgn_setup_tags(&board.start_fen));
    pgn.push('\n');
    if !moves.is_empty() {
        pgn.push_str(&pgn_movetext(moves));
        pgn.push(' ');
    }
    pgn.push_str("*\n");
    pgn
}

/// Parse a bundle, keeping what this build does not understand.
pub fn parse(json: &Value) -> Result<Bundle> {
    let object = json.as_object().context("a bundle must be a JSON object")?;
    let schema = object
        .get("schema")
        .and_then(|s| s.as_str())
        .context("a bundle needs a schema")?;
    if !schema.starts_with("rbc-study/") {
        anyhow::bail!("not a study bundle: schema {schema}");
    }

    let mut chapters = Vec::new();
    for entry in object
        .get("chapters")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default()
    {
        let chapter = entry.as_object().context("a chapter must be an object")?;
        let mut boards = Vec::new();
        for board_entry in chapter
            .get("boards")
            .and_then(|b| b.as_array())
            .cloned()
            .unwrap_or_default()
        {
            let board = board_entry
                .as_object()
                .context("a board must be an object")?;
            let text = |key: &str| board.get(key).and_then(Value::as_str).map(str::to_string);
            boards.push(BundleBoard {
                id: text("id"),
                title: text("title"),
                variant: text("variant"),
                pgn: text("pgn").unwrap_or_default(),
                fen: text("fen"),
                content: leftovers(board, KNOWN_BOARD).into_iter().collect(),
            });
        }
        chapters.push(BundleChapter {
            id: chapter
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            ordinal: chapter.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(0),
            title: chapter
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Chapter")
                .to_string(),
            primary_board_id: chapter
                .get("primary_board_id")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            boards,
            notes_md: chapter
                .get("notes_md")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            other: leftovers(chapter, KNOWN_CHAPTER),
        });
    }

    let lineage = object.get("lineage").and_then(|lineage| {
        Some(Lineage {
            from: lineage.get("from")?.as_str()?.to_string(),
            version: lineage.get("version")?.as_i64()?,
        })
    });

    Ok(Bundle {
        schema: schema.to_string(),
        id: object
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        title: object
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Study")
            .to_string(),
        description_md: object
            .get("description_md")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        tags: object
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        lineage,
        chapters,
        other: leftovers(object, KNOWN_TOP),
    })
}

/// The fields in `object` that are not in `known`.
fn leftovers(object: &Map<String, Value>, known: &[&str]) -> BTreeMap<String, Value> {
    object
        .iter()
        .filter(|(key, _)| !known.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Write a bundle back to JSON, restoring the fields it carried but we do not use.
pub fn to_json(bundle: &Bundle) -> Value {
    let mut object = Map::new();
    object.insert("schema".into(), json!(bundle.schema));
    if let Some(id) = &bundle.id {
        object.insert("id".into(), json!(id));
    }
    object.insert("title".into(), json!(bundle.title));
    object.insert("description_md".into(), json!(bundle.description_md));
    object.insert("tags".into(), json!(bundle.tags));
    object.insert(
        "lineage".into(),
        match &bundle.lineage {
            Some(lineage) => json!({"from": lineage.from, "version": lineage.version}),
            None => Value::Null,
        },
    );
    let chapters: Vec<Value> = bundle
        .chapters
        .iter()
        .map(|chapter| {
            let mut value = json!({
                "ordinal": chapter.ordinal,
                "title": chapter.title,
                "notes_md": chapter.notes_md,
                "boards": chapter.boards.iter().map(|board| {
                    let mut object = board.content.clone();
                    object.insert("pgn".into(), json!(board.pgn));
                    for (key, value) in [
                        ("id", &board.id),
                        ("title", &board.title),
                        ("variant", &board.variant),
                        ("fen", &board.fen),
                    ] {
                        if let Some(value) = value {
                            object.insert(key.into(), json!(value));
                        }
                    }
                    Value::Object(object)
                }).collect::<Vec<_>>(),
            });
            if let (Some(id), Some(object)) = (&chapter.id, value.as_object_mut()) {
                object.insert("id".into(), json!(id));
            }
            if let (Some(primary), Some(object)) =
                (&chapter.primary_board_id, value.as_object_mut())
            {
                object.insert("primary_board_id".into(), json!(primary));
            }
            for (key, extra) in &chapter.other {
                if let Some(object) = value.as_object_mut() {
                    object.insert(key.clone(), extra.clone());
                }
            }
            value
        })
        .collect();
    object.insert("chapters".into(), json!(chapters));
    // Reserved: this build reads and writes no Lua.
    object.insert("lua".into(), Value::Null);
    for (key, extra) in &bundle.other {
        object.insert(key.clone(), extra.clone());
    }
    Value::Object(object)
}

/// Create a study from a bundle, with the chapters, boards, primaries, notes,
/// tags and lineage it carries. A bundle that cannot be read, or a board whose
/// moves cannot be played, is [`Refusal::Invalid`] and stores nothing.
pub fn import(db: &Db, json: &Value) -> Result<StudyImported> {
    let bundle = parse(json).map_err(|error| Refusal::Invalid(format!("{error:#}")))?;
    let study = new_study(&bundle)?;
    let created = db.import_study(&study)?;
    Ok(StudyImported {
        study_id: created.id,
        title: created.title,
        chapters: study.chapters.len(),
        boards: study
            .chapters
            .iter()
            .map(|chapter| chapter.boards.len())
            .sum(),
        unknown_fields: bundle.other.keys().cloned().collect(),
    })
}

fn new_study(bundle: &Bundle) -> Result<NewStudy> {
    let mut chapters = Vec::new();
    for chapter in &bundle.chapters {
        let mut boards = Vec::new();
        for (index, board) in chapter.boards.iter().enumerate() {
            boards.push(new_board(chapter, board).map_err(|error| {
                Refusal::Invalid(format!(
                    "chapter {}, board {}: {error:#}",
                    chapter.title,
                    index + 1
                ))
            })?);
        }
        let primary = chapter.primary_board_id.as_ref().and_then(|primary| {
            (chapter.boards.iter()).position(|board| board.id.as_ref() == Some(primary))
        });
        chapters.push(NewChapter {
            title: chapter.title.clone(),
            notes_md: chapter.notes_md.clone(),
            boards,
            primary: primary.unwrap_or(0),
        });
    }
    let metadata = match &bundle.lineage {
        Some(lineage) => {
            json!({"branched_from": {"study_id": lineage.from, "version": lineage.version}})
        }
        None => json!({}),
    };
    Ok(NewStudy {
        title: bundle.title.clone(),
        description_md: bundle.description_md.clone(),
        tags: bundle.tags.clone(),
        metadata_json: metadata.to_string(),
        chapters,
    })
}

/// A board as the bundle holds it: the moves its PGN plays, then its own
/// content keys. Older bundles carry only the PGN, whose Event is the board's
/// title.
fn new_board(chapter: &BundleChapter, board: &BundleBoard) -> Result<NewBoard> {
    let read =
        rbc_db::study_board_from_pgn(&board.pgn, board.fen.as_deref(), board.variant.as_deref())?;
    let mut content: Map<String, Value> = serde_json::from_str(&read.content_json)?;
    content.extend(
        (board.content.iter())
            .filter(|(key, _)| *key != "moves")
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    // Checked as the board tools will read it, and stored as it came.
    serde_json::from_value::<BoardContent>(Value::Object(content.clone()))
        .context("its content")?;
    let title = [board.title.clone(), Some(read.title.clone())]
        .into_iter()
        .flatten()
        .find(|title| !title.trim().is_empty())
        .unwrap_or_else(|| chapter.title.clone());
    Ok(NewBoard {
        title,
        content_json: Value::Object(content).to_string(),
        ..read
    })
}
