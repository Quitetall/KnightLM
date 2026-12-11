//! Game Review: the pure part. Turns a game and its engine report into what
//! the Review page shows: the positions, White's winning chances, the moves
//! that mattered and the sentences the coach says about them. No signals, no
//! requests, so all of it is unit-tested.
//!
//! The numbers come from the server's report (`brick-chess-analysis`): Lichess
//! labels (a drop in winning chances of 10 points is an inaccuracy, 20 a
//! mistake, 30 a blunder) and Lichess game accuracy.

use crate::api::{AnalyzedMove, GameReport, LabelCounts, MoveLabel};
use crate::model::white_to_move;
use brick_chess::{Command, Event, Widget};

/// The labels the review counts, best first.
pub const LABELS: [MoveLabel; 5] = [
    MoveLabel::Best,
    MoveLabel::Good,
    MoveLabel::Inaccuracy,
    MoveLabel::Mistake,
    MoveLabel::Blunder,
];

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

/// A board at `fen`, or `None` when the FEN does not load (the board would
/// still show the start position). A refused variant is not an error: horde and
/// racing kings cannot be set on the start position `SetVariant` is tried on.
fn board_at(fen: &str, variant: &str) -> Option<Widget> {
    let mut board = Widget::new();
    if variant != "standard" && !variant.is_empty() {
        board.apply(Command::SetVariant {
            variant: variant.to_owned(),
        });
    }
    let loaded = board.apply(Command::LoadFen {
        fen: fen.to_owned(),
    });
    let refused = loaded.iter().any(|e| matches!(e, Event::Error { .. }));
    (!refused).then_some(board)
}

/// Plays one move, given as SAN or as UCI: the move and the FEN after it, if it
/// is legal.
fn play(board: &mut Widget, san: Option<String>, uci: Option<String>) -> Option<(Played, String)> {
    board
        .apply(Command::Play { san, uci })
        .into_iter()
        .find_map(|event| match event {
            Event::Move { uci, san, fen } => Some((Played { san, uci }, fen)),
            _ => None,
        })
}

/// Replay `sans` from `fen`. Stops at the first move that does not play, so
/// the result always holds the start position.
pub fn replay(fen: &str, sans: &[String], variant: &str) -> Vec<Step> {
    let Some(mut board) = board_at(fen, variant) else {
        return vec![Step {
            fen: fen.to_owned(),
            played: None,
        }];
    };
    let mut steps = vec![Step {
        fen: board.fen(),
        played: None,
    }];
    for san in sans {
        let Some((played, fen)) = play(&mut board, Some(san.clone()), None) else {
            break;
        };
        steps.push(Step {
            fen,
            played: Some(played),
        });
    }
    steps
}

/// The moves of an engine line (UCI from `fen`), each with the FEN after it.
/// `None` when one is not legal where it is played.
pub fn play_line(fen: &str, uci: &[String], variant: &str) -> Option<Vec<(Played, String)>> {
    let mut board = board_at(fen, variant)?;
    uci.iter()
        .map(|mv| play(&mut board, None, Some(mv.clone())))
        .collect()
}

/// The SAN of `uci` in `fen`, if it is legal there.
pub fn san_of(fen: &str, uci: &str, variant: &str) -> Option<String> {
    let line = play_line(fen, &[uci.to_owned()], variant)?;
    line.into_iter().next().map(|(played, _)| played.san)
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
    let pick = |wanted: fn(MoveLabel) -> bool| {
        let mut plies: Vec<usize> = report
            .moves
            .iter()
            .enumerate()
            .filter(|(_, m)| wanted(m.lichess))
            .map(|(ply, _)| ply)
            .collect();
        plies.sort_by(|a, b| drop(&report.moves[*b]).total_cmp(&drop(&report.moves[*a])));
        plies.truncate(limit);
        plies.sort_unstable();
        plies
    };
    let serious = pick(MoveLabel::is_serious);
    if serious.is_empty() {
        pick(MoveLabel::is_error)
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
pub fn glyph(label: MoveLabel) -> &'static str {
    match label {
        MoveLabel::Inaccuracy => "?!",
        MoveLabel::Mistake => "?",
        MoveLabel::Blunder => "??",
        MoveLabel::Best => "★",
        MoveLabel::Good => "✓",
        MoveLabel::Excellent | MoveLabel::Unknown => "",
    }
}

/// The PGN code (NAG) of an error's glyph: 6 is "?!", 2 is "?", 4 is "??".
pub fn nag(label: MoveLabel) -> Option<i64> {
    match label {
        MoveLabel::Inaccuracy => Some(6),
        MoveLabel::Mistake => Some(2),
        MoveLabel::Blunder => Some(4),
        _ => None,
    }
}

/// The translation key of a label's name.
pub fn label_key(label: MoveLabel) -> &'static str {
    match label {
        MoveLabel::Best => "review.label.best",
        MoveLabel::Inaccuracy => "review.label.inaccuracy",
        MoveLabel::Mistake => "review.label.mistake",
        MoveLabel::Blunder => "review.label.blunder",
        MoveLabel::Excellent | MoveLabel::Good | MoveLabel::Unknown => "review.label.good",
    }
}

/// The number of the move at `ply` (0 = the first move) in a game starting at
/// `start_fen`, and whether it is White's. The FEN may come from an imported
/// game, so its own number can be anything.
pub fn numbered(ply: usize, start_fen: &str) -> (usize, bool) {
    let first = start_fen
        .split_whitespace()
        .nth(5)
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    // Plies counted as if the game had started with White.
    let offset = ply + usize::from(!white_to_move(start_fen));
    (first.saturating_add(offset / 2), offset.is_multiple_of(2))
}

/// "12." for White's move, "12…" for Black's, counting from the start FEN's
/// move number.
pub fn move_number(ply: usize, start_fen: &str) -> String {
    let (number, white) = numbered(ply, start_fen);
    format!("{number}{}", if white { "." } else { "…" })
}

/// An engine line (UCI moves from `fen`) as numbered SAN: "3… a6 4. Ba4 Nf6".
/// `None` when a move is not legal where it is played.
pub fn line_text(fen: &str, uci: &[String], variant: &str) -> Option<String> {
    let mut out = Vec::with_capacity(uci.len());
    for (ply, (played, _)) in play_line(fen, uci, variant)?.into_iter().enumerate() {
        let (_, white) = numbered(ply, fen);
        if ply == 0 || white {
            out.push(format!("{} {}", move_number(ply, fen), played.san));
        } else {
            out.push(played.san);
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
        .filter(|(_, m)| m.lichess.is_serious())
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
    use crate::api::{AnalyzedMove, GameReport, LabelCounts, MoveLabel};
    use MoveLabel::{Best, Blunder, Good, Inaccuracy, Mistake};

    fn mv(san: &str, label: MoveLabel, before: f64, after: f64) -> AnalyzedMove {
        AnalyzedMove {
            ply: 0,
            san: san.into(),
            uci: String::new(),
            lichess: label,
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
            mv("e4", Best, 52.0, 55.0),
            mv("f6", Mistake, 45.0, 30.0),
        ]);
        assert_eq!(white_series(&r, true), vec![52.0, 55.0, 70.0]);
        // With Black to move first, the first entry is Black's view turned.
        assert_eq!(white_series(&r, false), vec![48.0, 45.0, 30.0]);
    }

    #[test]
    fn key_moments_are_the_costliest_serious_errors_in_game_order() {
        let r = report(vec![
            mv("a", Mistake, 50.0, 28.0),
            mv("b", Inaccuracy, 50.0, 38.0),
            mv("c", Blunder, 60.0, 10.0),
            mv("d", Mistake, 50.0, 29.0),
        ]);
        assert_eq!(key_moments(&r, 2), vec![0, 2]);
        assert_eq!(turning_point(&r), Some(2));
        let calm = report(vec![
            mv("a", Good, 50.0, 49.0),
            mv("b", Inaccuracy, 50.0, 38.0),
        ]);
        assert_eq!(key_moments(&calm, 3), vec![1]);
        assert_eq!(turning_point(&calm), None);
    }

    #[test]
    fn every_error_has_its_glyph_and_the_nag_of_that_glyph() {
        // NAG 5 is "!?": an inaccuracy must not be saved as an interesting move.
        let marked: Vec<_> = LABELS.map(|l| (glyph(l), nag(l))).into_iter().collect();
        assert_eq!(
            marked,
            [
                ("★", None),
                ("✓", None),
                ("?!", Some(6)),
                ("?", Some(2)),
                ("??", Some(4)),
            ]
        );
        assert!(LABELS.iter().all(|l| l.is_error() == nag(*l).is_some()));
    }

    #[test]
    fn a_label_reads_and_shows_under_the_same_name() {
        let read = |name: &str| {
            serde_json::from_value::<MoveLabel>(name.into()).expect("any label name loads")
        };
        for label in LABELS {
            assert_eq!(read(&label.to_string()), label);
        }
        assert_eq!(read("brilliant"), MoveLabel::Unknown);
    }

    #[test]
    fn a_position_that_does_not_load_is_not_played_from_the_start_position() {
        let bad = "not a fen";
        let e4: Vec<String> = vec!["e2e4".into()];
        assert_eq!(
            replay(bad, &["e4".into()], "standard"),
            vec![Step {
                fen: bad.into(),
                played: None
            }]
        );
        assert_eq!(san_of(bad, "e2e4", "standard"), None);
        assert_eq!(line_text(bad, &e4, "standard"), None);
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
        let huge = format!("8/8/8/8/8/8/k7/K7 b - - 0 {}", usize::MAX);
        assert_eq!(move_number(1, &huge), format!("{}.", usize::MAX));
    }
}
