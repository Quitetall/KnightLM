//! Study boards as PGN: a game read into the boards of a study chapter, and a
//! board written out as a game.
//!
//! A board keeps a move's comment and mark as `annotations` and what is drawn
//! at a position as `ply_shapes` ([`PlyAnnotation`], [`PlyShape`]). PGN keeps
//! the same things as the move's comment and NAGs, and as `[%cal]` and
//! `[%csl]` commands in the comment after the move that reaches the position,
//! or before the first move for the start. Text before the first move is the
//! board's notes.

use std::collections::BTreeMap;

use anyhow::Result;
use knightlm_core::state::START_FEN;
use knightlm_notation::pgn::{PgnGame, PgnNode};
use serde_json::{Map, Value, json};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::variant::VariantPosition;
use shakmaty::{EnPassantMode, Position};

use crate::Refusal;
use crate::positions::normalize_variant;
use crate::studies::{NewBoard, NewChapter, NewStudy, study_variant};
use crate::tree::{check_variation_depth, variant_start};
use rbc_wire::{Arrow, Board, Circle, PlyAnnotation, PlyShape};

/// The marks the study editor shows for PGN's NAGs. Any other NAG is kept as
/// `$n`, which reads back as the same NAG.
const MARKS: [(u32, &str); 17] = [
    (1, "!"),
    (2, "?"),
    (3, "!!"),
    (4, "??"),
    (5, "!?"),
    (6, "?!"),
    (7, "□"),
    (10, "="),
    (13, "∞"),
    (14, "+="),
    (15, "=+"),
    (16, "±"),
    (17, "∓"),
    (18, "+-"),
    (19, "-+"),
    (22, "⨀"),
    (146, "N"),
];

/// The colours `[%cal]` and `[%csl]` name by letter.
const COLORS: [(char, &str); 4] = [('G', "green"), ('R', "red"), ('B', "blue"), ('Y', "yellow")];

fn mark(nag: u32) -> String {
    MARKS
        .iter()
        .find(|(number, _)| *number == nag)
        .map_or_else(|| format!("${nag}"), |(_, mark)| (*mark).to_owned())
}

/// The NAG a mark stands for: one the editor writes, or `$n`.
fn nag(mark: &str) -> Option<u32> {
    MARKS
        .iter()
        .find(|(_, known)| *known == mark)
        .map(|(number, _)| *number)
        .or_else(|| mark.strip_prefix('$')?.parse().ok())
}

fn square(name: &str) -> bool {
    matches!(name.as_bytes(), [b'a'..=b'h', b'1'..=b'8'])
}

/// A colour letter and squares, as `[%cal Ge2e4]` and `[%csl Re4]` write them.
fn colored(token: &str) -> Option<(String, &str)> {
    let mut chars = token.trim().chars();
    let letter = chars.next()?;
    let color = COLORS.iter().find(|(code, _)| *code == letter)?.1;
    Some((color.to_owned(), chars.as_str()))
}

fn arrow(token: &str) -> Option<PlyShape> {
    let (color, squares) = colored(token)?;
    let (from, to) = squares.split_at_checked(2)?;
    (square(from) && square(to)).then(|| {
        PlyShape::Arrow(Arrow {
            from: from.to_owned(),
            to: to.to_owned(),
            color,
        })
    })
}

fn circle(token: &str) -> Option<PlyShape> {
    let (color, name) = colored(token)?;
    square(name).then(|| {
        PlyShape::Circle(Circle {
            square: name.to_owned(),
            color,
        })
    })
}

/// A comment's text, and the shapes its `[%cal]` and `[%csl]` commands draw.
/// Other commands (`[%clk]`, `[%eval]`) stay in the text.
fn read_comment(comment: &str) -> (String, Vec<PlyShape>) {
    let mut text = Vec::new();
    let mut shapes = Vec::new();
    let mut rest = comment;
    while let Some(open) = rest.find("[%") {
        let Some(length) = rest[open..].find(']') else {
            break;
        };
        let end = open + length + 1;
        match rest[open + 2..end - 1].split_once(char::is_whitespace) {
            Some(("cal", list)) => shapes.extend(list.split(',').filter_map(arrow)),
            Some(("csl", list)) => shapes.extend(list.split(',').filter_map(circle)),
            _ => {
                text.push(&rest[..end]);
                rest = &rest[end..];
                continue;
            }
        }
        text.push(&rest[..open]);
        rest = &rest[end..];
    }
    text.push(rest);
    let text: Vec<&str> = text
        .iter()
        .map(|piece| piece.trim())
        .filter(|piece| !piece.is_empty())
        .collect();
    (text.join(" "), shapes)
}

/// A comment holding `text` and the arrows and circles drawn with it. A shape
/// in a colour PGN has no letter for is left out.
fn write_comment(text: &str, shapes: &[PlyShape]) -> Option<String> {
    let code = |color: &str| {
        COLORS
            .iter()
            .find(|(_, name)| *name == color)
            .map(|(code, _)| *code)
    };
    let arrows: Vec<String> = (shapes.iter())
        .filter_map(|shape| match shape {
            PlyShape::Arrow(arrow) => {
                Some(format!("{}{}{}", code(&arrow.color)?, arrow.from, arrow.to))
            }
            PlyShape::Circle(_) => None,
        })
        .collect();
    let circles: Vec<String> = (shapes.iter())
        .filter_map(|shape| match shape {
            PlyShape::Circle(circle) => Some(format!("{}{}", code(&circle.color)?, circle.square)),
            PlyShape::Arrow(_) => None,
        })
        .collect();
    // A brace would end the comment early.
    let text = text.trim().replace('{', "(").replace('}', ")");
    let parts: Vec<String> = [
        (!text.is_empty()).then_some(text),
        (!arrows.is_empty()).then(|| format!("[%cal {}]", arrows.join(","))),
        (!circles.is_empty()).then(|| format!("[%csl {}]", circles.join(","))),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| format!("{{{}}}", parts.join(" ")))
}

fn tag(name: &str, value: &str) -> String {
    let value = (value.replace('\\', "\\\\").replace('"', "\\\"")).replace(['\r', '\n'], " ");
    format!("[{name} \"{value}\"]\n")
}

/// A study board as one PGN game, `tags` first: its moves with each one's
/// comment and NAGs, its shapes as `[%cal]` and `[%csl]` after the move that
/// reaches their position, and its notes before the first move, with the
/// shapes it still keeps for the whole board.
pub(crate) fn board_game(tags: &[(&str, &str)], board: &Board) -> String {
    let content: Value = serde_json::from_str(&board.content_json).unwrap_or(Value::Null);
    let list = |key: &str| content[key].as_array().cloned().unwrap_or_default();
    let moves: Vec<String> = list("moves")
        .iter()
        .filter_map(|san| san.as_str().map(str::to_owned))
        .collect();
    let annotations: Vec<PlyAnnotation> =
        serde_json::from_value(content["annotations"].clone()).unwrap_or_default();
    let shapes_at = |position: usize| -> Vec<PlyShape> {
        let drawn = content["ply_shapes"][position.to_string().as_str()]
            .as_array()
            .cloned();
        drawn
            .unwrap_or_default()
            .iter()
            .filter_map(|shape| serde_json::from_value(shape.clone()).ok())
            .collect()
    };
    let mut start: Vec<PlyShape> = (list("arrows").into_iter())
        .filter_map(|arrow| serde_json::from_value(arrow).ok().map(PlyShape::Arrow))
        .chain(
            (list("circles").into_iter())
                .filter_map(|circle| serde_json::from_value(circle).ok().map(PlyShape::Circle)),
        )
        .collect();
    start.extend(shapes_at(0));

    let mut out: String = tags.iter().map(|(name, value)| tag(name, value)).collect();
    if board.variant == "chess960" {
        out.push_str(&tag("Variant", "Chess960"));
    }
    let fen = board.start_fen.trim();
    if fen != START_FEN {
        out.push_str(&tag("SetUp", "1"));
        out.push_str(&tag("FEN", fen));
    }
    out.push('\n');
    let (mut number, mut white) = variant_start(fen, Some(&board.variant))
        .map(|(position, _)| (position.fullmoves().get(), position.turn().is_white()))
        .unwrap_or((1, true));
    let mut text: Vec<String> =
        write_comment(content["notes_md"].as_str().unwrap_or_default(), &start)
            .into_iter()
            .collect();
    // Black's first move, and one after a comment, carries its number.
    let mut numbered = true;
    for (index, san) in moves.iter().enumerate() {
        if white {
            text.push(format!("{number}."));
        } else if numbered {
            text.push(format!("{number}..."));
        }
        text.push(san.clone());
        let note = annotations.iter().find(|note| note.ply as usize == index);
        let marks = note
            .and_then(|note| note.nag.as_deref())
            .unwrap_or_default();
        text.extend(
            marks
                .split_whitespace()
                .filter_map(nag)
                .map(|nag| format!("${nag}")),
        );
        let comment = note
            .and_then(|note| note.comment.as_deref())
            .unwrap_or_default();
        let comment = write_comment(comment, &shapes_at(index + 1));
        numbered = comment.is_some();
        text.extend(comment);
        if !white {
            number += 1;
        }
        white = !white;
    }
    text.push("*".to_owned());
    out.push_str(&text.join(" "));
    out.push('\n');
    out
}

/// What one line of moves says about each of its moves and positions.
#[derive(Default)]
struct LineNotes {
    moves: Vec<String>,
    comments: Vec<String>,
    marks: Vec<Vec<String>>,
    shapes: BTreeMap<usize, Vec<PlyShape>>,
    notes: String,
}

impl LineNotes {
    fn comment(&mut self, comment: Option<&String>, position: usize) {
        let Some(comment) = comment else {
            return;
        };
        let (text, shapes) = read_comment(comment);
        if !shapes.is_empty() {
            self.shapes.entry(position).or_default().extend(shapes);
        }
        // A comment is about the move that reached its position.
        let about = match position.checked_sub(1) {
            Some(index) => &mut self.comments[index],
            None => &mut self.notes,
        };
        if !text.is_empty() {
            if !about.is_empty() {
                about.push(' ');
            }
            about.push_str(&text);
        }
    }

    /// The board content these notes make, with only the keys that say something.
    fn content(self) -> Map<String, Value> {
        let annotations: Vec<PlyAnnotation> = (self.comments.into_iter().zip(self.marks))
            .enumerate()
            .filter(|(_, (comment, marks))| !comment.is_empty() || !marks.is_empty())
            .map(|(ply, (comment, marks))| PlyAnnotation {
                ply: ply as u32,
                nag: (!marks.is_empty()).then(|| marks.join(" ")),
                comment: (!comment.is_empty()).then_some(comment),
            })
            .collect();
        let shapes: Map<String, Value> = self
            .shapes
            .into_iter()
            .map(|(position, shapes)| (position.to_string(), json!(shapes)))
            .collect();
        let mut content = Map::new();
        for (key, value, present) in [
            ("moves", json!(self.moves), !self.moves.is_empty()),
            ("annotations", json!(annotations), !annotations.is_empty()),
            (
                "ply_shapes",
                Value::Object(shapes.clone()),
                !shapes.is_empty(),
            ),
            ("notes_md", json!(self.notes), !self.notes.is_empty()),
        ] {
            if present {
                content.insert(key.to_owned(), value);
            }
        }
        content
    }
}

/// A variation and the position it starts from: before the move it replaces.
type Branch<'a> = (&'a [PgnNode], VariantPosition);

/// The content of a board from one line of moves played from `start`, and the
/// variations that leave the line. A move that cannot be played is refused.
fn read_line<'a>(
    nodes: &'a [PgnNode],
    start: &VariantPosition,
) -> Result<(Map<String, Value>, Vec<Branch<'a>>)> {
    let mut position = start.clone();
    let mut line = LineNotes::default();
    let mut branches = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        branches.extend(
            node.variations
                .iter()
                .filter(|variation| !variation.is_empty())
                .map(|variation| (variation.as_slice(), position.clone())),
        );
        let played = SanPlus::from_ascii(node.san.as_bytes())
            .ok()
            .and_then(|san| san.san.to_move(&position).ok())
            .ok_or_else(|| {
                Refusal::Invalid(format!("move {} ({}) is not legal", index + 1, node.san))
            })?;
        position = position.play(played)?;
        line.moves.push(node.san.clone());
        line.comments.push(String::new());
        line.marks
            .push(node.nags.iter().map(|nag| mark(*nag)).collect());
        line.comment(node.pre_comment.as_ref(), index);
        line.comment(node.post_comment.as_ref(), index + 1);
    }
    Ok((line.content(), branches))
}

/// Where a game starts: its FEN, or `fen` when given, in its variant, or
/// `variant` when given. A study board is standard chess or Chess960.
fn game_start(
    tags: &BTreeMap<String, String>,
    fen: Option<&str>,
    variant: Option<&str>,
) -> Result<(String, String, VariantPosition)> {
    let fen = fen
        .or(tags.get("FEN").map(String::as_str))
        .map(str::trim)
        .filter(|fen| !fen.is_empty())
        .unwrap_or(START_FEN)
        .to_owned();
    let variant = match normalize_variant(variant.or(tags.get("Variant").map(String::as_str))) {
        named if named == "chess960" => named,
        named if named == "standard" => study_variant(&fen).to_owned(),
        other => anyhow::bail!(Refusal::Invalid(format!(
            "a study board is standard chess or Chess960, not {other}"
        ))),
    };
    let (position, _) = variant_start(&fen, Some(&variant))
        .map_err(|error| Refusal::Invalid(format!("the start position: {error}")))?;
    Ok((fen, variant, position))
}

/// Add the board one line of moves makes, then one board for each variation
/// that leaves it (and those leaving them), from the position where it does.
fn add_line(
    boards: &mut Vec<NewBoard>,
    nodes: &[PgnNode],
    start: (&VariantPosition, String),
    title: String,
    variant: &str,
) -> Result<()> {
    let (content, branches) = read_line(nodes, start.0)?;
    boards.push(NewBoard {
        title,
        variant: variant.to_owned(),
        start_fen: start.1,
        content_json: Value::Object(content).to_string(),
    });
    for (line, from) in branches {
        let fen = Fen::from_position(&from, EnPassantMode::Legal).to_string();
        let number = from.fullmoves();
        let dots = if from.turn().is_white() { ". " } else { "..." };
        let title = format!("{number}{dots}{} (var.)", line[0].san);
        add_line(boards, line, (&from, fen), title, variant)?;
    }
    Ok(())
}

impl NewStudy {
    /// A study from a PGN, one chapter per game, as a Lichess study exports
    /// one. A game's main line is its chapter's primary board, and each of its
    /// variations another board, titled by its first move. The chapter is
    /// named by the game's ChapterName or Event; the study by `title`, or the
    /// first game's StudyName.
    pub fn from_pgn(pgn: &str, title: Option<&str>) -> Result<Self> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())
            .map_err(|error| Refusal::Invalid(format!("not a PGN: {error}")))?;
        anyhow::ensure!(
            !games.is_empty(),
            Refusal::Invalid("the PGN carries no games".into())
        );
        let tag = |game: &PgnGame, name: &str| {
            let value = game.tags.get(name)?.trim().to_owned();
            (!value.is_empty() && value != "?").then_some(value)
        };
        let mut chapters = Vec::new();
        for (index, game) in games.iter().enumerate() {
            let title = (tag(game, "ChapterName").or_else(|| tag(game, "Event")))
                .unwrap_or_else(|| format!("Chapter {}", index + 1));
            let mut boards = Vec::new();
            check_variation_depth(&game.movetext)
                .and_then(|()| {
                    let (fen, variant, start) = game_start(&game.tags, None, None)?;
                    add_line(
                        &mut boards,
                        &game.movetext,
                        (&start, fen),
                        title.clone(),
                        &variant,
                    )
                })
                .map_err(|error| Refusal::Invalid(format!("game {}: {error:#}", index + 1)))?;
            chapters.push(NewChapter {
                title,
                notes_md: String::new(),
                boards,
                primary: 0,
            });
        }
        let title = (title.map(str::trim).filter(|title| !title.is_empty()))
            .map(str::to_owned)
            .or_else(|| tag(&games[0], "StudyName"))
            .unwrap_or_else(|| "Imported study".to_owned());
        Ok(Self {
            title,
            description_md: String::new(),
            tags: Vec::new(),
            metadata_json: "{}".to_owned(),
            chapters,
        })
    }
}

/// A study board from the main line of the first game in `pgn`, played from
/// `start_fen` (the game's FEN tag when `None`) in `variant` (its Variant tag
/// when `None`). Its title is the game's Event; a board is one line, so the
/// game's variations are left out.
pub fn study_board_from_pgn(
    pgn: &str,
    start_fen: Option<&str>,
    variant: Option<&str>,
) -> Result<NewBoard> {
    let game: PgnGame = knightlm_notation::pgn::parse(pgn)
        .map_err(|error| Refusal::Invalid(format!("not a PGN: {error}")))?;
    let (start_fen, variant, start) = game_start(&game.tags, start_fen, variant)?;
    let (content, _) = read_line(&game.movetext, &start)?;
    Ok(NewBoard {
        title: game.tags.get("Event").cloned().unwrap_or_default(),
        variant,
        start_fen,
        content_json: Value::Object(content).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_gives_up_its_shapes_and_keeps_its_other_commands() {
        let (text, shapes) =
            read_comment("[%clk 0:04:58] Main (line) [%cal Re2e4,Gg1f3,Xa1a2] [%csl Be4,Gz9]");
        assert_eq!(text, "[%clk 0:04:58] Main (line)");
        let arrow = |from: &str, to: &str, color: &str| {
            PlyShape::Arrow(Arrow {
                from: from.into(),
                to: to.into(),
                color: color.into(),
            })
        };
        assert_eq!(
            shapes,
            [
                arrow("e2", "e4", "red"),
                arrow("g1", "f3", "green"),
                PlyShape::Circle(Circle {
                    square: "e4".into(),
                    color: "blue".into()
                }),
            ],
            "an unknown colour or square is no shape"
        );
    }

    #[test]
    fn a_line_keeps_comments_marks_and_shapes_where_the_editor_keeps_them() {
        let pgn = "{ Intro [%csl Ge4] } 1. e4 $1 $14 { Best. [%cal Ge7e5] } 1... e5 $22 2. Nf3 *";
        let board = study_board_from_pgn(pgn, None, None).unwrap();
        let content: Value = serde_json::from_str(&board.content_json).unwrap();
        assert_eq!(
            content,
            json!({
                "moves": ["e4", "e5", "Nf3"],
                "annotations": [
                    {"ply": 0, "nag": "! +=", "comment": "Best."},
                    {"ply": 1, "nag": "⨀"},
                ],
                "ply_shapes": {
                    "0": [{"kind": "circle", "square": "e4", "color": "green"}],
                    "1": [{"kind": "arrow", "from": "e7", "to": "e5", "color": "green"}],
                },
                "notes_md": "Intro",
            })
        );
        assert_eq!(
            (board.variant.as_str(), board.start_fen.as_str()),
            ("standard", START_FEN)
        );
    }

    #[test]
    fn an_illegal_move_or_a_variant_a_study_cannot_hold_is_refused() {
        let error = study_board_from_pgn("1. e4 e5 2. Ke3 *", None, None).unwrap_err();
        assert_eq!(
            error.downcast_ref(),
            Some(&Refusal::Invalid("move 3 (Ke3) is not legal".into()))
        );
        let error =
            study_board_from_pgn("[Variant \"Crazyhouse\"]\n\n1. e4 *", None, None).unwrap_err();
        assert!(
            matches!(error.downcast_ref(), Some(Refusal::Invalid(_))),
            "{error}"
        );
    }

    #[test]
    fn each_variation_is_a_board_from_where_it_leaves_its_line() {
        let pgn = "[Event \"Study: Italian\"]\n[StudyName \"Study\"]\n[ChapterName \"Italian\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 (2... d6 { Philidor. } 3. d4 (3. Bc4 $5)) 3. Bc4 *\n\n\
                   [Event \"?\"]\n\n1. d4 *\n";
        let study = NewStudy::from_pgn(pgn, None).unwrap();
        assert_eq!(study.title, "Study");
        let titles: Vec<&str> = study.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Italian", "Chapter 2"]);
        let boards: Vec<(&str, &str, Value)> = study.chapters[0]
            .boards
            .iter()
            .map(|board| {
                let content: Value = serde_json::from_str(&board.content_json).unwrap();
                (board.title.as_str(), board.start_fen.as_str(), content)
            })
            .collect();
        let after_nf3 = "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2";
        let after_d6 = "rnbqkbnr/ppp2ppp/3p4/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 0 3";
        assert_eq!(
            boards,
            [
                (
                    "Italian",
                    START_FEN,
                    json!({"moves": ["e4", "e5", "Nf3", "Nc6", "Bc4"]})
                ),
                (
                    "2...d6 (var.)",
                    after_nf3,
                    json!({"moves": ["d6", "d4"], "annotations": [{"ply": 0, "comment": "Philidor."}]})
                ),
                (
                    "3. Bc4 (var.)",
                    after_d6,
                    json!({"moves": ["Bc4"], "annotations": [{"ply": 0, "nag": "!?"}]})
                ),
            ]
        );
        let error = NewStudy::from_pgn("1. e4 *\n\n1. d4 Ke6 *\n", None).unwrap_err();
        assert_eq!(
            error.downcast_ref(),
            Some(&Refusal::Invalid(
                "game 2: move 2 (Ke6) is not legal".into()
            ))
        );
    }

    #[test]
    fn a_board_is_written_as_a_game_that_reads_back_as_the_same_board() {
        let content = json!({
            "moves": ["e4", "e5", "Nf3"],
            "annotations": [
                {"ply": 0, "nag": "! +=", "comment": "Best {really}"},
                {"ply": 2, "nag": "$22"},
            ],
            "ply_shapes": {
                "0": [{"kind": "circle", "square": "e4", "color": "green"}],
                "2": [
                    {"kind": "arrow", "from": "g1", "to": "f3", "color": "red"},
                    {"kind": "highlight", "squares": ["a1"], "color": "blue"},
                ],
            },
            "arrows": [{"from": "e2", "to": "e4", "color": "green"}],
            "notes_md": "Intro",
        });
        let board = Board {
            variant: "standard".into(),
            start_fen: START_FEN.into(),
            content_json: content.to_string(),
            ..Board::default()
        };
        let pgn = board_game(&[("Event", "Study: \"One\"")], &board);
        assert_eq!(
            pgn,
            "[Event \"Study: \\\"One\\\"\"]\n\n{Intro [%cal Ge2e4] [%csl Ge4]} 1. e4 $1 $14 \
             {Best (really)} 1... e5 {[%cal Rg1f3]} 2. Nf3 $22 *\n"
        );
        let read = study_board_from_pgn(&pgn, None, None).unwrap();
        let read: Value = serde_json::from_str(&read.content_json).unwrap();
        assert_eq!(read["moves"], content["moves"]);
        assert_eq!(
            read["annotations"],
            json!([
                {"ply": 0, "nag": "! +=", "comment": "Best (really)"},
                {"ply": 2, "nag": "⨀"},
            ])
        );
        assert_eq!(
            read["ply_shapes"],
            json!({
                "0": [
                    {"kind": "arrow", "from": "e2", "to": "e4", "color": "green"},
                    {"kind": "circle", "square": "e4", "color": "green"},
                ],
                "2": [{"kind": "arrow", "from": "g1", "to": "f3", "color": "red"}],
            }),
            "the old whole-board arrow is drawn at the start"
        );

        let black = Board {
            variant: "standard".into(),
            start_fen: "4k3/8/8/8/8/8/4P3/4K3 b - - 0 40".into(),
            content_json: json!({"moves": ["Kd7", "e4"]}).to_string(),
            ..Board::default()
        };
        assert!(board_game(&[], &black).ends_with("\n\n40... Kd7 41. e4 *\n"));
    }

    #[test]
    fn a_chess960_game_is_played_with_its_castling() {
        let fen = "qnrbkrbn/pppppppp/8/8/8/8/PPPPPPPP/QNRBKRBN w FCfc - 0 1";
        let pgn =
            format!("[Variant \"Chess960\"]\n[FEN \"{fen}\"]\n\n1. h3 h6 2. Bh2 Bh7 3. O-O *");
        let board = study_board_from_pgn(&pgn, None, None).unwrap();
        assert_eq!(board.variant, "chess960");
        assert_eq!(board.start_fen, fen);
        let content: Value = serde_json::from_str(&board.content_json).unwrap();
        assert_eq!(content["moves"], json!(["h3", "h6", "Bh2", "Bh7", "O-O"]));
    }

    #[test]
    fn a_pgn_nested_past_the_parser_limit_is_refused_on_a_server_sized_stack() {
        let refusals = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let deep = format!(
                    "1. e4 {}{} *",
                    "(1. e4 ".repeat(200_000),
                    ")".repeat(200_000)
                );
                let refused = |error: anyhow::Error| error.downcast::<Refusal>().unwrap();
                (
                    refused(NewStudy::from_pgn(&deep, None).map(drop).unwrap_err()),
                    refused(
                        study_board_from_pgn(&deep, None, None)
                            .map(drop)
                            .unwrap_err(),
                    ),
                )
            })
            .unwrap()
            .join()
            .unwrap();
        for refusal in [refusals.0, refusals.1] {
            assert!(
                matches!(&refusal, Refusal::Invalid(why) if why.contains("nested")),
                "{refusal:?}"
            );
        }
    }
}
