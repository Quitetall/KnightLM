//! Playing a match: who may ask for what, and how a model's move is obtained.
//!
//! A match has two seats and two kinds of game. The difference is a policy, not
//! a scattering of `if`s:
//!
//! - **Casual** is a conversation with a board. The model answers questions,
//!   offers hints, may use an engine, and a takeback is a normal thing to do.
//! - **Competitive** is a game. Only moves are exchanged, reasoning is not
//!   shown, exported or even asked for, and neither side may take a move back.
//!
//! The driver asks the model for one move, validates it against the real
//! position, and feeds a refusal back rather than accepting whatever came out:
//! a model that answers with an illegal move gets [`MatchConfig::max_retries`]
//! chances, and the match never records a move the rules refuse.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use knightlm_contract::openai::KnightlmExt;
use knightlm_core::state::{GameRecord, GameState, PacketOptions, RuleSession, START_FEN};
use rbc_wire::Outcome;

pub use rbc_wire::{KnightLmVote, WatchStep};

use crate::coach::{
    CoachSession, Mark, UiEffect, extract_tool_calls, format_coach_result, strip_tool_calls,
};
use crate::game::{
    Match, MatchConfig, MatchMove, MatchResult, MatchState, Player, STANDARD_RULESET,
};
use crate::model_turn::{
    ChatLine, ChatRole, ProvisionalTracker, READ_BUDGET, chat_context, coach_prompt, execute_read,
    format_tool_result, play_prompt, strip_provisional_lines,
};
use crate::protocol::{ErrorInfo, ModelRef, StopReason};
use crate::provider::{
    Cancellation, ChatMessage, CompletionRequest, CompletionResponse, Provider, ProviderEvent,
    error, error_code,
};
use serde_json::{Value, json};

use crate::tools::{
    ModelCall, ModelCallError, ModelMode, ModelToolbox, SubmitMoveGate, SubmitOutcome,
    parse_model_call,
};

/// Which kind of game this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    /// Conversation plus a board: chat, hints, engine, takebacks.
    Casual,
    /// Move-only: no chat, no hints, no engine, no takebacks, hidden reasoning.
    Competitive,
}

impl MatchKind {
    /// Stable spelling for storage and logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Casual => "casual",
            Self::Competitive => "competitive",
        }
    }
}

/// What a seat may do, and what the transcript keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayPolicy {
    pub kind: MatchKind,
    /// Ask the model for its reasoning at all.
    pub request_reasoning: bool,
    /// Show reasoning in the transcript.
    pub show_reasoning: bool,
    /// Let a person talk to the model during the game.
    pub allow_chat: bool,
    /// Let either side take a move back.
    pub allow_takeback: bool,
}

impl PlayPolicy {
    /// A competitive game: moves and nothing else.
    pub const fn competitive() -> Self {
        Self {
            kind: MatchKind::Competitive,
            request_reasoning: false,
            show_reasoning: false,
            allow_chat: false,
            allow_takeback: false,
        }
    }

    /// A casual game, where talking about the position is the point.
    pub const fn casual() -> Self {
        Self {
            kind: MatchKind::Casual,
            request_reasoning: true,
            show_reasoning: true,
            allow_chat: true,
            allow_takeback: true,
        }
    }

    /// Reasoning the caller is allowed to keep, given this policy.
    pub fn keep_reasoning(&self, reasoning: Option<String>) -> Option<String> {
        reasoning.filter(|_| self.show_reasoning)
    }

    /// Whether an action is allowed during the game.
    pub fn allows(&self, action: PlayAction) -> bool {
        match action {
            PlayAction::Chat => self.allow_chat,
            PlayAction::Takeback => self.allow_takeback,
        }
    }

    /// The refusal for a disallowed action, or `None` when it is allowed.
    pub fn check(&self, action: PlayAction) -> Option<ErrorInfo> {
        if self.allows(action) {
            return None;
        }
        Some(error(
            error_code::UNSUPPORTED,
            format!(
                "{} is not available in a {} game",
                action.as_str(),
                self.kind.as_str()
            ),
            false,
        ))
    }
}

/// Something a person may want to do mid-game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayAction {
    Chat,
    Takeback,
}

impl PlayAction {
    /// Stable spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Takeback => "takeback",
        }
    }
}

/// One move obtained from a model, with what the policy allows keeping.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelMove {
    pub mv: MatchMove,
    /// Present only when the policy shows reasoning.
    pub reasoning: Option<String>,
    /// What the model actually said, for the transcript.
    pub raw: String,
    /// How many attempts the model needed.
    pub attempts: u32,
}

/// The prompt a model is given for a move.
///
/// It names the position, the legal replies and the exact format expected, so a
/// refusal is about the move and not about the framing.
pub fn move_prompt(game: &Match, policy: &PlayPolicy) -> String {
    let mut prompt = String::new();
    prompt.push_str("You are playing a chess game.\n");
    prompt.push_str(&format!("FEN: {}\n", game.fen()));
    prompt.push_str(&format!(
        "Your side: {}\n",
        if game.turn() == shakmaty::Color::White {
            "white"
        } else {
            "black"
        }
    ));
    let legal = game.legal_moves();
    prompt.push_str(&format!("Legal moves: {}\n", legal.join(" ")));
    if policy.request_reasoning {
        prompt.push_str("Think briefly, then reply with the move.\n");
    }
    prompt.push_str(
        "Reply with exactly one move in SAN or UCI and nothing else — \
         for example `Nf3` or `g1f3`.\n",
    );
    prompt
}

/// The authoritative state of an untimed standard match, replayed from its moves, and the
/// legal UCI moves to choose from. Refused when the game is over or there is nothing to choose.
fn playable(game: &Match) -> Result<(GameState, Vec<String>), ErrorInfo> {
    if game.result().is_some() {
        return Err(protocol_error("the game is over"));
    }
    let config = game.config();
    if config.ruleset != STANDARD_RULESET || config.time_control.is_some() {
        return Err(protocol_error(
            "the KnightLM pilot plays untimed standard chess",
        ));
    }
    let state = GameState::replay(&GameRecord {
        schema_version: knightlm_core::SCHEMA_VERSION,
        game_id: "rbc-match".into(),
        source: "rbc-play".into(),
        initial_fen: config.start_fen.clone(),
        history_complete: config.start_fen == START_FEN,
        moves: game.moves().iter().map(|mv| mv.uci.clone()).collect(),
        variant: "standard".into(),
    })
    .map_err(|e| protocol_error(e.to_string()))?;
    let legal = game.legal_uci_moves();
    if legal.is_empty() {
        return Err(protocol_error(
            "the model has no legal move in this position",
        ));
    }
    Ok((state, legal))
}

fn packet_json(state: &GameState, options: PacketOptions) -> Result<Value, ErrorInfo> {
    serde_json::to_value(state.compile(options)).map_err(|e| protocol_error(e.to_string()))
}

/// Match the pilot's single user message and canonical packet serialization.
fn knightlm_move_request(
    game: &Match,
    model: &ModelRef,
) -> Result<(CompletionRequest, Vec<String>), ErrorInfo> {
    let (state, legal) = playable(game)?;
    let packet = packet_json(&state, WITH_LEGAL_MOVES)?;
    // The entries are canonical UCI from the rules engine, including promotion
    // suffixes. Permit one leading space to match common move tokens.
    let alternatives = legal
        .iter()
        .map(|mv| format!("{mv:?}"))
        .collect::<Vec<_>>()
        .join(" | ");
    let mut request = CompletionRequest::new(
        model.model.clone(),
        vec![ChatMessage::user(format!(
            "Choose a legal chess move. Reply with just the UCI move.\n{packet}"
        ))],
    )
    .with_temperature(0.0)
    .with_max_tokens(20)
    .with_stream(false);
    request.grammar = Some(format!("root ::= \" \"? ({alternatives})"));
    Ok((request, legal))
}

fn complete_knightlm_move(
    provider: &dyn Provider,
    request: &CompletionRequest,
    legal: &[String],
    cancel: &Cancellation,
) -> Result<String, ErrorInfo> {
    let response = provider.complete(request, cancel, &mut |_| {})?;
    let raw = response.content.trim();
    if !legal.iter().any(|mv| mv == raw) {
        return Err(error(
            error_code::PROTOCOL,
            "KnightLM's constrained decoder returned a response outside the legal move list",
            false,
        ));
    }
    Ok(raw.to_owned())
}

/// The legal-move grammar chooses, in one request.
fn constrained_move(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    cancel: &Cancellation,
) -> Result<ModelMove, ErrorInfo> {
    let (request, legal) = knightlm_move_request(game, model)?;
    let uci = complete_knightlm_move(provider, &request, &legal, cancel)?;
    apply_model_move(game, &uci, 1, None, uci.clone())
}

fn apply_model_move(
    game: &mut Match,
    uci: &str,
    attempts: u32,
    reasoning: Option<String>,
    raw: String,
) -> Result<ModelMove, ErrorInfo> {
    let mv = game
        .apply(uci)
        .map_err(|failure| protocol_error(failure.to_string()))?;
    Ok(record_model_move(game, mv, attempts, reasoning, raw))
}

/// Note on the match how many attempts an applied move took.
fn record_model_move(
    game: &mut Match,
    mut mv: MatchMove,
    attempts: u32,
    reasoning: Option<String>,
    raw: String,
) -> ModelMove {
    game.note_attempts(mv.ply, attempts);
    mv.attempts = attempts;
    ModelMove {
        mv,
        reasoning,
        raw,
        attempts,
    }
}

/// Ask a model for one move and record it on the match.
///
/// KnightLM generates against the legal UCI grammar. For other models an
/// unparseable or illegal reply is retried up to [`MatchConfig::max_retries`].
/// The match is untouched on failure.
pub fn request_move(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    cancel: &Cancellation,
) -> Result<ModelMove, ErrorInfo> {
    if game.result().is_some() {
        return Err(protocol_error("the game is over"));
    }
    if is_knightlm_seat(model) {
        return constrained_move(game, provider, model, cancel);
    }
    let budget = game.config().max_retries.max(1) as u32;
    let mut messages = vec![
        ChatMessage::system(move_prompt(game, policy)),
        ChatMessage::user("Your move."),
    ];
    let mut last_error = None;
    for attempt in 1..=budget {
        let request = CompletionRequest::new(model.model.clone(), messages.clone())
            .with_temperature(0.0)
            .with_stream(false);
        let response = provider.complete(&request, cancel, &mut |_event: ProviderEvent| {})?;
        let raw = response.content.trim().to_string();
        match game.apply(&raw) {
            Ok(mv) => {
                let reasoning = policy.keep_reasoning(response.reasoning);
                return Ok(record_model_move(game, mv, attempt, reasoning, raw));
            }
            Err(failure) => {
                // Tell the model what was wrong and try again.
                let reason = failure.to_string();
                messages.push(ChatMessage::assistant(raw.clone()));
                messages.push(ChatMessage::user(format!(
                    "That was not a legal move: {reason}. Reply with one legal move only."
                )));
                last_error = Some(error(
                    error_code::PROTOCOL,
                    format!("the model did not give a legal move: {reason}"),
                    true,
                ));
            }
        }
    }
    Err(last_error
        .unwrap_or_else(|| error(error_code::PROTOCOL, "the model gave no legal move", true)))
}

/// Keep the trained prompt and choose among legal replies by frequency.
/// The direct reply wins ties when included among the tied moves. Every
/// sample uses the same legal-move grammar for the current position.
pub fn request_sampled_knightlm_move(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    cancel: &Cancellation,
    samples: u8,
    temperature: f32,
) -> Result<(ModelMove, KnightLmVote), ErrorInfo> {
    if !(2..=9).contains(&samples) || !(0.1..=1.5).contains(&temperature) {
        return Err(error(
            error_code::PROTOCOL,
            "KnightLM needs 2–9 samples and a temperature from 0.1 to 1.5",
            false,
        ));
    }
    let (request, legal) = knightlm_move_request(game, model)?;
    let direct_move = complete_knightlm_move(provider, &request, &legal, cancel)?;
    let mut candidates = vec![(direct_move.clone(), 1u8)];
    let request = request.with_temperature(temperature);
    for _ in 1..samples {
        let uci = complete_knightlm_move(provider, &request, &legal, cancel)?;
        if let Some((_, votes)) = candidates.iter_mut().find(|(mv, _)| mv == &uci) {
            *votes += 1;
        } else {
            candidates.push((uci, 1));
        }
    }
    // max_by_key takes the last equal element, so reverse the insertion order.
    let (winner, winning_votes) = candidates
        .into_iter()
        .rev()
        .max_by_key(|(_, votes)| *votes)
        .expect("the direct move is always a candidate");
    let played = apply_model_move(game, &winner, 1, None, winner.clone())?;
    Ok((
        played,
        KnightLmVote {
            samples,
            legal_samples: samples,
            winning_votes,
            direct_move,
        },
    ))
}

/// Ask a model to talk about the position.
///
/// Refused outright in a competitive game: the policy is the gate, not the
/// prompt, so nothing has to trust the model to stay quiet.
pub fn request_chat(
    game: &Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    message: &str,
    cancel: &Cancellation,
) -> Result<String, ErrorInfo> {
    if let Some(refusal) = policy.check(PlayAction::Chat) {
        return Err(refusal);
    }
    let system = format!(
        "You are playing a casual chess game and may talk about the position.\n\
         FEN: {}\nLegal moves: {}\nKeep answers short.",
        game.fen(),
        game.legal_moves().join(" ")
    );
    let request = CompletionRequest::new(
        model.model.clone(),
        vec![
            ChatMessage::system(system),
            ChatMessage::user(message.to_string()),
        ],
    )
    .with_temperature(0.3)
    .with_stream(false);
    let response = provider.complete(&request, cancel, &mut |_event: ProviderEvent| {})?;
    Ok(response.content)
}

/// The seat a model holds in a match, if any.
pub fn model_seat(config: &MatchConfig) -> Option<ModelRef> {
    let seat = match (&config.white, &config.black) {
        (Player::Model { provider, model }, _) => Some((provider, model)),
        (_, Player::Model { provider, model }) => Some((provider, model)),
        _ => None,
    };
    seat.map(|(provider, model)| ModelRef::new(provider.clone(), model.clone()))
}

// --- watching two models play ----------------------------------------------

/// Both seats of a watched game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchSeats {
    pub white: ModelRef,
    pub black: ModelRef,
}

/// The two model seats, if this match is a watched game at all.
pub fn watch_seats(config: &MatchConfig) -> Option<WatchSeats> {
    match (&config.white, &config.black) {
        (
            Player::Model {
                provider: wp,
                model: wm,
            },
            Player::Model {
                provider: bp,
                model: bm,
            },
        ) => Some(WatchSeats {
            white: ModelRef::new(wp.clone(), wm.clone()),
            black: ModelRef::new(bp.clone(), bm.clone()),
        }),
        _ => None,
    }
}

/// Play one ply for whichever side is to move.
///
/// A watched game refuses moves while paused, and each side keeps its reasoning
/// only if its own toggle is on, so one side can be annotated and the other
/// left silent in the same game. `served` says the side to move is a KnightLM
/// server: its move is then asked through the seam contract
/// ([`MoveHarness::ServedPlay`]) instead of the generic prompt.
pub fn watch_step_with(
    game: &mut Match,
    provider: &dyn Provider,
    seats: &WatchSeats,
    served: bool,
    cancel: &Cancellation,
) -> Result<WatchStep, ErrorInfo> {
    if game.is_paused() {
        return Err(error(error_code::UNSUPPORTED, "the game is paused", false));
    }
    let color = game.turn();
    let model = if color == shakmaty::Color::White {
        &seats.white
    } else {
        &seats.black
    };
    let keep = game.config().watch.for_side(crate::game::side(color));
    // A watched game is moves-only as far as the policy is concerned; the
    // reasoning flag controls whether the note is kept, not whether talking is
    // allowed.
    let policy = PlayPolicy {
        request_reasoning: keep,
        show_reasoning: keep,
        ..PlayPolicy::competitive()
    };
    let played = if served {
        served_play(game, provider, model, &policy, cancel)?.played
    } else {
        request_move(game, provider, model, &policy, cancel)?
    };
    let annotated = match played.reasoning.as_deref() {
        Some(reasoning) if !reasoning.trim().is_empty() => {
            game.annotate_ply(played.mv.ply, reasoning)
        }
        _ => false,
    };
    Ok(WatchStep {
        mv: played.mv,
        reasoning: played.reasoning,
        attempts: played.attempts,
        annotated,
    })
}

/// How a game ends when its model gave no legal move within its retries. It
/// lost at the board, so the game is rated.
pub const ILLEGAL_MOVE: &str = "illegal move";
/// How a game ends when its model's provider, or the way to it, failed.
/// Nobody's play decided it, so it is never rated.
pub const PROVIDER_FAILURE: &str = "provider failure";

/// One ply of a game between two models.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelPly {
    /// The move, or `None` when the side to move forfeited and the game ended.
    pub step: Option<WatchStep>,
    /// Why the side to move forfeited.
    pub failure: Option<ErrorInfo>,
    /// Tokens the provider reported for the ply, prompt and completion.
    pub tokens: u64,
}

/// Play one ply of a game between two models so that no failure can stall it:
/// a model that gives no legal move within its retries loses by
/// [`ILLEGAL_MOVE`], and one whose provider fails loses by
/// [`PROVIDER_FAILURE`]. A cancelled ply, or one refused before the model was
/// asked, leaves the game as it was and is the error.
pub fn model_ply(
    game: &mut Match,
    provider: &dyn Provider,
    seats: &WatchSeats,
    served: bool,
    cancel: &Cancellation,
) -> Result<ModelPly, ErrorInfo> {
    let counted = Counted {
        inner: provider,
        tokens: AtomicU64::new(0),
        answered: AtomicBool::new(false),
        failed: AtomicBool::new(false),
    };
    let played = watch_step_with(game, &counted, seats, served, cancel);
    let tokens = counted.tokens.load(Ordering::Relaxed);
    let failure = match played {
        Ok(step) => {
            return Ok(ModelPly {
                step: Some(step),
                failure: None,
                tokens,
            });
        }
        Err(failure) => failure,
    };
    let termination = if cancel.is_cancelled() {
        return Err(failure);
    } else if counted.failed.load(Ordering::Relaxed) {
        PROVIDER_FAILURE
    } else if counted.answered.load(Ordering::Relaxed) {
        ILLEGAL_MOVE
    } else {
        return Err(failure);
    };
    let mut ended = game.snapshot();
    ended.state = MatchState::Finished;
    ended.result = Some(MatchResult {
        score: if game.turn() == shakmaty::Color::White {
            Outcome::Black
        } else {
            Outcome::White
        },
        termination: termination.into(),
    });
    *game = Match::from_snapshot(ended).map_err(|e| protocol_error(e.to_string()))?;
    Ok(ModelPly {
        step: None,
        failure: Some(failure),
        tokens,
    })
}

/// A provider that notes what passes through it: the tokens reported, and
/// whether any call was answered or failed.
struct Counted<'a> {
    inner: &'a dyn Provider,
    tokens: AtomicU64,
    answered: AtomicBool,
    failed: AtomicBool,
}

impl Provider for Counted<'_> {
    fn complete(
        &self,
        request: &CompletionRequest,
        cancel: &Cancellation,
        on_event: &mut dyn FnMut(ProviderEvent),
    ) -> Result<CompletionResponse, ErrorInfo> {
        let response = self.inner.complete(request, cancel, on_event);
        match &response {
            Ok(answer) => {
                self.answered.store(true, Ordering::Relaxed);
                let used = u64::from(answer.usage.tokens_in) + u64::from(answer.usage.tokens_out);
                self.tokens.fetch_add(used, Ordering::Relaxed);
            }
            Err(_) => self.failed.store(true, Ordering::Relaxed),
        }
        response
    }
}

// --- the modes-and-tools harness ---------------------------------------------
//
// Opt-in: `request_move` and every existing provider path above are unchanged.
// Contract: docs/model/modes-and-tools.md.

/// How a model's move is obtained.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MoveHarness {
    /// The existing path ([`request_move`]): KnightLM through its legal-move
    /// grammar, other models through the SAN/UCI prompt.
    #[default]
    Default,
    /// Play mode: the model calls tools, ends with `submit_move`.
    Play,
    /// Coach mode: the last legal `Provisional:` line is the move.
    Coach(CoachContext),
    /// Play mode against a KnightLM server (docs/model/seam.md): the contract's play request
    /// (the packet with `legal_moves`) and the `submit_move` call it answers with.
    ServedPlay,
    /// Coach mode against a KnightLM server: the contract's coach turn. The server renders the
    /// coach prompt and reads the `Provisional:` lines; the app gates the move and runs the
    /// coach tool calls it forwards.
    ServedCoach(CoachContext),
}

/// Bounded chat context for a coach turn.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CoachContext {
    pub summary: Option<String>,
    pub recent: Vec<ChatLine>,
}

/// A move from the tools harness, with what happened on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct HarnessMove {
    pub played: ModelMove,
    /// Attempts the gate refused (illegal moves, malformed or invisible calls).
    pub rejected: u32,
    /// The constrained-decoding fallback chose the move: an intervention, not
    /// unaided play.
    pub fallback: bool,
    /// Rule queries spent from the shared [`READ_BUDGET`].
    pub read_calls: usize,
    /// Coach only: legal `Provisional:` lines after the first.
    pub revisions: u32,
    /// Coach only: the reply, shown only once the move is legal and committed.
    pub reply: Option<String>,
    /// Coach only: UI effects of the coach tools, in call order, for the app to
    /// draw. Empty after a fallback, like the reply.
    pub ui: Vec<UiEffect>,
    /// Coach only: the marks on the board when the turn ended.
    pub marks: Vec<Mark>,
    /// Coach only: coach tool calls run (refused calls are not counted).
    pub coach_calls: usize,
}

impl HarnessMove {
    /// A move with nothing to show from a coach and no rule queries.
    fn plain(played: ModelMove, rejected: u32, fallback: bool) -> Self {
        Self {
            played,
            rejected,
            fallback,
            read_calls: 0,
            revisions: 0,
            reply: None,
            ui: Vec::new(),
            marks: Vec::new(),
            coach_calls: 0,
        }
    }
}

const PLAY_MAX_TOKENS: u32 = 600;
const COACH_MAX_TOKENS: u32 = 1024;
const WITH_LEGAL_MOVES: PacketOptions = PacketOptions {
    legal_choices: true,
    derived_features: false,
    legal_move_effects: false,
};

fn protocol_error(message: impl Into<String>) -> ErrorInfo {
    error(error_code::PROTOCOL, message.into(), false)
}

fn play_with_tools(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    cancel: &Cancellation,
) -> Result<HarnessMove, ErrorInfo> {
    let (state, legal) = playable(game)?;
    // No `legal_moves` in the packet: the model asks `list_legal_moves`.
    let packet = packet_json(&state, PacketOptions::default())?;
    let attempts = game.config().max_retries.max(1) as u32;
    let mut gate = SubmitMoveGate::new(legal, attempts);
    let mut session = RuleSession::new(state, READ_BUDGET);
    let toolbox = ModelToolbox::new(ModelMode::Play);
    let mut messages = vec![ChatMessage::user(play_prompt(&packet.to_string()))];
    let mut accepted = None;
    // Every turn either spends an attempt, spends a read, or is a refused read.
    for _ in 0..attempts as usize + READ_BUDGET + 1 {
        let request = CompletionRequest::new(model.model.clone(), messages.clone())
            .with_temperature(0.0)
            .with_max_tokens(PLAY_MAX_TOKENS)
            .with_stream(false);
        let response = provider.complete(&request, cancel, &mut |_event: ProviderEvent| {})?;
        let raw = response.content.trim().to_string();
        messages.push(ChatMessage::assistant(raw.clone()));
        let failure = match parse_model_call(&raw) {
            Err(err) => err.to_string(),
            Ok(call) => match toolbox.check_call(&call) {
                Err(err) => err.to_string(),
                Ok(_) if call.name == "submit_move" => {
                    let mv = call.arguments["move"].as_str().unwrap_or_default();
                    match gate.submit(mv) {
                        SubmitOutcome::Accepted(uci) => {
                            let reasoning = call.arguments["reasoning"].as_str().map(str::to_owned);
                            accepted = Some((uci, reasoning, raw));
                            break;
                        }
                        SubmitOutcome::Rejected { error, .. } => {
                            messages.push(ChatMessage::user(error));
                            continue;
                        }
                        SubmitOutcome::Fallback => break,
                    }
                }
                Ok(_) => {
                    let result = match execute_read(&mut session, &call) {
                        Ok(reply) => format_tool_result(&reply),
                        Err(refusal) => refusal,
                    };
                    messages.push(ChatMessage::user(result));
                    continue;
                }
            },
        };
        match gate.reject(failure) {
            SubmitOutcome::Rejected { error, .. } => messages.push(ChatMessage::user(error)),
            _ => break,
        }
    }
    let read_calls = session.calls();
    let rejected = gate.attempts().saturating_sub(accepted.is_some() as u32);
    let moved = match accepted {
        Some((uci, reasoning, raw)) => {
            let reasoning = policy.keep_reasoning(reasoning);
            let played = apply_model_move(game, &uci, gate.attempts(), reasoning, raw)?;
            HarnessMove::plain(played, rejected, false)
        }
        None => {
            let played = constrained_move(game, provider, model, cancel)?;
            HarnessMove::plain(played, rejected, true)
        }
    };
    Ok(HarnessMove {
        read_calls,
        ..moved
    })
}

fn coach_with_provisional(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    context: &CoachContext,
    cancel: &Cancellation,
) -> Result<HarnessMove, ErrorInfo> {
    let (state, legal) = playable(game)?;
    let packet = packet_json(&state, PacketOptions::default())?.to_string();
    let prompt = coach_prompt(&packet, context.summary.as_deref(), &context.recent)
        .map_err(protocol_error)?;
    let attempts = game.config().max_retries.max(1) as u32;
    let mut tracker = ProvisionalTracker::new(legal, attempts);
    let mut session =
        CoachSession::new(state.record().clone()).map_err(|e| protocol_error(e.to_string()))?;
    let toolbox = ModelToolbox::new(ModelMode::Coach);
    let mut ui: Vec<UiEffect> = Vec::new();
    let mut messages = vec![ChatMessage::user(prompt)];
    let mut text = String::new();
    for _ in 0..attempts {
        let request = CompletionRequest::new(model.model.clone(), messages.clone())
            .with_temperature(0.0)
            .with_max_tokens(COACH_MAX_TOKENS)
            .with_stream(true);
        let mut streamed = String::new();
        let outcome = provider.complete(&request, cancel, &mut |event: ProviderEvent| {
            if let ProviderEvent::ContentDelta(delta) = event {
                streamed.push_str(&delta);
            }
        });
        // Out of tokens or out of time: what arrived still counts, but an
        // unterminated last line may be cut mid-move and is ignored.
        let finished = match &outcome {
            Ok(response) => response.stop_reason != StopReason::MaxTokens,
            Err(_) => false,
        };
        text = match outcome {
            Ok(response) => response.content,
            Err(err) if cancel.is_cancelled() => return Err(err),
            Err(_) => streamed,
        };
        let mut feedback = tracker.feed(&text, finished);
        // Coach tool calls run against the scratch board and the marks, never the
        // real game. Their failures are shown to the model but are not move attempts.
        let mut tool_feedback = Vec::new();
        for parsed in extract_tool_calls(&text) {
            let outcome = match parsed {
                Err(ModelCallError::NotOneCall) if !finished => continue,
                Err(err) => {
                    tool_feedback.push(format!("<tool_error>{err}</tool_error>"));
                    continue;
                }
                Ok(call) => match toolbox.check_call(&call) {
                    Err(err) => {
                        tool_feedback.push(format!("<tool_error>{err}</tool_error>"));
                        continue;
                    }
                    Ok(_) => session.execute(&call),
                },
            };
            tool_feedback.push(format_coach_result(&outcome));
            if let Ok(reply) = outcome
                && let Some(effect) = reply.ui
            {
                ui.push(effect);
            }
        }
        if tracker.committed().is_some() || tracker.exhausted() || !finished {
            break;
        }
        if feedback.is_empty() {
            feedback.push("Start with `Provisional: <legal UCI move>`.".to_owned());
        }
        feedback.extend(tool_feedback);
        messages.push(ChatMessage::assistant(text.clone()));
        messages.push(ChatMessage::user(feedback.join("\n")));
    }
    let rejected = tracker.rejected();
    let revisions = tracker.accepted().saturating_sub(1);
    let coach_calls = session.calls();
    let moved = match tracker.committed().map(str::to_owned) {
        Some(uci) => {
            let played = apply_model_move(game, &uci, tracker.attempts(), None, text.clone())?;
            HarnessMove {
                reply: Some(strip_provisional_lines(&strip_tool_calls(&text))),
                ui,
                marks: session.marks().to_vec(),
                ..HarnessMove::plain(played, rejected, false)
            }
        }
        None => {
            let played = constrained_move(game, provider, model, cancel)?;
            HarnessMove::plain(played, rejected, true)
        }
    };
    Ok(HarnessMove {
        revisions,
        coach_calls,
        ..moved
    })
}

// --- the seam contract: a KnightLM server (docs/model/seam.md) -----------------

/// The packet a KnightLM server needs: with `legal_moves`, which the server keeps for its
/// own commit gate and does not show the model in a coach turn.
fn served_packet(game: &Match) -> Result<(GameState, Value, Vec<String>), ErrorInfo> {
    let (state, legal) = playable(game)?;
    let packet = packet_json(&state, WITH_LEGAL_MOVES)?;
    if packet.get("legal_moves").is_none() {
        return Err(protocol_error("the position packet carries no legal_moves"));
    }
    Ok((state, packet, legal))
}

/// The `knightlm` response extension, when the server sent a well-formed one.
fn served_extension(response: &CompletionResponse) -> Option<KnightlmExt> {
    serde_json::from_value(response.knightlm.clone()?).ok()
}

/// The `(reasoning, move)` of a play completion's `submit_move` call, and the call's
/// arguments as text.
fn served_submission(response: &CompletionResponse) -> Option<(String, String, String)> {
    let call = response.tool_calls.first()?;
    if call.name != "submit_move" {
        return None;
    }
    let mv = call.arguments.get("move")?.as_str()?.to_owned();
    let reasoning = call
        .arguments
        .get("reasoning")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some((reasoning, mv, call.arguments.to_string()))
}

fn served_request(
    model: &ModelRef,
    message: String,
    extension: Value,
    max_tokens: u32,
) -> CompletionRequest {
    CompletionRequest::new(model.model.clone(), vec![ChatMessage::user(message)])
        .with_temperature(0.0)
        .with_max_tokens(max_tokens)
        .with_stream(false)
        .with_knightlm(extension)
}

/// A coach-turn request: the chat as `user`/`assistant` messages, the packet last, and the
/// rolling summary in `knightlm.summary` when there is one.
fn served_coach_request(
    model: &ModelRef,
    summary: Option<&str>,
    recent: &[ChatLine],
    packet: &Value,
    mode: &str,
) -> CompletionRequest {
    let mut messages: Vec<ChatMessage> = recent
        .iter()
        .map(|line| match line.role {
            ChatRole::User => ChatMessage::user(line.text.clone()),
            ChatRole::Assistant => ChatMessage::assistant(line.text.clone()),
        })
        .collect();
    messages.push(ChatMessage::user(packet.to_string()));
    let mut extension = json!({"turn": "coach", "mode": mode});
    if let Some(summary) = summary.filter(|text| !text.is_empty()) {
        extension["summary"] = json!(summary);
    }
    CompletionRequest::new(model.model.clone(), messages)
        .with_temperature(0.0)
        .with_max_tokens(COACH_MAX_TOKENS)
        .with_stream(false)
        .with_knightlm(extension)
}

/// Ask a KnightLM server for its move in the contract's play mode (chat off).
///
/// The request is the contract's play prompt (`PACKET_MARKER` + the packet with `legal_moves`)
/// with `knightlm.mode: "raw"`: the server never repairs a reply, so what comes back is the
/// model's own. The `submit_move` move goes through the commit gate against the real position.
/// An illegal or missing move is not trusted: one more request asks for `constrained` decoding,
/// and a move from it is labelled `fallback` (an intervention, not unaided play). The server's
/// decoding is fixed, so an identical retry would only repeat the refusal.
fn served_play(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    cancel: &Cancellation,
) -> Result<HarnessMove, ErrorInfo> {
    let (_, packet, legal) = served_packet(game)?;
    let prompt = play_prompt(&packet.to_string());
    let ask = |mode: &str| {
        served_request(
            model,
            prompt.clone(),
            json!({"turn": "play", "mode": mode}),
            PLAY_MAX_TOKENS,
        )
    };
    let mut gate = SubmitMoveGate::new(legal.clone(), 1);
    let unaided = provider.complete(&ask("raw"), cancel, &mut |_| {})?;
    if let Some((reasoning, mv, raw)) = served_submission(&unaided)
        && let SubmitOutcome::Accepted(uci) = gate.submit(&mv)
    {
        let reasoning = policy.keep_reasoning(Some(reasoning));
        let played = apply_model_move(game, &uci, 1, reasoning, raw)?;
        return Ok(HarnessMove::plain(played, 0, false));
    }
    // Not trusted: the constrained path chooses, and says so.
    let repaired = provider.complete(&ask("constrained"), cancel, &mut |_| {})?;
    let (reasoning, mv, raw) = served_submission(&repaired).ok_or_else(|| {
        protocol_error("the KnightLM server's constrained reply has no submit_move call")
    })?;
    if !legal.contains(&mv) {
        return Err(protocol_error(
            "the KnightLM server's constrained move is outside the legal move list",
        ));
    }
    let reasoning = policy.keep_reasoning(Some(reasoning));
    let played = apply_model_move(game, &mv, 2, reasoning, raw)?;
    Ok(HarnessMove::plain(played, 1, true))
}

/// Free chat with a KnightLM server (chat on, no move): a coach request whose last chat
/// message is `message`, the packet last. Nothing is played: the reply is the text with its
/// `Provisional:` lines removed, and any coach tool calls are ignored (the caller shows words).
pub fn served_chat(
    game: &Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    context: &CoachContext,
    message: &str,
    cancel: &Cancellation,
) -> Result<String, ErrorInfo> {
    if let Some(refusal) = policy.check(PlayAction::Chat) {
        return Err(refusal);
    }
    let (_, packet, _) = served_packet(game)?;
    let mut recent = context.recent.clone();
    recent.push(ChatLine::new(ChatRole::User, message));
    chat_context(context.summary.as_deref(), &recent).map_err(protocol_error)?;
    let request = served_coach_request(model, context.summary.as_deref(), &recent, &packet, "raw");
    let response = provider.complete(&request, cancel, &mut |_| {})?;
    let reply = strip_provisional_lines(&response.content);
    if reply.is_empty() {
        return Err(protocol_error("the model sent no reply"));
    }
    Ok(reply)
}

/// One coach turn against a KnightLM server (chat on).
///
/// The request is the chat so far (`context.recent` as `user`/`assistant` messages, the rolling
/// summary in `knightlm.summary`) and the fresh packet, with `legal_moves`, as the last user
/// message. The server renders the coach prompt (`Mode: coach`, both schemas, no legal list),
/// reads the `Provisional:` lines and answers with the reply, the coach tool calls to run
/// and its move in `knightlm.coach`. The move goes through the commit gate here; without a
/// legal one a `constrained` request chooses and the result says `fallback` with no reply.
fn served_coach(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    context: &CoachContext,
    cancel: &Cancellation,
) -> Result<HarnessMove, ErrorInfo> {
    let (state, packet, legal) = served_packet(game)?;
    let mut session =
        CoachSession::new(state.record().clone()).map_err(|e| protocol_error(e.to_string()))?;
    // Bounded here exactly as the server bounds it, so a refusal is ours and plain.
    chat_context(context.summary.as_deref(), &context.recent).map_err(protocol_error)?;
    let summary = context.summary.as_deref();
    let ask = |mode: &str| served_coach_request(model, summary, &context.recent, &packet, mode);
    let unaided = provider.complete(&ask("raw"), cancel, &mut |_| {})?;
    let decided = |response: &CompletionResponse| {
        served_extension(response)
            .and_then(|ext| ext.coach)
            .ok_or_else(|| {
                protocol_error("the KnightLM server's coach reply has no knightlm.coach object")
            })
    };
    let coach = decided(&unaided)?;
    let legal_unaided = coach
        .mv
        .clone()
        .filter(|mv| !coach.fallback && legal.contains(mv));
    let (response, uci, fallback, coach) = match legal_unaided {
        Some(uci) => (unaided, uci, false, coach),
        None => {
            // No legal provisional line, or a move outside the legal list: the constrained
            // path chooses, and the commentary stays withheld.
            let repaired = provider.complete(&ask("constrained"), cancel, &mut |_| {})?;
            let again = decided(&repaired)?;
            let uci = again
                .mv
                .clone()
                .filter(|mv| legal.contains(mv))
                .ok_or_else(|| {
                    protocol_error(
                        "the KnightLM server's constrained move is outside the legal move list",
                    )
                })?;
            (repaired, uci, true, again)
        }
    };
    let rejected = coach.rejected + u32::from(fallback);
    let revisions = (coach.provisional.len() as u32).saturating_sub(1);
    let mut ui = Vec::new();
    let mut reply = None;
    if !fallback {
        // Coach tool calls run against the scratch board and the marks, never the real game.
        for call in &response.tool_calls {
            let call = ModelCall {
                name: call.name.clone(),
                arguments: call.arguments.clone(),
            };
            if let Ok(done) = session.execute(&call)
                && let Some(effect) = done.ui
            {
                ui.push(effect);
            }
        }
        reply = Some(strip_provisional_lines(&response.content));
    }
    let raw = response.content.clone();
    let attempts = 1 + u32::from(fallback);
    let played = apply_model_move(game, &uci, attempts, None, raw)?;
    Ok(HarnessMove {
        played,
        rejected,
        fallback,
        read_calls: 0,
        revisions,
        reply,
        ui,
        marks: if fallback {
            Vec::new()
        } else {
            session.marks().to_vec()
        },
        coach_calls: if fallback { 0 } else { session.calls() },
    })
}

/// Whether `model` is a KnightLM seat, which answers through its legal-move grammar.
fn is_knightlm_seat(model: &ModelRef) -> bool {
    crate::provider::is_lamu_knightlm(model) || model.provider == crate::provider::SERVE_PROVIDER
}

/// Obtain one model move with the chosen harness.
///
/// [`MoveHarness::Default`] is exactly [`request_move`]. [`MoveHarness::Play`]
/// and [`MoveHarness::Coach`] follow docs/model/modes-and-tools.md: the retry
/// budget is `MatchConfig::max_retries` (at least one), and when the model
/// commits no legal move the existing constrained-decoding path chooses one and
/// the result says so (`fallback`). The match is untouched on failure.
pub fn request_move_with_harness(
    game: &mut Match,
    provider: &dyn Provider,
    model: &ModelRef,
    policy: &PlayPolicy,
    harness: &MoveHarness,
    cancel: &Cancellation,
) -> Result<HarnessMove, ErrorInfo> {
    match harness {
        MoveHarness::Default => {
            let played = request_move(game, provider, model, policy, cancel)?;
            Ok(HarnessMove::plain(played, 0, false))
        }
        MoveHarness::Play => play_with_tools(game, provider, model, policy, cancel),
        MoveHarness::Coach(context) => {
            coach_with_provisional(game, provider, model, context, cancel)
        }
        MoveHarness::ServedPlay => served_play(game, provider, model, policy, cancel),
        MoveHarness::ServedCoach(context) => served_coach(game, provider, model, context, cancel),
    }
}
