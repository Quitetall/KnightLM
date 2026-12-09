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
            brick_chess::Event::GameOver { result, .. } => {
                sound = Some(if result == "1/2-1/2" {
                    SoundEvent::Draw
                } else {
                    SoundEvent::Victory
                });
            }
            brick_chess::Event::Error { .. } => sound = Some(SoundEvent::Error),
            _ => {}
        }
    }
    sound
}

pub(super) fn piece_name(kind: Kind, color: Color) -> &'static str {
    match (kind, color) {
        (Kind::King, Color::White) => "white king",
        (Kind::Queen, Color::White) => "white queen",
        (Kind::Rook, Color::White) => "white rook",
        (Kind::Bishop, Color::White) => "white bishop",
        (Kind::Knight, Color::White) => "white knight",
        (Kind::Pawn, Color::White) => "white pawn",
        (Kind::King, Color::Black) => "black king",
        (Kind::Queen, Color::Black) => "black queen",
        (Kind::Rook, Color::Black) => "black rook",
        (Kind::Bishop, Color::Black) => "black bishop",
        (Kind::Knight, Color::Black) => "black knight",
        (Kind::Pawn, Color::Black) => "black pawn",
    }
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
        .filter(|m| m.len() >= 4 && m[0..2] == f && m[2..4] == t)
        .collect()
}

pub(super) fn is_promotion(cands: &[String]) -> bool {
    cands.iter().any(|m| m.len() > 4)
}

pub(super) fn turn_color(w: &Widget) -> Color {
    if w.fen().split_whitespace().nth(1) == Some("b") {
        Color::Black
    } else {
        Color::White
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

pub(super) fn apply_play(w: &RwSignal<Widget>, uci: &str) -> Vec<brick_chess::Event> {
    let mut widget = w.get();
    let events = widget.apply(Command::Play {
        san: None,
        uci: Some(uci.to_owned()),
    });
    w.set(widget);
    events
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
