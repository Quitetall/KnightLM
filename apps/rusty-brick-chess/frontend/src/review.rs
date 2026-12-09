//! Game Review: the pure part. Turns a game and its engine report into what
//! the Review page shows: the positions, White's winning chances, the moves
//! that mattered and the sentences the coach says about them. No signals, no
//! requests, so all of it is unit-tested.
//!
//! The numbers come from the server's report (`brick-chess-analysis`): Lichess
//! labels (a drop in winning chances of 10 points is an inaccuracy, 20 a
//! mistake, 30 a blunder) and Lichess game accuracy.

use crate::api::{AnalyzedMove, GameReport, LabelCounts};

/// The labels the review counts, best first, as the report names them.
pub const LABELS: [&str; 5] = ["best", "good", "inaccuracy", "mistake", "blunder"];

/// One position of the game: its FEN and the move that led to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub fen: String,
    /// `None` for the start position.
    pub played: Option<Played>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub san: String,
    pub uci: String,
}

/// Replay `sans` from `fen`. Stops at the first move that does not play, so
/// the result always holds the start position.
pub fn replay(fen: &str, sans: &[String], variant: &str) -> Vec<Step> {
    let mut board = brick_chess::Widget::new();
    if variant != "standard" && !variant.is_empty() {
        board.apply(brick_chess::Command::SetVariant {
            variant: variant.to_owned(),
        });
    }
    board.apply(brick_chess::Command::LoadFen {
        fen: fen.to_owned(),
    });
    let mut steps = vec![Step {
        fen: board.fen(),
        played: None,
    }];
    for san in sans {
        let moved = board
            .apply(brick_chess::Command::Play {
                san: Some(san.clone()),
                uci: None,
            })
            .into_iter()
            .find_map(|event| match event {
                brick_chess::Event::Move { uci, san, fen } => Some((uci, san, fen)),
                _ => None,
            });
        let Some((uci, san, fen)) = moved else {
            break;
        };
        steps.push(Step {
            fen,
            played: Some(Played { san, uci }),
        });
    }
    steps
}

/// The SAN of `uci` in `fen`, if it is legal there.
pub fn san_of(fen: &str, uci: &str, variant: &str) -> Option<String> {
    let mut board = brick_chess::Widget::new();
    if variant != "standard" && !variant.is_empty() {
        board.apply(brick_chess::Command::SetVariant {
            variant: variant.to_owned(),
        });
    }
    board.apply(brick_chess::Command::LoadFen {
        fen: fen.to_owned(),
    });
    board
        .apply(brick_chess::Command::Play {
            san: None,
            uci: Some(uci.to_owned()),
        })
        .into_iter()
        .find_map(|event| match event {
            brick_chess::Event::Move { san, .. } => Some(san),
            _ => None,
        })
}

/// Whether White makes the first move of a game starting at `fen`.
pub fn white_first(fen: &str) -> bool {
    fen.split_whitespace().nth(1) != Some("b")
}

/// Whether the move at `ply` (0 = the first move) is White's.
pub fn is_white(ply: usize, white_first: bool) -> bool {
    ply.is_multiple_of(2) == white_first
}

/// White's winning chances (0 to 100) in every position, the start first:
/// one more entry than moves. The report gives each move's chances from the
/// mover's side; this turns them all to White's.
pub fn white_series(report: &GameReport, white_first: bool) -> Vec<f64> {
    let mut series = Vec::with_capacity(report.moves.len() + 1);
    for (ply, m) in report.moves.iter().enumerate() {
        let white = is_white(ply, white_first);
        let side = |w: f64| if white { w } else { 100.0 - w };
        if ply == 0 {
            series.push(side(m.win_before));
        }
        series.push(side(m.win_after));
    }
    series
}

/// How many points of winning chances the mover gave away.
pub fn drop(m: &AnalyzedMove) -> f64 {
    (m.win_before - m.win_after).max(0.0)
}

/// The plies (0 = the first move) worth stopping at: mistakes and blunders,
/// the costliest first, at most `limit`, then in game order. With none, the
/// costliest inaccuracies stand in.
pub fn key_moments(report: &GameReport, limit: usize) -> Vec<usize> {
    let pick = |labels: &[&str]| {
        let mut plies: Vec<usize> = report
            .moves
            .iter()
            .enumerate()
            .filter(|(_, m)| labels.contains(&m.lichess.as_str()))
            .map(|(ply, _)| ply)
            .collect();
        plies.sort_by(|a, b| drop(&report.moves[*b]).total_cmp(&drop(&report.moves[*a])));
        plies.truncate(limit);
        plies.sort_unstable();
        plies
    };
    let serious = pick(&["mistake", "blunder"]);
    if serious.is_empty() {
        pick(&["inaccuracy"])
    } else {
        serious
    }
}

/// A side's counts in the order of [`LABELS`]. Lichess never says
/// "excellent"; were it to appear, it counts as good.
pub fn tally(counts: &LabelCounts) -> [usize; 5] {
    [
        counts.best,
        counts.good + counts.excellent,
        counts.inaccuracy,
        counts.mistake,
        counts.blunder,
    ]
}

/// The annotation glyph for a label ("" for one that needs none).
pub fn glyph(label: &str) -> &'static str {
    match label {
        "inaccuracy" => "?!",
        "mistake" => "?",
        "blunder" => "??",
        "best" => "★",
        "good" => "✓",
        _ => "",
    }
}

/// "12." for White's move, "12…" for Black's, counting from the start FEN's
/// move number.
pub fn move_number(ply: usize, start_fen: &str) -> String {
    let first = start_fen
        .split_whitespace()
        .nth(5)
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1);
    let wf = white_first(start_fen);
    // Plies counted as if the game had started with White.
    let offset = ply + usize::from(!wf);
    let number = first + offset / 2;
    if offset.is_multiple_of(2) {
        format!("{number}.")
    } else {
        format!("{number}…")
    }
}

/// An engine line (UCI moves from `fen`) as numbered SAN: "3… a6 4. Ba4 Nf6".
/// `None` when a move is not legal where it is played.
pub fn line_text(fen: &str, uci: &[String], variant: &str) -> Option<String> {
    let mut board = brick_chess::Widget::new();
    if variant != "standard" && !variant.is_empty() {
        board.apply(brick_chess::Command::SetVariant {
            variant: variant.to_owned(),
        });
    }
    board.apply(brick_chess::Command::LoadFen {
        fen: fen.to_owned(),
    });
    let mut out = Vec::with_capacity(uci.len());
    for (ply, mv) in uci.iter().enumerate() {
        let san = board
            .apply(brick_chess::Command::Play {
                san: None,
                uci: Some(mv.clone()),
            })
            .into_iter()
            .find_map(|event| match event {
                brick_chess::Event::Move { san, .. } => Some(san),
                _ => None,
            })?;
        let number = move_number(ply, fen);
        if ply == 0 || number.ends_with('.') {
            out.push(format!("{number} {san}"));
        } else {
            out.push(san);
        }
    }
    Some(out.join(" "))
}

/// Rounds a winning chance to a whole percent, for sentences.
pub fn pct(w: f64) -> String {
    format!("{:.0}%", w.clamp(0.0, 100.0))
}

/// The biggest single swing of the game: the ply whose move gave away most.
pub fn turning_point(report: &GameReport) -> Option<usize> {
    report
        .moves
        .iter()
        .enumerate()
        .filter(|(_, m)| m.lichess == "mistake" || m.lichess == "blunder")
        .max_by(|a, b| drop(a.1).total_cmp(&drop(b.1)))
        .map(|(ply, _)| ply)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_engine_line_reads_as_numbered_san() {
        let fen = "r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3";
        let line: Vec<String> = ["a7a6", "b5a4", "g8f6"].map(String::from).into();
        assert_eq!(
            super::line_text(fen, &line, "standard").as_deref(),
            Some("3… a6 4. Ba4 Nf6")
        );
        let white = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let opening: Vec<String> = ["e2e4", "e7e5"].map(String::from).into();
        assert_eq!(
            super::line_text(white, &opening, "standard").as_deref(),
            Some("1. e4 e5")
        );
        let illegal: Vec<String> = ["e2e5"].map(String::from).into();
        assert_eq!(super::line_text(white, &illegal, "standard"), None);
    }

    use super::*;
    use crate::api::{AnalyzedMove, GameReport, LabelCounts};

    fn mv(san: &str, label: &str, before: f64, after: f64) -> AnalyzedMove {
        AnalyzedMove {
            ply: 0,
            san: san.into(),
            uci: String::new(),
            lichess: label.into(),
            expected_points: label.into(),
            win_before: before,
            win_after: after,
            accuracy: 0.0,
            best_move: None,
        }
    }

    fn report(moves: Vec<AnalyzedMove>) -> GameReport {
        GameReport {
            moves,
            white_accuracy: None,
            black_accuracy: None,
            lichess_counts: LabelCounts::default(),
            expected_points_counts: LabelCounts::default(),
            white_counts: LabelCounts::default(),
            black_counts: LabelCounts::default(),
        }
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn replay_keeps_every_position_and_the_moves_as_played() {
        let sans: Vec<String> = ["e4", "e5", "Nf3"].map(String::from).to_vec();
        let steps = replay(START, &sans, "standard");
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].played, None);
        assert_eq!(steps[3].played.as_ref().unwrap().uci, "g1f3");
        assert!(steps[3].fen.starts_with("rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/"));
    }

    #[test]
    fn replay_stops_at_a_move_that_does_not_play() {
        let sans: Vec<String> = ["e4", "Ke3", "e5"].map(String::from).to_vec();
        assert_eq!(replay(START, &sans, "standard").len(), 2);
    }

    #[test]
    fn best_moves_are_named_in_san() {
        assert_eq!(san_of(START, "g1f3", "standard").as_deref(), Some("Nf3"));
        assert_eq!(san_of(START, "e2e5", "standard"), None);
    }

    #[test]
    fn the_series_is_from_whites_side_throughout() {
        // White keeps 55%; Black's reply leaves Black on 30%, i.e. White on 70%.
        let r = report(vec![
            mv("e4", "best", 52.0, 55.0),
            mv("f6", "mistake", 45.0, 30.0),
        ]);
        assert_eq!(white_series(&r, true), vec![52.0, 55.0, 70.0]);
        // With Black to move first, the first entry is Black's view turned.
        assert_eq!(white_series(&r, false), vec![48.0, 45.0, 30.0]);
    }

    #[test]
    fn key_moments_are_the_costliest_serious_errors_in_game_order() {
        let r = report(vec![
            mv("a", "mistake", 50.0, 28.0),
            mv("b", "inaccuracy", 50.0, 38.0),
            mv("c", "blunder", 60.0, 10.0),
            mv("d", "mistake", 50.0, 29.0),
        ]);
        assert_eq!(key_moments(&r, 2), vec![0, 2]);
        assert_eq!(turning_point(&r), Some(2));
        let calm = report(vec![
            mv("a", "good", 50.0, 49.0),
            mv("b", "inaccuracy", 50.0, 38.0),
        ]);
        assert_eq!(key_moments(&calm, 3), vec![1]);
        assert_eq!(turning_point(&calm), None);
    }

    #[test]
    fn tally_folds_excellent_into_good() {
        let counts = LabelCounts {
            best: 3,
            excellent: 1,
            good: 2,
            inaccuracy: 1,
            mistake: 0,
            blunder: 4,
        };
        assert_eq!(tally(&counts), [3, 3, 1, 0, 4]);
    }

    #[test]
    fn move_numbers_follow_the_start_position() {
        assert_eq!(move_number(0, START), "1.");
        assert_eq!(move_number(1, START), "1…");
        assert_eq!(move_number(2, START), "2.");
        let black_first = "8/8/8/8/8/8/k7/K7 b - - 0 30";
        assert_eq!(move_number(0, black_first), "30…");
        assert_eq!(move_number(1, black_first), "31.");
    }
}
