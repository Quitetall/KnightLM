//! Captured pieces and material balance.

use super::*;

// ---------------------------------------------------------------------------
// Captured pieces and material
// ---------------------------------------------------------------------------

pub(super) fn kind_index(k: Kind) -> usize {
    match k {
        Kind::King => 0,
        Kind::Queen => 1,
        Kind::Rook => 2,
        Kind::Bishop => 3,
        Kind::Knight => 4,
        Kind::Pawn => 5,
    }
}

pub(super) fn value(k: Kind) -> i32 {
    match k {
        Kind::Pawn => 1,
        Kind::Knight | Kind::Bishop => 3,
        Kind::Rook => 5,
        Kind::Queen => 9,
        Kind::King => 0,
    }
}

pub(super) fn count_fen(fen: &str) -> [[u32; 6]; 2] {
    let mut counts = [[0u32; 6]; 2];
    for c in fen.split_whitespace().next().unwrap_or("").chars() {
        let (side, lower) = if c.is_ascii_uppercase() {
            (0, c.to_ascii_lowercase())
        } else {
            (1, c)
        };
        let kind = match lower {
            'k' => Some(Kind::King),
            'q' => Some(Kind::Queen),
            'r' => Some(Kind::Rook),
            'b' => Some(Kind::Bishop),
            'n' => Some(Kind::Knight),
            'p' => Some(Kind::Pawn),
            _ => None,
        };
        if let Some(k) = kind {
            counts[side][kind_index(k)] += 1;
        }
    }
    counts
}

pub(super) fn count_board(w: &Widget) -> [[u32; 6]; 2] {
    let mut counts = [[0u32; 6]; 2];
    for p in w.scene().board.iter().flatten() {
        let side = if p.color == Color::White { 0 } else { 1 };
        counts[side][kind_index(p.kind)] += 1;
    }
    counts
}

pub(super) fn captured_list(w: &Widget, side: usize) -> Vec<Kind> {
    let initial = count_fen(&w.initial_fen());
    let current = count_board(w);
    let mut out = Vec::new();
    for i in 0..6 {
        let missing = initial[side][i].saturating_sub(current[side][i]);
        for _ in 0..missing {
            out.push(kind_from_index(i));
        }
    }
    out
}

pub(super) fn kind_from_index(i: usize) -> Kind {
    match i {
        0 => Kind::King,
        1 => Kind::Queen,
        2 => Kind::Rook,
        3 => Kind::Bishop,
        4 => Kind::Knight,
        _ => Kind::Pawn,
    }
}

pub(super) fn material(w: &Widget) -> i32 {
    let mut diff = 0;
    for p in w.scene().board.iter().flatten() {
        let v = value(p.kind);
        diff += if p.color == Color::White { v } else { -v };
    }
    diff
}
