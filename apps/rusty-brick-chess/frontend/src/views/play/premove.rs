//! Premoves: moves queued while the other side thinks. Each is shown on the
//! board before it is played, and played on your turn if it is still legal
//! there. Pure functions of FENs, so all of it is unit-tested on the host.

use rbc_wire::Side;

use super::seats::other;

/// Whether `uci` is a legal move in `fen`.
pub(super) fn premove_legal(fen: &str, uci: &str) -> bool {
    after_move(fen, uci).is_some()
}

/// `fen` after `uci`, when that move is legal there.
pub(super) fn after_move(fen: &str, uci: &str) -> Option<String> {
    let mut board = brick_chess::Widget::new();
    board.apply(brick_chess::Command::LoadFen {
        fen: fen.to_owned(),
    });
    board
        .apply(brick_chess::Command::Play {
            san: None,
            uci: Some(uci.to_owned()),
        })
        .iter()
        .any(|event| matches!(event, brick_chess::Event::Move { .. }))
        .then(|| board.fen())
}

/// The position with `side` to move, for picking a premove while the other side
/// thinks; `None` when that position is not one a board can hold (the side
/// that would not be moving is in check).
fn premove_fen(fen: &str, side: Side) -> Option<String> {
    let mut fields: Vec<&str> = fen.split_whitespace().collect();
    if fields.len() < 4 {
        return None;
    }
    fields[1] = match side {
        Side::White => "w",
        Side::Black => "b",
    };
    fields[3] = "-";
    let flipped = fields.join(" ");
    let mut board = brick_chess::Widget::new();
    board.apply(brick_chess::Command::LoadFen {
        fen: flipped.clone(),
    });
    // A refused FEN leaves the start position behind.
    let loaded = board.fen();
    (loaded.split_whitespace().next() == flipped.split_whitespace().next()).then_some(flipped)
}

/// The board you premove on: the live position with you to move and every
/// queued premove shown on it, each followed by your turn again. A premove need
/// not be legal yet (a capture of a piece that is not there, a castle through a
/// square the other side attacks), so queued moves are shown by moving the
/// pieces (`premove_shown`), not played. The flag says whether another premove
/// can be added; it cannot once the board would not hold the position (your
/// premove leaves the other king in check). `None` when even the first premove
/// board cannot be set up.
pub(super) fn premove_board(fen: &str, you: Side, queue: &[String]) -> Option<(String, bool)> {
    let mut current = premove_fen(fen, you)?;
    for uci in queue {
        let Some(after) = premove_shown(&current, uci) else {
            return Some((current, false));
        };
        match premove_fen(&after, you) {
            Some(next) => current = next,
            // A check: shown with the other side to move, and the queue ends.
            None => return Some((premove_fen(&after, other(you)).unwrap_or(current), false)),
        }
    }
    Some((current, true))
}

/// `fen` with the pieces moved as `uci` would move them: the piece goes to its
/// square (taking what stands there), a castling king brings its rook, a pawn
/// taking en passant removes the pawn it passes, and a promotion names the new
/// piece. The side to move is left for `premove_fen`.
fn premove_shown(fen: &str, uci: &str) -> Option<String> {
    let mut fields: Vec<String> = fen.split_whitespace().map(str::to_owned).collect();
    let mut squares = crate::model::pieces_from_fen(fen);
    let square = |name: &str| brick_chess::scene::name_to_index(name);
    let from = square(uci.get(0..2)?)?;
    let to = square(uci.get(2..4)?)?;
    let piece = squares[from]?;
    let white = piece.is_ascii_uppercase();
    let lower = piece.to_ascii_lowercase();
    if lower == 'p' && from % 8 != to % 8 && squares[to].is_none() {
        // En passant: the pawn beside, if one of the other side's stands there.
        let beside = from / 8 * 8 + to % 8;
        let theirs = if white { 'p' } else { 'P' };
        if squares[beside] == Some(theirs) {
            squares[beside] = None;
        }
    }
    if lower == 'k' && from / 8 == to / 8 && from.abs_diff(to) == 2 {
        let (rook_from, rook_to) = if to > from {
            (from + 3, from + 1)
        } else {
            (from.checked_sub(4)?, from - 1)
        };
        let rook = squares.get_mut(rook_from)?.take();
        *squares.get_mut(rook_to)? = rook;
    }
    squares[from] = None;
    squares[to] = Some(match uci.chars().nth(4) {
        Some(promoted) if white => promoted.to_ascii_uppercase(),
        Some(promoted) => promoted.to_ascii_lowercase(),
        None => piece,
    });
    *fields.first_mut()? = crate::model::placement_from_pieces(&squares);
    // Castling rights follow the pieces, as after a real move: a board will not
    // hold a position whose rights name a king or rook that has left home.
    if let Some(rights) = fields.get_mut(2) {
        let mut kept: String = rights
            .chars()
            .filter(|right| {
                let gone = match right {
                    'K' => (white && lower == 'k') || [from, to].contains(&7),
                    'Q' => (white && lower == 'k') || [from, to].contains(&0),
                    'k' => (!white && lower == 'k') || [from, to].contains(&63),
                    'q' => (!white && lower == 'k') || [from, to].contains(&56),
                    _ => true,
                };
                !gone
            })
            .collect();
        if kept.is_empty() {
            kept.push('-');
        }
        *rights = kept;
    }
    if let Some(ep) = fields.get_mut(3) {
        *ep = "-".to_owned();
    }
    Some(fields.join(" "))
}

#[cfg(test)]
mod tests {
    use super::{after_move, premove_board, premove_fen, premove_legal, premove_shown};
    use rbc_wire::Side;

    const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";

    /// The board shows a move still on its way to the server as played.
    #[test]
    fn a_move_being_sent_is_shown_played() {
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let after = after_move(start, "e2e4").expect("e4 is legal");
        assert!(
            after.starts_with("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b "),
            "{after}"
        );
        assert_eq!(after_move(start, "e2e5"), None);
    }

    #[test]
    fn white_picks_a_premove_while_black_thinks() {
        let fen = premove_fen(AFTER_E4, Side::White).expect("white can premove here");
        assert!(fen.contains(" w KQkq - "), "{fen}");
        assert!(premove_legal(&fen, "g1f3"));
    }

    #[test]
    fn a_premove_is_checked_against_the_position_it_meets() {
        // Black answered ...e5: d2d4 is still legal, e4e5 no longer is.
        let after = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2";
        assert!(premove_legal(after, "d2d4"));
        assert!(!premove_legal(after, "e4e5"));
        assert!(!premove_legal(after, "zz99"));
    }

    #[test]
    fn no_premove_board_when_the_waiting_side_would_be_in_check() {
        // Black to move and in check from the e-file rook: white cannot be "to move" here.
        let check = "4k3/8/8/8/8/8/8/4R1K1 b - - 0 1";
        assert_eq!(premove_fen(check, Side::White), None);
        assert_eq!(premove_fen("garbage", Side::White), None);
    }

    #[test]
    fn queued_premoves_play_out_on_the_premove_board() {
        let queue = vec!["g1f3".to_string(), "f1c4".to_string()];
        let (fen, more) = premove_board(AFTER_E4, Side::White, &queue).unwrap();
        // Both moves made, and White to move again for a third.
        assert!(
            fen.starts_with("rnbqkbnr/pppppppp/8/8/2B1P3/5N2/PPPP1PPP/RNBQK2R w"),
            "{fen}"
        );
        assert!(more);
    }

    #[test]
    fn a_premove_that_gives_check_ends_the_queue() {
        // Bb5+ leaves Black in check, so White cannot be "to move" again.
        let fen = "rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2";
        let (board, more) = premove_board(fen, Side::White, &["f1b5".to_string()]).unwrap();
        assert!(!more, "a third premove was allowed after a check");
        assert!(board.contains(" b "), "{board}");
    }

    #[test]
    fn a_premove_capture_is_shown_on_an_empty_square() {
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2";
        let (board, more) = premove_board(fen, Side::White, &["f3d4".into()]).unwrap();
        assert!(
            board.starts_with("rnbqkbnr/pppp1ppp/8/4p3/3NP3/8/PPPP1PPP/RNBQKB1R w"),
            "{board}"
        );
        assert!(more);
    }

    #[test]
    fn castling_brings_the_rook_and_en_passant_takes_the_pawn() {
        let castled = premove_shown("4k3/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1").unwrap();
        assert!(castled.starts_with("4k3/8/8/8/8/8/8/5RK1 "), "{castled}");
        let ep = premove_shown("4k3/8/8/3pP3/8/8/8/4K3 w - - 0 1", "e5d6").unwrap();
        assert!(ep.starts_with("4k3/8/3P4/8/8/8/8/4K3 "), "{ep}");
        let promoted = premove_shown("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1", "b7b8q").unwrap();
        assert!(promoted.starts_with("1Q2k3/8/"), "{promoted}");
    }

    #[test]
    fn a_castling_premove_shows_the_castled_king_and_rook() {
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/3P1N2/PPP1BPPP/RNBQK2R b KQkq - 1 4";
        let (board, more) = premove_board(fen, Side::White, &["e1g1".into()]).unwrap();
        assert!(
            board.starts_with("rnbqkbnr/pppp1ppp/8/4p3/4P3/3P1N2/PPP1BPPP/RNBQ1RK1 w"),
            "{board}"
        );
        assert!(more);
    }
}
