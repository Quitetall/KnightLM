//! Playing a match: what each kind of game allows, and how a model's move is
//! obtained and validated.
//!
//! The properties that matter are the ones a person would notice: a casual game
//! can be talked about and taken back, a competitive one cannot be talked to at
//! all, and no model reply is ever recorded unless it is legal.

#[path = "common/scripted.rs"]
mod scripted;

use rbc_ai::game::{Match, MatchConfig, MatchState, Player};
use rbc_ai::play::{
    ILLEGAL_MOVE, MatchKind, PROVIDER_FAILURE, PlayAction, PlayPolicy, model_ply, model_seat,
    move_prompt, request_chat, request_move, watch_seats,
};
use rbc_ai::protocol::ModelRef;
use rbc_ai::provider::{Cancellation, CompletionResponse, error_code};
use rbc_ai::tournament::Outcome;
use scripted::{Scripted, Step, failure, reply};

fn model_match() -> Match {
    Match::new(MatchConfig {
        white: Player::Human {
            name: "Alex".into(),
        },
        black: Player::Model {
            provider: "scripted".into(),
            model: "m1".into(),
        },
        ..MatchConfig::default()
    })
    .expect("match")
}

fn model() -> ModelRef {
    ModelRef::new("scripted", "m1")
}

// --- the policy ------------------------------------------------------------

#[test]
fn play_policy_competitive_is_moves_only() {
    let policy = PlayPolicy::competitive();
    assert_eq!(policy.kind, MatchKind::Competitive);
    assert!(!policy.allow_chat);
    assert!(!policy.allow_takeback);
    assert!(!policy.request_reasoning, "reasoning is not even asked for");
    assert_eq!(policy.keep_reasoning(Some("because".into())), None);

    for action in [PlayAction::Chat, PlayAction::Takeback] {
        let refusal = policy.check(action).expect("refused");
        assert_eq!(refusal.code, error_code::UNSUPPORTED);
        assert!(
            refusal.message.contains("competitive"),
            "{}",
            refusal.message
        );
    }
}

#[test]
fn play_policy_casual_allows_the_conversation() {
    let policy = PlayPolicy::casual();
    assert_eq!(policy.kind, MatchKind::Casual);
    for action in [PlayAction::Chat, PlayAction::Takeback] {
        assert!(
            policy.check(action).is_none(),
            "{action:?} should be allowed"
        );
    }
    assert_eq!(
        policy.keep_reasoning(Some("because".into())),
        Some("because".to_string())
    );
}

// --- asking for a move -----------------------------------------------------

#[test]
fn play_asks_for_a_move_and_records_it() {
    let mut game = model_match();
    // Black to move after a human move.
    game.apply("e4").expect("human move");
    let provider = Scripted::explains(&[("e5", "symmetric")]);

    let played = request_move(
        &mut game,
        &provider,
        &model(),
        &PlayPolicy::casual(),
        &Cancellation::new(),
    )
    .expect("model move");

    assert_eq!(played.mv.san, "e5");
    assert_eq!(played.mv.color, "black");
    assert_eq!(played.attempts, 1);
    assert_eq!(game.moves().len(), 2);
    assert_eq!(played.reasoning.as_deref(), Some("symmetric"));

    // The model was told the position and the reply format.
    let prompt = &provider.requests()[0].messages[0]
        .content
        .clone()
        .expect("system prompt");
    assert!(
        prompt.contains("FEN: rnbqkbnr/pppppppp/8/8/4P3"),
        "{prompt}"
    );
    assert!(prompt.contains("Your side: black"));
    assert!(prompt.contains("Legal moves:"));
    assert!(prompt.contains("exactly one move"));
}

#[test]
fn play_retries_an_illegal_reply_with_the_reason() {
    let mut game = model_match();
    game.apply("e4").expect("human move");
    // Black answers with a white move first: illegal, so it must be retried.
    let provider = Scripted::says(&["e4", "e5"]);

    let played = request_move(
        &mut game,
        &provider,
        &model(),
        &PlayPolicy::competitive(),
        &Cancellation::new(),
    )
    .expect("second reply is legal");

    assert_eq!(played.mv.san, "e5");
    assert_eq!(played.attempts, 2);
    assert_eq!(played.mv.attempts, 2, "the returned move says so too");
    assert_eq!(game.moves()[1], played.mv);

    // The retry carried the refusal back to the model.
    let retry = &provider.requests()[1];
    let last = retry.messages.last().expect("retry message");
    assert!(
        last.content
            .as_deref()
            .unwrap_or("")
            .contains("not a legal move")
    );
}

#[test]
fn play_gives_up_after_the_retry_budget_without_touching_the_board() {
    let mut config = MatchConfig {
        white: Player::Human {
            name: "Alex".into(),
        },
        black: Player::Model {
            provider: "scripted".into(),
            model: "m1".into(),
        },
        max_retries: 2,
        ..MatchConfig::default()
    };
    config.max_plies = 300;
    let mut game = Match::new(config).expect("match");
    game.apply("e4").expect("human move");
    let provider = Scripted::says(&["Qh9", "Kf9"]);

    let failure = request_move(
        &mut game,
        &provider,
        &model(),
        &PlayPolicy::competitive(),
        &Cancellation::new(),
    )
    .expect_err("no legal move");

    assert_eq!(failure.code, error_code::PROTOCOL);
    assert!(failure.retryable);
    assert_eq!(game.moves().len(), 1, "the board is untouched");
    assert_eq!(provider.requests().len(), 2, "the budget is respected");
}

#[test]
fn play_hides_reasoning_in_a_competitive_game() {
    let mut game = model_match();
    game.apply("e4").expect("human move");
    let provider = Scripted::explains(&[("e5", "I like symmetry")]);

    let played = request_move(
        &mut game,
        &provider,
        &model(),
        &PlayPolicy::competitive(),
        &Cancellation::new(),
    )
    .expect("model move");

    assert_eq!(played.reasoning, None, "competitive keeps no reasoning");
    // It is not even asked for.
    let prompt = &provider.requests()[0].messages[0]
        .content
        .clone()
        .expect("system prompt");
    assert!(!prompt.contains("Think briefly"), "{prompt}");
}

// --- talking during a game -------------------------------------------------

#[test]
fn play_chat_is_refused_outright_in_a_competitive_game() {
    let game = model_match();
    let provider = Scripted::says(&["hello"]);
    let failure = request_chat(
        &game,
        &provider,
        &model(),
        &PlayPolicy::competitive(),
        "what should I play?",
        &Cancellation::new(),
    )
    .expect_err("no chat in a competitive game");

    assert_eq!(failure.code, error_code::UNSUPPORTED);
    assert!(
        provider.requests().is_empty(),
        "the model is never asked, so the policy is not a prompt request"
    );
}

#[test]
fn play_chat_answers_in_a_casual_game() {
    let game = model_match();
    let provider = Scripted::says(&["Try Nf3, it develops."]);
    let reply = request_chat(
        &game,
        &provider,
        &model(),
        &PlayPolicy::casual(),
        "what should I play?",
        &Cancellation::new(),
    )
    .expect("casual chat");

    assert!(reply.contains("Nf3"));
    let prompt = &provider.requests()[0].messages[0]
        .content
        .clone()
        .expect("system prompt");
    assert!(prompt.contains("casual"), "{prompt}");
}

// --- takebacks -------------------------------------------------------------

#[test]
fn play_takeback_restores_the_position() {
    let mut game = model_match();
    for mv in ["e4", "e5", "Nf3"] {
        game.apply(mv).expect("legal");
    }
    let before = game.fen();

    let taken = game.takeback().expect("taken back");
    assert_eq!(taken.san, "Nf3");
    assert_eq!(game.moves().len(), 2);
    assert_ne!(game.fen(), before);
    assert_eq!(
        game.turn(),
        shakmaty::Color::White,
        "white is to move again"
    );

    // Two more takebacks reach the start, and then there is nothing to take.
    game.takeback();
    game.takeback();
    assert!(game.moves().is_empty());
    assert_eq!(
        game.fen(),
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
    );
    assert!(game.takeback().is_none());
}

#[test]
fn play_takeback_is_refused_once_the_match_is_finished() {
    let mut game = model_match();
    for mv in ["e4", "e5", "Qh5", "Nc6", "Bc4", "Nf6"] {
        game.apply(mv).expect("legal");
    }
    game.resign(shakmaty::Color::Black);
    assert_eq!(game.state(), &MatchState::Finished);
    assert!(
        game.takeback().is_none(),
        "a finished match is not reopened"
    );
}

#[test]
fn play_finds_the_model_seat() {
    let game = model_match();
    let seat = model_seat(game.config()).expect("black is a model");
    assert_eq!(
        (seat.provider.as_str(), seat.model.as_str()),
        ("scripted", "m1")
    );

    let human_only = Match::new(MatchConfig {
        white: Player::Human { name: "a".into() },
        black: Player::Human { name: "b".into() },
        ..MatchConfig::default()
    })
    .expect("match");
    assert!(model_seat(human_only.config()).is_none());
}

#[test]
fn play_prompt_is_explicit_about_the_side_and_format() {
    let game = model_match();
    let prompt = move_prompt(&game, &PlayPolicy::competitive());
    assert!(prompt.contains("Your side: white"));
    assert!(prompt.contains("Reply with exactly one move"));
    assert!(
        prompt.contains("Nf3") || prompt.contains("g1f3"),
        "examples are given"
    );
}

#[test]
fn knightlm_sampling_uses_the_same_legal_move_grammar_for_every_vote() {
    let model = ModelRef::new("local:LAMU", "knightlm-smolvlm-500m");
    for (replies, expected, winning_votes) in [
        (vec!["c7c5", "e7e5", "e7e5", "c7c6"], "e7e5", 2),
        (vec!["c7c5", "e7e5", "e7e5", "c7c5"], "c7c5", 2),
    ] {
        let mut game = model_match();
        game.apply("e4").expect("human move");
        let provider = Scripted::says(&replies);
        let (played, vote) = rbc_ai::play::request_sampled_knightlm_move(
            &mut game,
            &provider,
            &model,
            &Cancellation::new(),
            4,
            0.6,
        )
        .expect("one sampled move");
        assert_eq!(game.moves().len(), 2);
        assert_eq!(played.mv.uci, expected);
        assert_eq!(vote.direct_move, "c7c5");
        assert_eq!(vote.legal_samples, 4);
        assert_eq!(vote.winning_votes, winning_votes);
        let requests = provider.requests();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].temperature, 0.0);
        let grammar = requests[0].grammar.as_deref().expect("legal move grammar");
        assert!(grammar.contains("\"c7c5\""));
        assert!(grammar.contains("\"e7e5\""));
        assert!(!grammar.contains("\"e2e4\""));
        for request in &requests[1..] {
            assert_eq!(request.temperature, 0.6);
            assert_eq!(request.max_tokens, Some(20));
            assert_eq!(request.grammar.as_deref(), Some(grammar));
            assert_eq!(request.messages[0].content, requests[0].messages[0].content);
        }
    }
}

#[test]
fn knightlm_rejects_a_decoder_that_ignores_the_grammar() {
    let mut game = model_match();
    game.apply("e4").expect("human move");
    let model = ModelRef::new("local:LAMU", "knightlm-smolvlm-500m");
    let provider = Scripted::says(&["e2e4"]);
    let error = request_move(
        &mut game,
        &provider,
        &model,
        &PlayPolicy::casual(),
        &Cancellation::new(),
    )
    .expect_err("the decoder returned a move outside the grammar");
    assert!(error.message.contains("outside the legal move list"));
    assert_eq!(provider.requests().len(), 1);
    assert!(provider.requests()[0].grammar.is_some());
    assert_eq!(game.moves().len(), 1);
}

// --- a model that cannot move ends its game --------------------------------

fn two_models() -> Match {
    let seat = |model: &str| Player::Model {
        provider: "scripted".into(),
        model: model.into(),
    };
    Match::new(MatchConfig {
        white: seat("w"),
        black: seat("b"),
        max_retries: 2,
        ..MatchConfig::default()
    })
    .expect("match")
}

fn used(content: &str, tokens_in: u32, tokens_out: u32) -> Step {
    let mut answer: CompletionResponse = reply(content);
    answer.usage.tokens_in = tokens_in;
    answer.usage.tokens_out = tokens_out;
    Step::Reply(answer)
}

#[test]
fn a_model_ply_counts_the_tokens_its_provider_reports() {
    let mut game = two_models();
    let seats = watch_seats(game.config()).expect("two models");
    let provider = Scripted::new(vec![used("e5", 30, 2), used("e4", 31, 3)]);
    let ply = model_ply(&mut game, &provider, &seats, false, &Cancellation::new()).expect("ply");
    assert_eq!(ply.step.expect("a move").mv.san, "e4");
    assert_eq!(ply.tokens, 66, "both attempts are counted");
    assert!(ply.failure.is_none());
    assert!(game.result().is_none());
}

#[test]
fn a_model_without_a_legal_move_loses_by_illegal_move() {
    let mut game = two_models();
    let seats = watch_seats(game.config()).expect("two models");
    let provider = Scripted::new(vec![used("Qh9", 5, 1), used("Kf9", 5, 1)]);
    let ply = model_ply(&mut game, &provider, &seats, false, &Cancellation::new()).expect("ended");
    assert!(ply.step.is_none());
    assert_eq!(ply.tokens, 12);
    assert!(ply.failure.expect("why").message.contains("legal move"));
    let result = game.result().expect("the game is over");
    assert_eq!(
        (result.score, result.termination.as_str()),
        (Outcome::Black, ILLEGAL_MOVE)
    );
    assert_eq!(game.state(), &MatchState::Finished);
    assert!(game.pgn().contains("[Termination \"illegal move\"]"));
}

#[test]
fn a_failed_provider_forfeits_the_game_for_its_side() {
    let mut game = two_models();
    game.apply("e4").expect("white");
    let seats = watch_seats(game.config()).expect("two models");
    let provider = Scripted::new(vec![Step::Fail(failure(
        error_code::AUTH,
        "bad key",
        false,
    ))]);
    let ply = model_ply(&mut game, &provider, &seats, false, &Cancellation::new()).expect("ended");
    assert_eq!(ply.failure.expect("why").code, error_code::AUTH);
    let result = game.result().expect("the game is over");
    assert_eq!(
        (result.score, result.termination.as_str()),
        (Outcome::White, PROVIDER_FAILURE)
    );
    assert_eq!(game.moves().len(), 1, "the moves played are kept");
}

#[test]
fn a_cancelled_or_refused_ply_leaves_the_game_as_it_was() {
    let mut game = two_models();
    let seats = watch_seats(game.config()).expect("two models");
    let cancel = Cancellation::new();
    cancel.cancel();
    let provider = Scripted::new(vec![Step::Fail(failure(
        error_code::CANCELLED,
        "stop",
        false,
    ))]);
    let stopped = model_ply(&mut game, &provider, &seats, false, &cancel).expect_err("cancelled");
    assert_eq!(stopped.code, error_code::CANCELLED);
    assert!(game.result().is_none());

    game.pause();
    let asked_nothing = Scripted::new(Vec::new());
    model_ply(
        &mut game,
        &asked_nothing,
        &seats,
        false,
        &Cancellation::new(),
    )
    .expect_err("a paused game refuses before asking");
    assert!(game.result().is_none());
    assert!(asked_nothing.requests().is_empty());
}
