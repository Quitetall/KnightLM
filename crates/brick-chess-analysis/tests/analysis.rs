use brick_chess_analysis::*;

#[test]
fn win_percent_anchor_points() {
    assert!((win_percent_cp(0.0) - 50.0).abs() < 1e-9);
    assert!(win_percent_cp(100.0) > 55.0);
    assert!(win_percent_cp(-100.0) < 45.0);
    assert_eq!(Eval::Mate(3).win_percent(), 100.0);
    assert_eq!(Eval::Mate(-3).win_percent(), 0.0);
}

#[test]
fn accuracy_anchor() {
    assert!((accuracy_percent(0.0) - 100.0).abs() < 0.01);
    assert!(accuracy_percent(30.0) < 30.0);
}

#[test]
fn lichess_thresholds() {
    assert_eq!(classify_lichess(0.0, true), MoveLabel::Best);
    assert_eq!(classify_lichess(9.9, false), MoveLabel::Good);
    assert_eq!(classify_lichess(10.0, false), MoveLabel::Inaccuracy);
    assert_eq!(classify_lichess(20.0, false), MoveLabel::Mistake);
    assert_eq!(classify_lichess(30.0, false), MoveLabel::Blunder);
}

#[test]
fn ep_thresholds() {
    assert_eq!(classify_expected_points(0.01, false), MoveLabel::Excellent);
    assert_eq!(classify_expected_points(0.03, false), MoveLabel::Good);
    assert_eq!(classify_expected_points(0.07, false), MoveLabel::Inaccuracy);
    assert_eq!(classify_expected_points(0.15, false), MoveLabel::Mistake);
    assert_eq!(classify_expected_points(0.25, false), MoveLabel::Blunder);
}

#[test]
fn ep_monotonic() {
    for cp in [-800, -400, -100, 0, 100, 400, 800] {
        let ep = expected_points_cp(cp as f64, 400.0);
        assert!((0.0..=1.0).contains(&ep));
    }
    assert!(expected_points_cp(0.0, 400.0) - 0.5 < 1e-9);
    assert!(expected_points_cp(400.0, 400.0) > expected_points_cp(100.0, 400.0));
}

#[test]
fn analyze_small_game() {
    let moves = vec![
        MoveInput {
            san: "e4".into(),
            uci: "e2e4".into(),
            eval_before: Eval::Cp(0),
            eval_after: Eval::Cp(20),
            best_move: Some("e2e4".into()),
        },
        MoveInput {
            san: "e5".into(),
            uci: "e7e5".into(),
            eval_before: Eval::Cp(0),
            eval_after: Eval::Cp(-300),
            best_move: Some("g8f6".into()),
        },
    ];
    let r = analyze(&moves, &AnalysisConfig::default());
    assert_eq!(r.len(), 2);
    assert_eq!(r.moves[0].lichess, MoveLabel::Best);
    assert_eq!(r.moves[1].lichess, MoveLabel::Mistake); // ~25% win drop
    assert_eq!(r.moves[1].expected_points, MoveLabel::Blunder);
    assert!(r.white_accuracy.unwrap() > 99.0);
    assert!(r.black_accuracy.unwrap() < 50.0);
    assert_eq!(r.lichess_counts.best, 1);
    assert_eq!(r.lichess_counts.mistake, 1);
    assert_eq!(r.count(MoveLabel::Best), (1, 1));
}

fn mv(uci: &str, before: i32, after: i32, best: &str) -> MoveInput {
    MoveInput {
        san: uci.into(),
        uci: uci.into(),
        eval_before: Eval::Cp(before),
        eval_after: Eval::Cp(after),
        best_move: Some(best.into()),
    }
}

#[test]
fn a_game_without_losses_is_fully_accurate() {
    let (w, b) = game_accuracy(&[50.0, 55.0, 55.0, 60.0, 60.0], true);
    assert!((w.unwrap() - 100.0).abs() < 1e-9);
    assert!((b.unwrap() - 100.0).abs() < 1e-9);
}

#[test]
fn one_blunder_costs_more_than_its_share_of_a_plain_mean() {
    // Nine moves of White's lose nothing; one throws the game away.
    let mut wins = vec![50.0];
    for i in 0..20 {
        let last = *wins.last().unwrap();
        wins.push(if i == 10 { 10.0 } else { last });
    }
    let (w, _) = game_accuracy(&wins, true);
    let plain = (9.0 * 100.0 + accuracy_percent(40.0)) / 10.0;
    assert!(w.unwrap() < plain, "{} vs plain mean {plain}", w.unwrap());
    assert!(w.unwrap() > 40.0, "{}", w.unwrap());
}

#[test]
fn scores_past_ten_pawns_do_not_count_as_losses() {
    // +15 to +12 is still completely winning: Lichess clamps both to +10.
    assert_eq!(Eval::Cp(1500).win_percent(), Eval::Cp(1200).win_percent());
    let r = analyze(
        &[mv("a2a3", 1500, 1200, "h2h3")],
        &AnalysisConfig::default(),
    );
    assert_eq!(r.moves[0].lichess, MoveLabel::Good);
    assert!((r.white_accuracy.unwrap() - 100.0).abs() < 1e-9);
}

#[test]
fn a_game_set_up_with_black_to_move_credits_black_first() {
    let config = AnalysisConfig {
        white_first: false,
        ..AnalysisConfig::default()
    };
    let moves = [mv("e7e5", 0, -300, "g8f6"), mv("g1f3", 300, 300, "g1f3")];
    let r = analyze(&moves, &config);
    assert_eq!(r.black_counts.mistake, 1);
    assert_eq!(r.white_counts.best, 1);
    assert!(r.black_accuracy.unwrap() < 50.0);
    assert!(r.white_accuracy.unwrap() > 99.0);
}

#[test]
fn per_side_counts_add_up_to_the_totals() {
    let moves = [
        mv("e2e4", 0, 20, "e2e4"),
        mv("e7e5", -20, -300, "c7c5"),
        mv("d2d4", 300, 100, "g1f3"),
        mv("d7d5", -100, -100, "d7d5"),
    ];
    let r = analyze(&moves, &AnalysisConfig::default());
    let total =
        |c: &LabelCounts| c.best + c.good + c.inaccuracy + c.mistake + c.blunder + c.excellent;
    assert_eq!(total(&r.white_counts), 2);
    assert_eq!(total(&r.black_counts), 2);
    assert_eq!(
        r.white_counts.best + r.black_counts.best,
        r.lichess_counts.best
    );
}
