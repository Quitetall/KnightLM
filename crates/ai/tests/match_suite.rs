//! Match-level behaviour with scripted models: move sequences, a model that
//! has to be corrected, provider failures that must not decide a game, and a
//! finished game that asks no more of the models.
//!
//! `match.rs` covers the rules themselves and `runtime_mock.rs` the HTTP side
//! with a real socket. One command runs everything here:
//!
//! ```sh
//! cargo test -p rbc-ai --all-features
//! ```
#![cfg(feature = "provider")]

#[path = "common/scripted.rs"]
mod scripted;

use rbc_ai::game::{Match, MatchConfig, MatchState, Player};
use rbc_ai::play::{WatchSeats, watch_seats, watch_step_with};
use rbc_ai::provider::{Cancellation, error_code};
use rbc_ai::tournament::Outcome;
use scripted::{Scripted, Step, failure};

fn two_models(config: MatchConfig) -> Match {
    Match::new(config).expect("match")
}

fn seats(game: &Match) -> WatchSeats {
    watch_seats(game.config()).expect("two models")
}

fn watching() -> MatchConfig {
    MatchConfig {
        white: Player::Model {
            provider: "scripted".into(),
            model: "w".into(),
        },
        black: Player::Model {
            provider: "scripted".into(),
            model: "b".into(),
        },
        ..MatchConfig::default()
    }
}

// --- move sequences --------------------------------------------------------

#[test]
fn match_scripts_an_opening_sequence() {
    let mut game = two_models(watching());
    let script = Scripted::says(&["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
    let seats = seats(&game);

    for _ in 0..6 {
        watch_step_with(&mut game, &script, &seats, false, &Cancellation::new()).expect("legal");
    }

    let sans: Vec<String> = game.moves().iter().map(|mv| mv.san.clone()).collect();
    assert_eq!(sans, ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
    assert_eq!(script.requests().len(), 6, "one request per ply");
    // The PGN carries the same moves in order.
    let pgn = game.pgn();
    assert!(pgn.contains("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6"), "{pgn}");
}

// --- a model that has to be corrected --------------------------------------

#[test]
fn match_retries_an_illegal_move_then_continues() {
    let mut game = two_models(watching());
    // "e5" as white is illegal; "Nf3" is not.
    let script = Scripted::says(&["e5", "Nf3", "Nf6"]);
    let seats = seats(&game);

    let first =
        watch_step_with(&mut game, &script, &seats, false, &Cancellation::new()).expect("retried");
    assert_eq!(first.mv.san, "Nf3");
    // The illegal reply and the legal one were both this step's attempts.
    assert_eq!(first.attempts, 2, "the retry happened inside one step");

    watch_step_with(&mut game, &script, &seats, false, &Cancellation::new())
        .expect("black replies");
    assert_eq!(game.moves().len(), 2);
}

#[test]
fn match_forfeits_the_turn_when_no_legal_move_comes() {
    // Three illegal replies and no legal one: the turn fails and the board is
    // untouched, which is a forfeited turn rather than a corrupt game.
    let mut config = watching();
    config.max_retries = 3;
    let mut game = two_models(config);
    let script = Scripted::says(&["e5", "e5", "e5"]);
    let seats = seats(&game);

    let refusal = watch_step_with(&mut game, &script, &seats, false, &Cancellation::new())
        .expect_err("no legal move");

    assert_eq!(refusal.code, error_code::PROTOCOL);
    assert!(game.moves().is_empty(), "nothing was recorded");
    assert_eq!(
        game.state(),
        &MatchState::AwaitingWhite,
        "it is still white's turn"
    );
    assert!(game.result().is_none(), "a forfeited turn is not a result");
}

// --- provider failures do not decide a game --------------------------------

#[test]
fn match_leaves_the_game_unrated_when_the_provider_times_out() {
    let mut game = two_models(watching());
    let script = Scripted::new(vec![Step::Fail(failure(
        error_code::TIMEOUT,
        "the endpoint did not answer",
        true,
    ))]);
    let seats = seats(&game);

    let refusal = watch_step_with(&mut game, &script, &seats, false, &Cancellation::new())
        .expect_err("timeout");

    assert_eq!(refusal.code, error_code::TIMEOUT);
    assert!(game.result().is_none(), "a timeout is not a draw or a loss");
    assert!(game.moves().is_empty());
    assert_eq!(game.state(), &MatchState::AwaitingWhite);
    // Nothing was written, so a match record saved here would carry no result.
    assert!(game.result().is_none(), "nothing to record");
}

#[test]
fn match_leaves_the_game_unrated_when_the_provider_errors() {
    let mut game = two_models(watching());
    let script = Scripted::new(vec![Step::Fail(failure(
        error_code::SERVER,
        "upstream exploded",
        true,
    ))]);
    let seats = seats(&game);

    let refusal = watch_step_with(&mut game, &script, &seats, false, &Cancellation::new())
        .expect_err("server error");
    assert_eq!(refusal.code, error_code::SERVER);
    assert!(game.result().is_none());
    assert_eq!(game.moves().len(), 0);
}

// --- how a game ends -------------------------------------------------------

#[test]
fn match_ends_on_checkmate() {
    // 1. f3 e5 2. g4 Qh4#: the shortest mate there is.
    let mut game = two_models(watching());
    let script = Scripted::says(&["f3", "e5", "g4", "Qh4#"]);
    let seats = seats(&game);

    for ply in 0..4 {
        watch_step_with(&mut game, &script, &seats, false, &Cancellation::new())
            .unwrap_or_else(|error| panic!("ply {ply}: {}", error.message));
    }

    let result = game.result().expect("a result");
    assert_eq!(game.state(), &MatchState::Finished);
    assert_eq!(result.score, Outcome::Black, "black delivered mate");
    assert!(
        result.termination.contains("mate"),
        "{}",
        result.termination
    );
    assert!(game.legal_moves().is_empty(), "the game is over");
    // A finished game asks the model for nothing more.
    assert!(watch_step_with(&mut game, &script, &seats, false, &Cancellation::new()).is_err());
}
