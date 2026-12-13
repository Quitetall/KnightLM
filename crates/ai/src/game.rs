//! Match state machine: a pure, replayable chess game with players and clocks.
//!
//! The rules engine is `shakmaty`; the context/agent layers drive this type.
//! No I/O and no model calls happen here.

use anyhow::{Context, Result, bail};
use knightlm_core::state::{START_FEN, parse_chess};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::{San, SanPlus};
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

use rbc_wire::Outcome;
pub use rbc_wire::{
    CHESS960_RULESET, ClockState, MatchConfig, MatchMove, MatchResult, MatchState, Player,
    STANDARD_RULESET, Side, TimeControl, WatchSettings,
};

/// The side `color` names.
pub const fn side(color: Color) -> Side {
    match color {
        Color::White => Side::White,
        Color::Black => Side::Black,
    }
}

/// The clock `color` runs on.
const fn side_clock(clock: &mut ClockState, color: Color) -> &mut u64 {
    match color {
        Color::White => &mut clock.white_ms,
        Color::Black => &mut clock.black_ms,
    }
}

/// The result when `color` loses.
const fn loss_for(color: Color) -> Outcome {
    match color {
        Color::White => Outcome::Black,
        Color::Black => Outcome::White,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSnapshot {
    pub config: MatchConfig,
    pub state: MatchState,
    pub moves: Vec<MatchMove>,
    pub result: Option<MatchResult>,
    #[serde(default)]
    pub clock: Option<ClockState>,
}

#[derive(Debug, Clone)]
pub struct Match {
    config: MatchConfig,
    state: MatchState,
    moves: Vec<MatchMove>,
    result: Option<MatchResult>,
    clock: Option<ClockState>,
    position: Chess,
    mode: CastlingMode,
    /// The start position as `fen` writes it, for counting repetitions.
    start: String,
}

impl Match {
    pub fn new(config: MatchConfig) -> Result<Self> {
        let (position, mode) = parse_chess(&config.start_fen).context("invalid start FEN")?;
        let state = match position.turn() {
            Color::White => MatchState::AwaitingWhite,
            Color::Black => MatchState::AwaitingBlack,
        };
        let clock = config
            .time_control
            .map(|control| ClockState::start(&control));
        let start = Fen::from_position(&position, EnPassantMode::Legal).to_string();
        Ok(Self {
            config,
            state,
            moves: Vec::new(),
            result: None,
            clock,
            position,
            mode,
            start,
        })
    }

    pub fn config(&self) -> &MatchConfig {
        &self.config
    }

    pub fn state(&self) -> &MatchState {
        &self.state
    }

    pub fn moves(&self) -> &[MatchMove] {
        &self.moves
    }

    pub fn result(&self) -> Option<&MatchResult> {
        self.result.as_ref()
    }

    pub fn clock(&self) -> Option<&ClockState> {
        self.clock.as_ref()
    }

    /// Charge the running clock up to `at_ms`.
    ///
    /// Returns the match result when the side to move has run out of time; the
    /// match is then finished and no further move may be played. A caller with
    /// a clock calls this on a timer, and the state machine stays pure: nothing
    /// here reads the system clock.
    ///
    /// The **first** tick starts the clock and charges nothing; call it when
    /// the match begins (or when a resumed match resumes) so the first move is
    /// charged from the right instant.
    pub fn tick(&mut self, at_ms: i64) -> Option<MatchResult> {
        if self.state == MatchState::Finished {
            return None;
        }
        let color = self.position.turn();
        let clock = self.clock.as_mut()?;
        if let Some(last_at) = clock.last_at {
            let elapsed = (at_ms - last_at).max(0) as u64;
            let left = side_clock(clock, color);
            *left = left.saturating_sub(elapsed);
        }
        clock.last_at = Some(at_ms);
        if *side_clock(clock, color) > 0 {
            return None;
        }
        // Running out of time loses, whatever the position says.
        self.finish(loss_for(color), "timeout");
        self.result.clone()
    }

    fn finish(&mut self, score: Outcome, termination: &str) {
        self.result = Some(MatchResult {
            score,
            termination: termination.into(),
        });
        self.state = MatchState::Finished;
    }

    pub fn turn(&self) -> Color {
        self.position.turn()
    }

    pub fn fen(&self) -> String {
        Fen::from_position(&self.position, EnPassantMode::Legal).to_string()
    }

    pub fn legal_moves(&self) -> Vec<String> {
        self.position
            .legal_moves()
            .into_iter()
            .map(|mv| SanPlus::from_move(self.position.clone(), mv).to_string())
            .collect()
    }

    pub(crate) fn legal_uci_moves(&self) -> Vec<String> {
        let mut moves: Vec<_> = self
            .position
            .legal_moves()
            .into_iter()
            .map(|mv| UciMove::from_move(mv, self.mode).to_string())
            .collect();
        moves.sort();
        moves
    }

    /// Apply one move in an untimed match, or in a timed one whose clock this
    /// caller does not run.
    pub fn apply(&mut self, input: &str) -> Result<MatchMove> {
        let record = self.play(input)?;
        self.end_on_repetition();
        Ok(record)
    }

    /// A move, ended by the rules every game has always had. Repetition is
    /// left to `apply`, so replaying a stored game never ends it earlier than
    /// it ended when it was played.
    fn play(&mut self, input: &str) -> Result<MatchMove> {
        if self.state == MatchState::Finished {
            bail!("match is finished");
        }
        let raw = input.trim();
        if raw.is_empty() {
            bail!("empty move");
        }
        let mv = if let Ok(uci) = UciMove::from_ascii(raw.as_bytes()) {
            uci.to_move(&self.position).ok()
        } else {
            San::from_ascii(raw.as_bytes())
                .ok()
                .and_then(|san| san.to_move(&self.position).ok())
        }
        .with_context(|| format!("{raw} is not a legal move"))?;
        if !self.position.is_legal(mv) {
            bail!("{raw} is not legal in this position");
        }
        let color = self.position.turn();
        let san = SanPlus::from_move(self.position.clone(), mv).to_string();
        let uci = UciMove::from_move(mv, self.mode).to_string();
        let next = self.position.clone().play(mv)?;
        self.position = next;
        let record = MatchMove {
            ply: self.moves.len() as u32 + 1,
            color: if color == Color::White {
                "white"
            } else {
                "black"
            }
            .into(),
            san,
            uci,
            fen: self.fen(),
            comment: None,
            attempts: 0,
        };
        self.moves.push(record.clone());
        self.update_state();
        Ok(record)
    }

    /// Apply one move at `at_ms`, charging the mover's clock first and adding
    /// its increment after the move.
    pub fn apply_at(&mut self, input: &str, at_ms: i64) -> Result<MatchMove> {
        if self.tick(at_ms).is_some() {
            bail!("the clock ran out");
        }
        let color = self.turn();
        let played = self.apply(input)?;
        if let (Some(clock), Some(control)) = (self.clock.as_mut(), self.config.time_control) {
            let left = side_clock(clock, color);
            *left = left.saturating_add(control.increment_ms);
            clock.last_at = Some(at_ms);
        }
        Ok(played)
    }

    /// Rebuild a match from its config and move log. The moves are replayed;
    /// what a replay cannot work out (the comment and the model's attempt
    /// count) is copied from the log.
    fn replay(config: MatchConfig, log: &[MatchMove]) -> Result<Self> {
        let mut game = Self::new(config)?;
        for logged in log {
            game.play(&logged.uci)?;
            if let Some(record) = game.moves.last_mut() {
                record.comment.clone_from(&logged.comment);
                record.attempts = logged.attempts;
            }
        }
        Ok(game)
    }

    fn update_state(&mut self) {
        if self.position.is_checkmate() {
            self.finish(loss_for(self.turn()), "checkmate");
        } else if self.position.is_stalemate() {
            self.finish(Outcome::Draw, "stalemate");
        } else if self.position.is_insufficient_material() {
            self.finish(Outcome::Draw, "insufficient material");
        } else if self.position.halfmoves() >= 100 {
            self.finish(Outcome::Draw, "fifty-move rule");
        } else if self.moves.len() >= self.config.max_plies as usize {
            self.finish(Outcome::Draw, "max plies");
        } else {
            self.state = self.awaiting_state();
        }
    }

    /// How many times the position on the board has stood there, this time
    /// included. A position is its placement, side to move, castling rights and
    /// a legal en passant capture: the FEN without its two move counters.
    fn occurrences(&self) -> usize {
        let key = |fen: &str| fen.split(' ').take(4).collect::<Vec<_>>().join(" ");
        let now = key(&self.fen());
        std::iter::once(self.start.as_str())
            .chain(self.moves.iter().map(|mv| mv.fen.as_str()))
            .filter(|fen| key(fen) == now)
            .count()
    }

    /// Fivefold repetition ends any game. Threefold is a person's claim, so it
    /// ends a game by itself only when no person sits at the board.
    fn end_on_repetition(&mut self) {
        if self.result.is_some() {
            return;
        }
        let seen = self.occurrences();
        let person = matches!(self.config.white, Player::Human { .. })
            || matches!(self.config.black, Player::Human { .. });
        if seen >= 5 {
            self.finish(Outcome::Draw, "fivefold repetition");
        } else if seen >= 3 && !person {
            self.finish(Outcome::Draw, "threefold repetition");
        }
    }

    /// Whether the position stands for the third time, so a draw may be claimed.
    pub fn can_claim_draw(&self) -> bool {
        self.result.is_none() && self.occurrences() >= 3
    }

    /// A draw claimed on a threefold repetition. Refused when there is none to
    /// claim or the game is over.
    pub fn claim_draw(&mut self) -> bool {
        if !self.can_claim_draw() {
            return false;
        }
        self.finish(Outcome::Draw, "threefold repetition");
        true
    }

    /// Take back the last move, returning it.
    ///
    /// The position is rebuilt from the move list rather than reversed, so a
    /// takeback cannot leave a half-applied move behind. The clock is untouched:
    /// time already spent is time spent, which is what a casual game wants.
    pub fn takeback(&mut self) -> Option<MatchMove> {
        if self.state == MatchState::Finished {
            return None;
        }
        let (taken, kept) = self.moves.split_last()?;
        let taken = MatchMove {
            comment: None,
            ..taken.clone()
        };
        let rebuilt = Self::replay(self.config.clone(), kept).ok()?;
        *self = Self {
            clock: self.clock,
            ..rebuilt
        };
        Some(taken)
    }

    /// Record how many replies a model needed for a ply.
    ///
    /// The move is already on the board; this only annotates it, so the record
    /// can say that a ply took three attempts without the move being replayed.
    pub fn note_attempts(&mut self, ply: u32, attempts: u32) -> bool {
        match self.moves.iter_mut().find(|mv| mv.ply == ply) {
            Some(record) => {
                record.attempts = attempts;
                true
            }
            None => false,
        }
    }

    /// Attach a comment to an already-played ply, shown in the PGN export.
    ///
    /// Returns whether the ply exists; a comment on a ply that was never played
    /// is refused rather than stored somewhere nothing reads.
    pub fn annotate_ply(&mut self, ply: u32, comment: impl Into<String>) -> bool {
        let comment = comment.into();
        match self.moves.iter_mut().find(|mv| mv.ply == ply) {
            Some(mv) => {
                let text = comment.trim();
                mv.comment = (!text.is_empty()).then(|| text.to_string());
                true
            }
            None => false,
        }
    }

    /// Stop the game where it stands; a paused match is not over.
    pub fn pause(&mut self) -> bool {
        if matches!(self.state, MatchState::Finished | MatchState::Paused) {
            return false;
        }
        self.state = MatchState::Paused;
        true
    }

    /// Continue from where it was paused.
    pub fn resume(&mut self) -> bool {
        if self.state != MatchState::Paused {
            return false;
        }
        self.state = self.awaiting_state();
        true
    }

    /// Whether the game accepts a move right now.
    pub const fn is_paused(&self) -> bool {
        matches!(self.state, MatchState::Paused)
    }

    /// The state a live game is in, given whose turn it is.
    fn awaiting_state(&self) -> MatchState {
        if self.result.is_some() || self.moves.len() >= self.config.max_plies as usize {
            MatchState::Finished
        } else if self.position.turn().eq(&shakmaty::Color::White) {
            MatchState::AwaitingWhite
        } else {
            MatchState::AwaitingBlack
        }
    }

    /// Put the game back to its start, keeping the config and the clock setup.
    ///
    /// The record is deliberately dropped: a reset is a new game, not an edit
    /// of the old one, and keeping the plies would make the PGN a lie.
    pub fn reset(&mut self) -> bool {
        let config = self.config.clone();
        let Ok(fresh) = Match::new(config) else {
            return false;
        };
        *self = fresh;
        true
    }

    /// A draw both players agreed to. Refused once the game is over.
    pub fn agree_draw(&mut self) -> bool {
        if self.state == MatchState::Finished {
            return false;
        }
        self.finish(Outcome::Draw, "agreement");
        true
    }

    /// A resignation by `color`. Refused once the game is over, so a result
    /// already reached is never rewritten.
    pub fn resign(&mut self, color: Color) -> bool {
        if self.state == MatchState::Finished {
            return false;
        }
        self.finish(loss_for(color), "resignation");
        true
    }

    pub fn snapshot(&self) -> MatchSnapshot {
        MatchSnapshot {
            config: self.config.clone(),
            state: self.state.clone(),
            moves: self.moves.clone(),
            result: self.result.clone(),
            clock: self.clock,
        }
    }

    pub fn from_snapshot(snapshot: MatchSnapshot) -> Result<Self> {
        let mut game = Self::replay(snapshot.config, &snapshot.moves)?;
        // Positions replay from the moves; clocks cannot, so they are restored.
        if let Some(clock) = snapshot.clock {
            game.clock = Some(clock);
        }
        if let Some(result) = snapshot
            .result
            .filter(|_| matches!(snapshot.state, MatchState::Finished))
        {
            game.result = Some(result);
            game.state = MatchState::Finished;
        }
        if matches!(snapshot.state, MatchState::Paused) {
            game.state = MatchState::Paused;
        }
        Ok(game)
    }

    pub fn pgn(&self) -> String {
        let mut out = String::new();
        let white = self.config.white.display_name();
        let black = self.config.black.display_name();
        out.push_str("[Event \"Assistant match\"]\n");
        if let Some(control) = self.config.time_control {
            out.push_str(&format!(
                "[TimeControl \"{}:{}\"]\n",
                control.initial_ms / 1000,
                control.increment_ms / 1000
            ));
        }
        out.push_str(&pgn_tag("White", &white));
        out.push_str(&pgn_tag("Black", &black));
        if self.config.ruleset == CHESS960_RULESET {
            out.push_str(&pgn_tag("Variant", "Chess960"));
        }
        out.push_str(&pgn_setup_tags(&self.config.start_fen));
        let score = self.result.as_ref().map_or("*", |r| r.score.pgn());
        out.push_str(&format!("[Result \"{score}\"]\n"));
        out.push_str(&format!(
            "[Termination \"{}\"]\n\n",
            self.result
                .as_ref()
                .map(|r| r.termination.as_str())
                .unwrap_or("unterminated")
        ));
        for (index, mv) in self.moves.iter().enumerate() {
            if index % 2 == 0 {
                out.push_str(&format!("{}. ", index / 2 + 1));
            }
            out.push_str(&mv.san);
            if let Some(comment) = &mv.comment {
                // PGN comments do not nest: {…} is the whole syntax.
                out.push_str(&format!(" {{{}}}", comment.replace('}', ")")));
            }
            out.push(' ');
        }
        out.push_str(score);
        out.push('\n');
        out
    }
}

/// One PGN header line. A quote or a backslash is escaped, and a line break
/// becomes a space: a blank line would end the headers early.
pub(crate) fn pgn_tag(name: &str, value: &str) -> String {
    let value = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ");
    format!("[{name} \"{value}\"]\n")
}

/// The header lines a game needs when it does not start from the standard
/// position; empty when it does.
pub(crate) fn pgn_setup_tags(start_fen: &str) -> String {
    match start_fen.trim() {
        START_FEN => String::new(),
        fen => pgn_tag("SetUp", "1") + &pgn_tag("FEN", fen),
    }
}

/// Numbered movetext without a result: `1. e4 e5 2. Nf3`.
pub(crate) fn pgn_movetext(moves: &[String]) -> String {
    moves
        .chunks(2)
        .enumerate()
        .map(|(index, pair)| format!("{}. {}", index + 1, pair.join(" ")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_seat_round_trips_and_names_itself() {
        let seat: Player = serde_json::from_str(r#"{"kind":"engine","elo":1600}"#).unwrap();
        assert_eq!(
            seat,
            Player::Engine {
                engine: String::new(),
                elo: Some(1600)
            }
        );
        assert_eq!(seat.display_name(), "Engine (Elo 1600)");
        let full = Player::Engine {
            engine: "Stockfish".into(),
            elo: None,
        };
        assert_eq!(full.display_name(), "Stockfish");
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "engine", "engine": "Stockfish"})
        );

        let config = MatchConfig {
            white: seat,
            ..MatchConfig::default()
        };
        let pgn = Match::new(config).unwrap().pgn();
        assert!(pgn.contains("[White \"Engine (Elo 1600)\"]"), "{pgn}");
        assert!(pgn.contains("[Black \"test/test\"]"), "{pgn}");
    }

    #[test]
    fn a_pgn_tag_stays_on_one_well_formed_line() {
        assert_eq!(pgn_tag("White", "Alex"), "[White \"Alex\"]\n");
        assert_eq!(
            pgn_tag("White", "A \"B\" \\\n\n[Event"),
            "[White \"A \\\"B\\\" \\\\  [Event\"]\n"
        );
    }

    #[test]
    fn only_a_custom_start_needs_setup_tags() {
        assert_eq!(pgn_setup_tags(START_FEN), "");
        assert_eq!(
            pgn_setup_tags("7k/5K2/4Q3/8/8/8/8/8 w - - 0 1"),
            "[SetUp \"1\"]\n[FEN \"7k/5K2/4Q3/8/8/8/8/8 w - - 0 1\"]\n"
        );
    }

    #[test]
    fn movetext_numbers_each_pair() {
        let moves = |list: &[&str]| list.iter().map(|m| (*m).to_string()).collect::<Vec<_>>();
        assert_eq!(pgn_movetext(&[]), "");
        assert_eq!(
            pgn_movetext(&moves(&["e4", "e5", "Nf3"])),
            "1. e4 e5 2. Nf3"
        );
    }

    #[test]
    fn an_agreed_draw_ends_the_game_once() {
        let mut game = Match::new(MatchConfig::default()).unwrap();
        game.apply("e4").unwrap();
        assert!(game.agree_draw());
        let result = game.result().expect("finished");
        assert_eq!(result.score, Outcome::Draw);
        assert_eq!(result.termination, "agreement");
        assert_eq!(serde_json::to_value(result).unwrap()["score"], "1/2-1/2");
        assert!(!game.agree_draw(), "a finished game cannot be drawn again");
        assert!(game.pgn().contains("[Result \"1/2-1/2\"]"));
    }

    #[test]
    fn a_stored_score_is_one_of_the_three_pgn_tokens() {
        let stored = |score: &str| {
            serde_json::from_value::<MatchResult>(
                serde_json::json!({"score": score, "termination": "x"}),
            )
        };
        assert_eq!(stored("1-0").unwrap().score, Outcome::White);
        assert_eq!(stored("0-1").unwrap().score, Outcome::Black);
        assert!(stored("2-0").is_err());
    }

    /// Knights out and back: every four plies the start position stands again.
    const SHUFFLE: [&str; 4] = ["Nf3", "Nf6", "Ng1", "Ng8"];

    fn shuffled(config: MatchConfig, plies: usize) -> Match {
        let mut game = Match::new(config).unwrap();
        for mv in SHUFFLE.iter().cycle().take(plies) {
            game.apply(mv).unwrap();
        }
        game
    }

    fn models() -> MatchConfig {
        let model = |name: &str| Player::Model {
            provider: "local:rbc-test-bot".into(),
            model: name.into(),
        };
        MatchConfig {
            white: model("a"),
            black: model("b"),
            ..MatchConfig::default()
        }
    }

    #[test]
    fn a_threefold_repetition_is_a_persons_claim() {
        let mut game = shuffled(MatchConfig::default(), 4);
        assert!(!game.can_claim_draw(), "the start has stood twice");
        assert!(!game.claim_draw());
        let mut game = shuffled(MatchConfig::default(), 8);
        assert_eq!(game.result(), None, "a person's game goes on");
        assert!(game.can_claim_draw());
        assert!(game.claim_draw());
        let result = game.result().expect("claimed");
        assert_eq!(
            (result.score, result.termination.as_str()),
            (Outcome::Draw, "threefold repetition")
        );
        assert!(
            !game.claim_draw(),
            "a finished game cannot be claimed again"
        );
    }

    #[test]
    fn a_fivefold_repetition_ends_any_game() {
        let game = shuffled(MatchConfig::default(), 15);
        assert_eq!(game.result(), None);
        let game = shuffled(MatchConfig::default(), 16);
        let result = game.result().expect("drawn");
        assert_eq!(
            (result.score, result.termination.as_str()),
            (Outcome::Draw, "fivefold repetition")
        );
        assert_eq!(game.state(), &MatchState::Finished);
    }

    #[test]
    fn two_models_draw_on_a_threefold_repetition() {
        assert_eq!(shuffled(models(), 7).result(), None);
        let game = shuffled(models(), 8);
        assert_eq!(
            game.result().map(|result| result.termination.as_str()),
            Some("threefold repetition")
        );
        assert!(!game.can_claim_draw());
    }

    /// A game stored before repetition ended games loads as it was, and the
    /// next move is judged by the rules of now.
    #[test]
    fn an_old_game_that_repeated_still_loads_and_goes_on() {
        let played = shuffled(
            MatchConfig {
                white: Player::Human {
                    name: "White".into(),
                },
                black: Player::Human {
                    name: "Black".into(),
                },
                ..MatchConfig::default()
            },
            12,
        );
        let stored = MatchSnapshot {
            config: models(),
            ..played.snapshot()
        };
        let mut game = Match::from_snapshot(stored).expect("the old game loads");
        assert_eq!(game.result(), None);
        assert_eq!(game.moves().len(), 12);
        game.apply("Nf3").unwrap();
        assert_eq!(
            game.result().map(|result| result.termination.as_str()),
            Some("threefold repetition")
        );
    }

    #[test]
    fn a_takeback_does_not_end_the_game() {
        let mut game = shuffled(MatchConfig::default(), 9);
        assert!(game.takeback().is_some());
        assert_eq!(game.result(), None);
        assert!(game.can_claim_draw());
    }

    #[test]
    fn a_chess960_game_castles_with_the_rook_it_names_and_says_so_in_its_pgn() {
        let fen = "4k3/8/8/8/8/8/8/RK6 w Q - 0 1";
        let mut game = Match::new(MatchConfig {
            start_fen: fen.into(),
            ruleset: CHESS960_RULESET.into(),
            white: Player::Human {
                name: "White".into(),
            },
            black: Player::Human {
                name: "Black".into(),
            },
            ..MatchConfig::default()
        })
        .unwrap();
        // The king takes its own rook: the way a Chess960 engine writes castling.
        game.apply("b1a1").unwrap();
        assert!(
            game.fen().starts_with("4k3/8/8/8/8/8/8/2KR4 b"),
            "{}",
            game.fen()
        );
        assert_eq!(game.moves()[0].san, "O-O-O");
        let pgn = game.pgn();
        assert!(pgn.contains("[Variant \"Chess960\"]\n"), "{pgn}");
        assert!(
            pgn.contains(&format!("[SetUp \"1\"]\n[FEN \"{fen}\"]\n")),
            "{pgn}"
        );
        let standard = Match::new(MatchConfig::default()).unwrap().pgn();
        assert!(
            !standard.contains("[Variant") && !standard.contains("[FEN"),
            "{standard}"
        );
    }
}
