//! Shapes, PGN and coach-mark helpers.

use super::*;
use rbc_wire::{Mark, UiEffect};

/// The PGN a board's content describes, for embedding it in another view.
///
/// Study boards store SAN moves against a start position, so a PGN with a FEN
/// header is the shortest honest description of one: the board component parses
/// it the same way it parses a game from the database.
pub fn pgn_for(board: &crate::api::BoardInfo, moves: &[String]) -> String {
    crate::model::line_pgn(board.start_fen.trim(), moves, &board.variant)
}

/// Shapes for the arrows and circles a board's content carries.
pub fn shapes_from_content(content: &serde_json::Value) -> Vec<Shape> {
    let mut shapes = Vec::new();
    if let Some(arrows) = content.get("arrows").and_then(|a| a.as_array()) {
        for arrow in arrows {
            let (Some(from), Some(to)) = (
                arrow.get("from").and_then(|v| v.as_str()),
                arrow.get("to").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            shapes.push(Shape::Arrow {
                from: from.to_string(),
                to: to.to_string(),
                color: "red".into(),
            });
        }
    }
    if let Some(circles) = content.get("circles").and_then(|c| c.as_array()) {
        for circle in circles {
            let Some(square) = circle.get("square").and_then(|v| v.as_str()) else {
                continue;
            };
            shapes.push(Shape::Circle {
                square: square.to_string(),
                color: "red".into(),
            });
        }
    }
    shapes
}

/// Shapes for the marks a coach turn returns (`tools.marks` of a model move).
/// An arrow is an arrow; a marked square is a highlighted square. A mark on a
/// square the board cannot read is skipped, never guessed.
pub fn shapes_from_coach_marks(marks: &[Mark]) -> Vec<Shape> {
    let valid = |square: &str| name_to_index(square).is_some();
    marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Arrow { from, to, color } => (valid(from) && valid(to)).then(|| Shape::Arrow {
                from: from.clone(),
                to: to.clone(),
                color: color.as_str().into(),
            }),
            Mark::Square { square, color } => valid(square).then(|| Shape::Highlight {
                squares: vec![square.clone()],
                color: color.as_str().into(),
            }),
        })
        .collect()
}

/// The ply the coach last pointed at on its scratch board, from the ordered
/// `tools.ui` effects of a turn: `(ply, fen)` of the last `show_ply`.
pub fn coach_pointer(effects: &[UiEffect]) -> Option<(usize, String)> {
    effects.iter().rev().find_map(|effect| match effect {
        UiEffect::ShowPly { ply, fen } => Some((*ply, fen.clone())),
        _ => None,
    })
}

#[cfg(test)]
mod coach_tests {
    use super::*;
    use rbc_wire::{Mark, UiEffect};
    use serde_json::json;

    fn marks(value: serde_json::Value) -> Vec<Mark> {
        serde_json::from_value(value).expect("marks as the server sends them")
    }

    #[test]
    fn marks_become_arrows_and_highlighted_squares_in_their_colour() {
        let shapes = shapes_from_coach_marks(&marks(json!([
            {"kind": "arrow", "from": "e2", "to": "e4", "color": "red"},
            {"kind": "square", "square": "d5", "color": "blue"},
        ])));
        assert_eq!(
            shapes,
            vec![
                Shape::Arrow {
                    from: "e2".into(),
                    to: "e4".into(),
                    color: "red".into()
                },
                Shape::Highlight {
                    squares: vec!["d5".into()],
                    color: "blue".into()
                },
            ]
        );
    }

    #[test]
    fn a_mark_on_a_square_the_board_cannot_read_is_skipped_not_guessed() {
        let shapes = shapes_from_coach_marks(&marks(json!([
            {"kind": "arrow", "from": "e2", "to": "z9", "color": "red"},
            {"kind": "square", "square": "i1", "color": "red"},
            {"kind": "square", "square": "a1", "color": "green"},
        ])));
        assert_eq!(
            shapes,
            vec![Shape::Highlight {
                squares: vec!["a1".into()],
                color: "green".into()
            }]
        );
        assert!(shapes_from_coach_marks(&[]).is_empty());
    }

    #[test]
    fn the_pointer_is_the_last_show_ply_of_the_turn() {
        let effects: Vec<UiEffect> = serde_json::from_value(json!([
            {"effect": "show_ply", "ply": 1, "fen": "f1"},
            {"effect": "add_mark", "mark": {"kind": "square", "square": "a1", "color": "red"}},
            {"effect": "show_ply", "ply": 3, "fen": "f3"},
            {"effect": "clear_marks"},
        ]))
        .unwrap();
        assert_eq!(coach_pointer(&effects), Some((3, "f3".to_string())));
        assert_eq!(coach_pointer(&[UiEffect::ClearMarks]), None);
    }
}
