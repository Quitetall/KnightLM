//! Moves typed as text, for the command bar and text mode: SAN (`Nf3`, `exd5`,
//! `e8=Q+`), UCI (`g1f3`, `e7e8q`), castling with zeros (`0-0`) and lower-case
//! piece letters (`nf3`) when no pawn move reads the same.

use knightlm_core::state::{castling_mode_for_fen, parse_variant_fen, variant_for_name};
use shakmaty::{
    CastlingMode, Position,
    san::{San, SanPlus},
    uci::UciMove,
};

/// The UCI of the legal move `text` names in the position, or `None` when it
/// names no legal move. `variant` is a variant name as the app stores it.
pub fn parse_move_text(fen: &str, variant: &str, text: &str) -> Option<String> {
    let mode = if variant.eq_ignore_ascii_case("chess960") {
        CastlingMode::Chess960
    } else {
        castling_mode_for_fen(fen)
    };
    let (pos, mode) = parse_variant_fen(fen, variant_for_name(variant), mode).ok()?;
    let raw = text.trim().trim_end_matches(['+', '#', '!', '?']);
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if is_uci(&lower) {
        let mv = UciMove::from_ascii(lower.as_bytes())
            .ok()?
            .to_move(&pos)
            .ok()?;
        return Some(mv.to_uci(mode).to_string());
    }
    let castle = match raw {
        "0-0" | "o-o" => Some("O-O"),
        "0-0-0" | "o-o-o" => Some("O-O-O"),
        _ => None,
    };
    let san_text = castle.map(str::to_owned).unwrap_or_else(|| raw.to_owned());
    let to_uci = |s: &str| {
        let mv = San::from_ascii(s.as_bytes()).ok()?.to_move(&pos).ok()?;
        Some(mv.to_uci(mode).to_string())
    };
    if let Some(uci) = to_uci(&san_text) {
        return Some(uci);
    }
    // `nf3` for `Nf3`. Tried only after the text failed as written, so `bxc3`
    // stays a pawn capture whenever one is legal.
    let mut chars = san_text.chars();
    match chars.next() {
        Some(c @ ('n' | 'b' | 'r' | 'q' | 'k')) if san_text.len() > 2 => {
            to_uci(&format!("{}{}", c.to_ascii_uppercase(), chars.as_str()))
        }
        _ => None,
    }
}

/// Every legal move in the position, in SAN with check marks, sorted. Empty
/// when the FEN does not read.
pub fn legal_sans(fen: &str, variant: &str) -> Vec<String> {
    let mode = if variant.eq_ignore_ascii_case("chess960") {
        CastlingMode::Chess960
    } else {
        castling_mode_for_fen(fen)
    };
    let Ok((pos, _)) = parse_variant_fen(fen, variant_for_name(variant), mode) else {
        return Vec::new();
    };
    let mut out: Vec<String> = pos
        .legal_moves()
        .into_iter()
        .map(|mv| SanPlus::from_move(pos.clone(), mv).to_string())
        .collect();
    out.sort();
    out
}

fn is_uci(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() == 4 || (b.len() == 5 && b"qrbn".contains(&b[4])))
        && (b'a'..=b'h').contains(&b[0])
        && (b'1'..=b'8').contains(&b[1])
        && (b'a'..=b'h').contains(&b[2])
        && (b'1'..=b'8').contains(&b[3])
}

#[cfg(test)]
mod tests {
    use super::{legal_sans, parse_move_text};

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    // White can castle both ways; the b2 pawn can take the knight on a3.
    const CASTLE: &str = "r3k2r/8/8/8/8/n7/1P6/R3K2R w KQkq - 0 1";
    const PROMO: &str = "8/4P3/8/8/8/8/k7/4K3 w - - 0 1";

    fn p(fen: &str, text: &str) -> Option<String> {
        parse_move_text(fen, "standard", text)
    }

    #[test]
    fn reads_san_uci_and_forgiving_forms() {
        assert_eq!(p(START, "e4").as_deref(), Some("e2e4"));
        assert_eq!(p(START, "Nf3").as_deref(), Some("g1f3"));
        assert_eq!(p(START, "nf3").as_deref(), Some("g1f3"));
        assert_eq!(p(START, "Nf3!?").as_deref(), Some("g1f3"));
        assert_eq!(p(START, " g1f3 ").as_deref(), Some("g1f3"));
        assert_eq!(p(CASTLE, "O-O").as_deref(), Some("e1g1"));
        assert_eq!(p(CASTLE, "0-0-0").as_deref(), Some("e1c1"));
        assert_eq!(p(PROMO, "e8=Q+").as_deref(), Some("e7e8q"));
        assert_eq!(p(PROMO, "e7e8n").as_deref(), Some("e7e8n"));
    }

    #[test]
    fn lists_the_legal_moves_in_san() {
        let start = legal_sans(START, "standard");
        assert_eq!(start.len(), 20);
        assert!(start.contains(&"Nf3".to_owned()) && start.contains(&"e4".to_owned()));
        assert!(legal_sans(CASTLE, "standard").contains(&"O-O".to_owned()));
        assert!(legal_sans("not a fen", "standard").is_empty());
    }

    #[test]
    fn a_pawn_capture_is_not_read_as_a_bishop_move() {
        assert_eq!(p(CASTLE, "bxa3").as_deref(), Some("b2a3"));
    }

    #[test]
    fn refuses_what_is_not_a_legal_move() {
        assert_eq!(p(START, "Ke2"), None);
        assert_eq!(p(START, "e5"), None);
        assert_eq!(p(START, "e2e5"), None);
        assert_eq!(p(START, "hello"), None);
        assert_eq!(p(START, ""), None);
        assert_eq!(p("not a fen", "e4"), None);
    }
}
