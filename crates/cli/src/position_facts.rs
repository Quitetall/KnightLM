//! What a coach can state about a position and about every step of a line.
//!
//! stdin is JSONL `{"id"?, "fen": "...", "lines"?: [["e2e4", ...], ...]}`;
//! stdout is one JSON line per input. The position part says, for every piece,
//! who attacks it, who defends it and what pins it to its king. The line part
//! replays each line and says what each move does: what it captures, what the
//! moved piece attacks, what it uncovers, forks, leaves hanging and saves, and
//! how the material stands.
//!
//! Every field is a rules fact on the notation crate's validated position: no
//! engine, no search and no judgement of a move. The lines are the caller's.
//! `attackers` and `defenders` are geometric, as in cgt/1: a pinned piece still
//! attacks and defends. A line that stops being legal is reported up to there,
//! with the error; nothing is guessed.

use crate::facts::{name, points, side};
use anyhow::{Context, Result};
use knightlm_notation::fen::{CastlingStyle, parse_fen, write_fen};
use serde_json::{Value, json};
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{Bitboard, Board, Chess, Color, Move, Position, Role, Square};
use std::io::{BufRead, Read, Write};

fn squares(set: Bitboard) -> Vec<String> {
    set.into_iter().map(|s| s.to_string()).collect()
}

fn attackers(board: &Board, at: Square, by: Color) -> Bitboard {
    board.attacks_to(at, by, board.occupied())
}

/// Attacked by the other side and defended by nobody. A king is never hanging.
fn hanging(board: &Board, at: Square) -> bool {
    board.piece_at(at).is_some_and(|p| {
        p.role != Role::King
            && attackers(board, at, !p.color).any()
            && attackers(board, at, p.color).is_empty()
    })
}

fn hanging_of(board: &Board, color: Color) -> Bitboard {
    board
        .by_color(color)
        .into_iter()
        .filter(|&s| hanging(board, s))
        .collect()
}

/// The piece that pins `at` to its own king: removing `at` opens that line.
fn pinned_by(board: &Board, at: Square) -> Option<Square> {
    let piece = board.piece_at(at)?;
    let king = board.king_of(piece.color)?;
    if king == at {
        return None;
    }
    let occupied = board.occupied();
    let already = board.attacks_to(king, !piece.color, occupied);
    let opened = board.attacks_to(king, !piece.color, occupied.without(at)) & !already;
    opened.first()
}

fn describe(board: &Board, at: Square) -> Value {
    let p = board.piece_at(at).expect("occupied");
    json!({
        "square": at.to_string(),
        "piece": name(p.role),
        "defended": attackers(board, at, p.color).any(),
    })
}

fn pieces(board: &Board) -> Vec<Value> {
    board
        .occupied()
        .into_iter()
        .map(|s| {
            let p = board.piece_at(s).expect("occupied");
            json!({
                "square": s.to_string(),
                "piece": name(p.role),
                "color": side(p.color),
                "attackers": squares(attackers(board, s, !p.color)),
                "defenders": squares(attackers(board, s, p.color)),
                "pinned_by": pinned_by(board, s).map(|q| q.to_string()),
                "hanging": hanging(board, s),
            })
        })
        .collect()
}

fn material(board: &Board, color: Color) -> i64 {
    board
        .by_color(color)
        .into_iter()
        .map(|s| i64::from(points(board.role_at(s).expect("occupied"))))
        .sum()
}

/// White's material minus Black's, in pawns.
fn balance(board: &Board) -> i64 {
    material(board, Color::White) - material(board, Color::Black)
}

/// Where the moved piece stands afterwards (the king, for castling).
fn landing(pos: &Chess, mv: &Move) -> Square {
    mv.castling_side()
        .map_or_else(|| mv.to(), |side| side.king_to(pos.turn()))
}

/// Attacks by the mover's other pieces that the move opened.
fn uncovered(before: &Board, after: &Board, us: Color, moved_to: Square) -> Vec<Value> {
    let mut out = Vec::new();
    for s in after.by_color(us) {
        if s == moved_to || before.piece_at(s) != after.piece_at(s) {
            continue;
        }
        let new = after.attacks_from(s) & after.by_color(!us) & !before.attacks_from(s);
        for target in new {
            let mut item = describe(after, target);
            item["by"] = json!(s.to_string());
            item["by_piece"] = json!(name(after.role_at(s).expect("occupied")));
            out.push(item);
        }
    }
    out
}

/// What one legal move does. `pos` is the position before it.
fn ply(pos: &Chess, mv: &Move) -> (Value, Chess) {
    let us = pos.turn();
    let san = SanPlus::from_move(pos.clone(), *mv).to_string();
    let to = landing(pos, mv);
    let mut next = pos.clone();
    next.play_unchecked(*mv);
    let (before, after) = (pos.board(), next.board());

    let role = after.role_at(to).expect("the moved piece landed");
    let attacks = after.attacks_from(to) & after.by_color(!us);
    // Two or more targets the opponent minds losing to this piece.
    let fork: Vec<Square> = attacks
        .into_iter()
        .filter(|&s| {
            let target = after.role_at(s).expect("occupied");
            target == Role::King
                || points(target) > points(role)
                || attackers(after, s, !us).is_empty()
        })
        .collect();
    let (was, is) = (hanging_of(before, us), hanging_of(after, us));
    let from = mv.from();
    // Pieces the move leaves hanging that were not, and the moved piece itself wherever it came from.
    let hangs = is.into_iter().filter(|&s| s == to || !was.contains(s));
    let saves = was.into_iter().filter(|&s| {
        let now = if Some(s) == from { to } else { s };
        !is.contains(now)
    });
    let captured_at = mv.capture().map(|_| match mv {
        Move::EnPassant { from, to } => Square::from_coords(to.file(), from.rank()),
        _ => mv.to(),
    });
    let value = json!({
        "uci": UciMove::from_standard(*mv).to_string(),
        "san": san,
        "color": side(us),
        "piece": name(mv.role()),
        "from": from.map(|s| s.to_string()),
        "to": to.to_string(),
        "capture": mv.capture().map(name),
        "captured_at": captured_at.map(|s| s.to_string()),
        "recaptures_possible": squares(attackers(after, to, !us)),
        "promotion": mv.promotion().map(name),
        "castle": mv.castling_side().map(|s| if s.is_king_side() { "short" } else { "long" }),
        "check": next.is_check(),
        "checkmate": next.is_checkmate(),
        "stalemate": next.is_stalemate(),
        "attacks": attacks.into_iter().map(|s| describe(after, s)).collect::<Vec<_>>(),
        "fork": if fork.len() >= 2 {
            fork.into_iter().map(|s| describe(after, s)).collect::<Vec<_>>()
        } else {
            Vec::new()
        },
        "uncovers": uncovered(before, after, us, to),
        "hangs": hangs.map(|s| describe(after, s)).collect::<Vec<_>>(),
        "saves": saves.map(|s| describe(before, s)).collect::<Vec<_>>(),
        "balance": balance(after),
        "fen_after": write_fen(&next, CastlingStyle::XFen),
    });
    (value, next)
}

fn line(start: &Chess, moves: &[Value]) -> Value {
    let mut pos = start.clone();
    let mut plies = Vec::new();
    let mut error = None;
    for (i, mv) in moves.iter().enumerate() {
        let found = mv
            .as_str()
            .context("a move must be a UCI string")
            .and_then(|text| UciMove::from_ascii(text.as_bytes()).context("malformed UCI move"))
            .and_then(|uci| uci.to_move(&pos).context("illegal move"));
        match found {
            Ok(mv) => {
                let (facts, next) = ply(&pos, &mv);
                plies.push(facts);
                pos = next;
            }
            Err(e) => {
                error = Some(format!("move {}: {e}", i + 1));
                break;
            }
        }
    }
    // For the side that starts the line, in pawns.
    let sign = if start.turn().is_white() { 1 } else { -1 };
    json!({
        "plies": plies,
        "gain": sign * (balance(pos.board()) - balance(start.board())),
        "error": error,
    })
}

fn one(request: &Value) -> Result<Value> {
    let fen = request["fen"].as_str().context("fen must be a string")?;
    let pos = parse_fen(fen)?.position;
    let board = pos.board();
    let lines = match &request["lines"] {
        Value::Null => Vec::new(),
        Value::Array(lines) => lines
            .iter()
            .map(|l| Ok(line(&pos, l.as_array().context("a line must be an array")?)))
            .collect::<Result<_>>()?,
        _ => anyhow::bail!("lines must be an array of lines"),
    };
    Ok(json!({
        "ok": true,
        "turn": side(pos.turn()),
        "checkers": squares(pos.checkers()),
        "balance": balance(board),
        "points": {"white": material(board, Color::White), "black": material(board, Color::Black)},
        "pieces": pieces(board),
        "lines": lines,
    }))
}

pub fn write_position_facts(input: impl Read, mut output: impl Write) -> Result<()> {
    for line in std::io::BufReader::new(input).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line).context("bad request line")?;
        let mut reply = match one(&request) {
            Ok(facts) => facts,
            Err(error) => json!({"ok": false, "error": error.to_string()}),
        };
        if let Some(id) = request.get("id") {
            reply["id"] = id.clone();
        }
        writeln!(output, "{reply}")?;
    }
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(fen: &str, lines: Value) -> Value {
        let request = json!({"id": 7, "fen": fen, "lines": lines}).to_string();
        let mut out = Vec::new();
        write_position_facts(request.as_bytes(), &mut out).unwrap();
        let reply: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(reply["id"], 7);
        reply
    }

    fn piece<'a>(f: &'a Value, square: &str) -> &'a Value {
        let all = f["pieces"].as_array().unwrap();
        all.iter().find(|p| p["square"] == square).unwrap()
    }

    fn at(list: &Value) -> Vec<&str> {
        let all = list.as_array().unwrap();
        all.iter().map(|x| x["square"].as_str().unwrap()).collect()
    }

    #[test]
    fn attackers_defenders_pins_and_hanging_pieces() {
        // White: Ke1, Re2, Bb5. Black: Ke8, Nc6 (pinned by the bishop), Qe7, Pa6.
        let f = facts("4k3/4q3/p1n5/1B6/8/8/4R3/4K3 w - - 0 1", Value::Null);
        let knight = piece(&f, "c6");
        assert_eq!(knight["pinned_by"], "b5");
        assert_eq!(knight["attackers"], json!(["b5"]));
        assert_eq!(knight["hanging"], true);
        let bishop = piece(&f, "b5");
        assert_eq!(bishop["attackers"], json!(["a6"]));
        assert_eq!(bishop["hanging"], true);
        let rook = piece(&f, "e2");
        assert_eq!(
            (&rook["pinned_by"], &rook["defenders"], &rook["hanging"]),
            (&json!("e7"), &json!(["e1", "b5"]), &json!(false))
        );
        assert_eq!(f["balance"], 5 + 3 - 9 - 3 - 1);
        assert_eq!(f["lines"], json!([]));
    }

    #[test]
    fn a_knight_fork_that_wins_the_queen() {
        let f = facts(
            "3qk3/8/8/3N4/8/8/8/4K3 w - - 0 1",
            json!([["d5c7", "e8e7", "c7d5"]]),
        );
        let ply = &f["lines"][0]["plies"][0];
        assert_eq!(ply["san"], "Nc7+");
        // c7 is attacked by the queen, so the fork costs the knight; the facts say both.
        assert_eq!(ply["check"], true);
        assert_eq!(ply["recaptures_possible"], json!(["d8"]));
        assert_eq!(at(&ply["hangs"]), ["c7"]);
        assert_eq!(f["lines"][0]["gain"], 0);

        let f = facts(
            "q3k3/8/8/3N4/8/8/8/4K3 w - - 0 1",
            json!([["d5c7", "e8d7", "c7a8"]]),
        );
        let line = &f["lines"][0];
        assert_eq!(at(&line["plies"][0]["fork"]), ["a8", "e8"]);
        assert_eq!(line["plies"][2]["capture"], "queen");
        assert_eq!(line["gain"], 9);
    }

    #[test]
    fn a_move_uncovers_saves_and_hangs() {
        // The knight leaves e4 and opens the rook's file onto the king and a queen on the way.
        let f = facts("4k3/4q3/8/8/4N3/8/4R3/4K3 w - - 0 1", json!([["e4c5"]]));
        let ply = &f["lines"][0]["plies"][0];
        assert_eq!(at(&ply["uncovers"]), ["e7"]);
        assert_eq!(ply["uncovers"][0]["by"], "e2");

        // The pawn defends nothing once it has moved: the knight it guarded hangs.
        let f = facts("4k3/8/8/2b5/3N4/4P3/8/4K3 w - - 0 1", json!([["e3e4"]]));
        assert_eq!(at(&f["lines"][0]["plies"][0]["hangs"]), ["d4"]);

        // A hanging rook steps out of the bishop's way.
        let f = facts("4k3/8/8/2b5/3R4/8/8/4K3 w - - 0 1", json!([["d4d1"]]));
        assert_eq!(at(&f["lines"][0]["plies"][0]["saves"]), ["d4"]);
    }

    #[test]
    fn castling_en_passant_promotion_and_mate() {
        let f = facts(
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
            json!([["e1g1"], ["e1c1"]]),
        );
        let short = &f["lines"][0]["plies"][0];
        assert_eq!(
            (&short["to"], &short["castle"]),
            (&json!("g1"), &json!("short"))
        );
        assert_eq!(f["lines"][1]["plies"][0]["to"], "c1");

        let f = facts("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", json!([["e5d6"]]));
        let ply = &f["lines"][0]["plies"][0];
        assert_eq!(
            (&ply["capture"], &ply["captured_at"]),
            (&json!("pawn"), &json!("d5"))
        );
        assert_eq!(f["lines"][0]["gain"], 1);

        let f = facts("7k/P7/8/8/8/8/8/K7 w - - 0 1", json!([["a7a8q"]]));
        let ply = &f["lines"][0]["plies"][0];
        assert_eq!(
            (&ply["piece"], &ply["promotion"]),
            (&json!("pawn"), &json!("queen"))
        );
        assert_eq!(f["lines"][0]["gain"], 8);

        let f = facts("6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1", json!([["a1a8"]]));
        assert_eq!(f["lines"][0]["plies"][0]["checkmate"], true);
    }

    #[test]
    fn gain_is_for_the_side_that_starts_the_line() {
        let fen = "4k3/8/8/2b5/3R4/8/8/4K3 b - - 0 1";
        let f = facts(fen, json!([["c5d4"]]));
        assert_eq!(f["lines"][0]["gain"], 5);
        assert_eq!(f["lines"][0]["plies"][0]["balance"], -3);
    }

    #[test]
    fn an_illegal_move_ends_the_line_with_its_error() {
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let f = facts(start, json!([["e2e4", "e7e5", "e4e5"], []]));
        let line = &f["lines"][0];
        assert_eq!(line["plies"].as_array().unwrap().len(), 2);
        assert_eq!(line["error"], "move 3: illegal move");
        assert_eq!(f["lines"][1]["error"], Value::Null);
        assert_eq!(facts("not a fen", Value::Null)["ok"], false);
    }

    /// The pins and the hanging pieces are cgt/1's, on positions from random play.
    #[test]
    fn edges_agree_with_chess_graph_text() {
        use knightlm_notation::cgt::{CgtFacts, CgtVariant, render_cgt};
        for seed in 0..60 {
            let pos = crate::board_labels::random_walk(Chess::default(), 10 + seed, seed);
            let text = render_cgt(&pos, &CgtFacts::default(), CgtVariant::Full);
            let board = pos.board();
            let section = |key: &str| {
                let mut lines = text.lines().skip_while(|l| !l.starts_with(key));
                lines.next().unwrap().to_owned()
            };
            let mut hang: Vec<String> = section("hang:")["hang:".len()..]
                .split_whitespace()
                .filter(|t| *t != "-")
                .map(|t| t[1..].to_owned())
                .collect();
            hang.sort();
            let mut ours =
                squares(hanging_of(board, Color::White) | hanging_of(board, Color::Black));
            ours.sort();
            assert_eq!(ours, hang, "{text}");
            let mut pins: Vec<String> = text
                .lines()
                .skip_while(|l| *l != "pin:")
                .skip(1)
                .take_while(|l| !l.starts_with("hang"))
                .map(|l| l[1..3].to_owned())
                .collect();
            pins.sort();
            pins.dedup();
            let mut ours: Vec<String> = board
                .occupied()
                .into_iter()
                .filter(|&s| pinned_by(board, s).is_some())
                .map(|s| s.to_string())
                .collect();
            ours.sort();
            assert_eq!(ours, pins, "{text}");
        }
    }
}
