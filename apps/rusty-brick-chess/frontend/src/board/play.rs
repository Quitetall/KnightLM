//! Piece naming, move candidates and sound/description helpers.

use super::*;

pub(super) fn sound_for(events: &[brick_chess::Event]) -> Option<SoundEvent> {
    let mut sound = None;
    for event in events {
        match event {
            brick_chess::Event::Move { san, .. } => {
                sound = Some(if san.ends_with('#') {
                    SoundEvent::Checkmate
                } else if san.contains('+') {
                    SoundEvent::Check
                } else if san.contains('x') {
                    SoundEvent::Capture
                } else {
                    SoundEvent::Move
                });
            }
            // The board cannot tell a win from a loss: who "you" are is the
            // page's to know (Play sounds that). A decisive end sounds as one.
            brick_chess::Event::GameOver { result, .. } => {
                sound = Some(if result == "1/2-1/2" {
                    SoundEvent::Draw
                } else {
                    SoundEvent::Checkmate
                });
            }
            brick_chess::Event::Error { .. } => sound = Some(SoundEvent::Error),
            _ => {}
        }
    }
    sound
}

pub(super) fn piece_code(kind: Kind, color: Color) -> &'static str {
    match (kind, color) {
        (Kind::King, Color::White) => "K",
        (Kind::Queen, Color::White) => "Q",
        (Kind::Rook, Color::White) => "R",
        (Kind::Bishop, Color::White) => "B",
        (Kind::Knight, Color::White) => "N",
        (Kind::Pawn, Color::White) => "P",
        (Kind::King, Color::Black) => "k",
        (Kind::Queen, Color::Black) => "q",
        (Kind::Rook, Color::Black) => "r",
        (Kind::Bishop, Color::Black) => "b",
        (Kind::Knight, Color::Black) => "n",
        (Kind::Pawn, Color::Black) => "p",
    }
}

pub(super) fn piece_svg(set: PieceSet, kind: Kind, color: Color) -> String {
    let vb = brick_chess::pieces::view_box(set);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"{vb}\" width=\"100%\" height=\"100%\" aria-hidden=\"true\">{}</svg>",
        piece_markup(set, kind, color)
    )
}

/// A piece as a standalone icon ("wK", "bN"), always in the Cburnett set so
/// icons look the same whatever set the board uses.
pub fn piece_icon(code: &str) -> String {
    let color = if code.starts_with('b') {
        Color::Black
    } else {
        Color::White
    };
    let kind = match code.chars().nth(1) {
        Some('Q') => Kind::Queen,
        Some('R') => Kind::Rook,
        Some('B') => Kind::Bishop,
        Some('N') => Kind::Knight,
        Some('P') => Kind::Pawn,
        _ => Kind::King,
    };
    piece_svg(PieceSet::Cburnett, kind, color)
}

pub(super) fn candidates(w: &Widget, from: usize, to: usize) -> Vec<String> {
    let f = index_to_name(from);
    let t = index_to_name(to);
    w.current()
        .legal_moves()
        .into_iter()
        .filter(|m| uci_squares(m) == Some((&f, &t)))
        .collect()
}

/// Whether pressing `to` plays the picked-up piece there rather than picking
/// up what stands on `to`. Only a Chess960 king pressed onto its own rook
/// moves onto a piece of its own colour: that press is the castling move.
pub(super) fn press_plays_selection(w: &Widget, to: usize) -> bool {
    w.selection()
        .and_then(name_to_index)
        .is_some_and(|from| from != to && !candidates(w, from, to).is_empty())
}

/// The squares a UCI move goes from and to. `None` for a drop (`P@e4`), which
/// has no square it comes from, and for anything that is not a move.
pub fn uci_squares(uci: &str) -> Option<(&str, &str)> {
    let squares = (uci.get(0..2)?, uci.get(2..4)?);
    (name_to_index(squares.0).is_some() && name_to_index(squares.1).is_some()).then_some(squares)
}

/// The move a premove from `from` to `to` would be, as Chess.com and Lichess
/// allow one while the other side thinks: the piece's own pattern with every
/// other piece ignored, so a capture, a recapture onto a square your own piece
/// stands on now, or an en passant square is fine; pawns take on either
/// diagonal, and the king castles while it and that rook stand on their home
/// squares. A pawn reaching the last rank becomes a queen. Whether the move is
/// legal is checked when it is due.
pub(crate) fn premove_uci(
    board: &[Option<brick_chess::scene::PlacedPiece>; 64],
    from: usize,
    to: usize,
) -> Option<String> {
    let piece = (*board.get(from)?)?;
    if from == to || to >= 64 {
        return None;
    }
    let (ff, fr) = ((from % 8) as i32, (from / 8) as i32);
    let (tf, tr) = ((to % 8) as i32, (to / 8) as i32);
    let (df, dr) = (tf - ff, tr - fr);
    let white = piece.color == Color::White;
    let ahead = if white { 1 } else { -1 };
    let reachable = match piece.kind {
        Kind::Pawn => {
            let start = if white { 1 } else { 6 };
            (df == 0 && (dr == ahead || (fr == start && dr == 2 * ahead)))
                || (df.abs() == 1 && dr == ahead)
        }
        Kind::Knight => matches!((df.abs(), dr.abs()), (1, 2) | (2, 1)),
        Kind::Bishop => df.abs() == dr.abs(),
        Kind::Rook => df == 0 || dr == 0,
        Kind::Queen => df.abs() == dr.abs() || df == 0 || dr == 0,
        Kind::King => {
            let home = if white { 4 } else { 60 };
            let rook_home = |at: usize| {
                board[at].is_some_and(|p| p.kind == Kind::Rook && p.color == piece.color)
            };
            (df.abs() <= 1 && dr.abs() <= 1)
                || (from == home && dr == 0 && df == 2 && rook_home(home + 3))
                || (from == home && dr == 0 && df == -2 && rook_home(home - 4))
        }
    };
    if !reachable {
        return None;
    }
    let promotes = piece.kind == Kind::Pawn && tr == if white { 7 } else { 0 };
    Some(format!(
        "{}{}{}",
        index_to_name(from),
        index_to_name(to),
        if promotes { "q" } else { "" }
    ))
}

pub(super) fn is_promotion(cands: &[String]) -> bool {
    cands.iter().any(|m| m.len() > 4)
}

pub(super) fn turn_color(w: &Widget) -> Color {
    if white_to_move(&w.fen()) {
        Color::White
    } else {
        Color::Black
    }
}

pub(super) fn describe(events: &[brick_chess::Event]) -> String {
    for e in events {
        match e {
            brick_chess::Event::Move { san, .. } => return format!("played {san}"),
            brick_chess::Event::GameOver { result, reason } => {
                return format!("{result} — {reason}");
            }
            brick_chess::Event::Error { code, detail } => {
                return format!("refused: {code} ({detail})");
            }
            _ => {}
        }
    }
    String::new()
}

/// Plays `uci` and sounds the result. Does not subscribe the caller: the
/// `play` Effect runs this too.
pub(super) fn play_uci(w: RwSignal<Widget>, uci: &str) -> Vec<brick_chess::Event> {
    let events = w
        .try_update(|widget| {
            widget.apply(Command::Play {
                san: None,
                uci: Some(uci.to_owned()),
            })
        })
        .unwrap_or_default();
    if let Some(sound) = sound_for(&events) {
        sound::play(sound);
    }
    events
}

/// Tells `cb` about every move in `events`, as (uci, san, fen).
pub(super) fn report_moves(
    cb: Option<Callback<(String, String, String)>>,
    events: &[brick_chess::Event],
) {
    let Some(cb) = cb else { return };
    for event in events {
        if let brick_chess::Event::Move { uci, san, fen } = event {
            cb.run((uci.clone(), san.clone(), fen.clone()));
        }
    }
}

/// The result and the reason, when `events` end the game.
pub(super) fn game_over(events: &[brick_chess::Event]) -> Option<(String, String)> {
    events.iter().find_map(|event| match event {
        brick_chess::Event::GameOver { result, reason } => Some((result.clone(), reason.clone())),
        _ => None,
    })
}

/// The CSS colour of a shape brush: a variable, so Settings can change it.
pub(super) fn shape_color(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "blue" => "var(--arrow-blue)",
        "red" => "var(--arrow-red)",
        "yellow" => "var(--arrow-yellow)",
        _ => "var(--arrow-green)",
    }
}

pub(super) fn display_xy(square: &str, orientation: Orientation) -> Option<(f64, f64)> {
    let idx = name_to_index(square)?;
    let file = (idx % 8) as f64;
    let rank = (idx / 8) as f64;
    Some(match orientation {
        Orientation::White => (file, 7.0 - rank),
        Orientation::Black => (7.0 - file, rank),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        SoundEvent, game_over, premove_uci, press_plays_selection, sound_for, uci_squares,
    };

    #[test]
    fn a_board_sounds_an_end_without_taking_a_side() {
        let over = |result: &str| brick_chess::Event::GameOver {
            result: result.into(),
            reason: "x".into(),
        };
        assert_eq!(sound_for(&[over("0-1")]), Some(SoundEvent::Checkmate));
        assert_eq!(sound_for(&[over("1-0")]), Some(SoundEvent::Checkmate));
        assert_eq!(sound_for(&[over("1/2-1/2")]), Some(SoundEvent::Draw));
    }
    use brick_chess::scene::{Color, Kind, PlacedPiece, name_to_index};

    #[test]
    fn the_board_ends_a_game_on_the_75_move_rule() {
        let mut board = brick_chess::Widget::new();
        board.apply(brick_chess::Command::LoadFen {
            fen: "8/8/8/8/8/k7/8/K6R w - - 148 120".into(),
        });
        let mut play = |uci: &str| {
            game_over(&board.apply(brick_chess::Command::Play {
                san: None,
                uci: Some(uci.into()),
            }))
        };
        assert_eq!(play("h1h2"), None);
        let (result, _) = play("a3b3").expect("150 moves without a capture or a pawn move");
        assert_eq!(result, "1/2-1/2");
    }

    #[test]
    fn a_chess960_king_pressed_onto_its_rook_castles_instead_of_picking_it_up() {
        let mut w = brick_chess::Widget::new();
        w.apply(brick_chess::Command::LoadPgn {
            pgn: "[Variant \"chess960\"]\n[SetUp \"1\"]\n[FEN \"bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w KQkq - 0 1\"]\n\n1. Ng3 Ng6 *".into(),
        });
        let at = |square: &str| name_to_index(square).unwrap();
        w.apply(brick_chess::Command::Select {
            square: "g1".into(),
        });
        assert!(press_plays_selection(&w, at("h1")), "g1h1 castles");
        // Another of your own pieces is picked up, as in standard chess.
        assert!(!press_plays_selection(&w, at("g2")));
        assert!(!press_plays_selection(&w, at("g1")));

        let mut standard = brick_chess::Widget::new();
        standard.apply(brick_chess::Command::Select {
            square: "g1".into(),
        });
        assert!(
            !press_plays_selection(&standard, at("h1")),
            "a knight does not take its rook"
        );
        assert!(!press_plays_selection(&standard, at("e1")));
    }

    #[test]
    fn only_a_move_between_two_squares_has_squares() {
        assert_eq!(uci_squares("e2e4"), Some(("e2", "e4")));
        assert_eq!(uci_squares("b7b8q"), Some(("b7", "b8")));
        for not_squares in ["P@e4", "e2", "e2z9", "é2e4", ""] {
            assert_eq!(uci_squares(not_squares), None, "{not_squares}");
        }
    }

    fn board(pieces: &[(&str, Color, Kind)]) -> [Option<PlacedPiece>; 64] {
        let mut board = [None; 64];
        for (square, color, kind) in pieces {
            board[name_to_index(square).unwrap()] = Some(PlacedPiece {
                color: *color,
                kind: *kind,
            });
        }
        board
    }
    fn uci(board: &[Option<PlacedPiece>; 64], from: &str, to: &str) -> Option<String> {
        premove_uci(
            board,
            name_to_index(from).unwrap(),
            name_to_index(to).unwrap(),
        )
    }

    #[test]
    fn pawns_premove_captures_en_passant_and_promotion() {
        let b = board(&[
            ("e2", Color::White, Kind::Pawn),
            ("e5", Color::White, Kind::Pawn),
            ("b7", Color::White, Kind::Pawn),
            ("d7", Color::Black, Kind::Pawn),
        ]);
        assert_eq!(uci(&b, "e2", "e4").as_deref(), Some("e2e4"));
        assert_eq!(
            uci(&b, "e2", "d3").as_deref(),
            Some("e2d3"),
            "a capture onto an empty square"
        );
        assert_eq!(
            uci(&b, "e5", "d6").as_deref(),
            Some("e5d6"),
            "en passant after ...d5"
        );
        assert_eq!(uci(&b, "b7", "b8").as_deref(), Some("b7b8q"));
        assert_eq!(uci(&b, "e5", "e7"), None, "two steps only from the start");
        assert_eq!(uci(&b, "e2", "e1"), None, "pawns do not go back");
        assert_eq!(uci(&b, "d7", "d5").as_deref(), Some("d7d5"));
    }

    #[test]
    fn pieces_premove_through_and_onto_any_square_on_their_lines() {
        let b = board(&[
            ("c1", Color::White, Kind::Bishop),
            ("d2", Color::White, Kind::Pawn),
            ("g1", Color::White, Kind::Knight),
            ("b1", Color::White, Kind::Knight),
            ("a1", Color::White, Kind::Rook),
        ]);
        assert_eq!(
            uci(&b, "c1", "h6").as_deref(),
            Some("c1h6"),
            "past its own pawn on d2"
        );
        assert_eq!(uci(&b, "g1", "e2").as_deref(), Some("g1e2"));
        assert_eq!(
            uci(&b, "b1", "d2").as_deref(),
            Some("b1d2"),
            "a recapture square your own pawn stands on"
        );
        assert_eq!(uci(&b, "g1", "g3"), None);
        assert_eq!(uci(&b, "a1", "a8").as_deref(), Some("a1a8"));
        assert_eq!(uci(&b, "a1", "b2"), None);
    }

    #[test]
    fn the_king_castles_from_home_with_its_rook_there() {
        let b = board(&[
            ("e1", Color::White, Kind::King),
            ("h1", Color::White, Kind::Rook),
            ("e8", Color::Black, Kind::King),
            ("a8", Color::Black, Kind::Rook),
        ]);
        assert_eq!(uci(&b, "e1", "g1").as_deref(), Some("e1g1"));
        assert_eq!(uci(&b, "e1", "c1"), None, "no rook on a1");
        assert_eq!(uci(&b, "e8", "c8").as_deref(), Some("e8c8"));
        assert_eq!(uci(&b, "e1", "f2").as_deref(), Some("e1f2"));
        assert_eq!(uci(&b, "e1", "e3"), None);
    }
}
