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

use crate::tournament::Outcome;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Player {
    Human {
        name: String,
    },
    Model {
        provider: String,
        model: String,
    },
    /// A UCI engine seat. `engine` names a configured engine (empty means the
    /// default engine); `elo` asks the engine to limit its strength.
    Engine {
        #[serde(default)]
        engine: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elo: Option<u32>,
    },
}

impl Player {
    /// The name this seat carries in a PGN header.
    pub fn display_name(&self) -> String {
        match self {
            Player::Human { name } => name.clone(),
            Player::Model { provider, model } => format!("{provider}/{model}"),
            Player::Engine { engine, elo } => {
                let name = if engine.trim().is_empty() {
                    "Engine"
                } else {
                    engine.as_str()
                };
                match elo {
                    Some(elo) => format!("{name} (Elo {elo})"),
                    None => name.to_string(),
                }
            }
        }
    }
}

/// A chess clock in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeControl {
    /// Time each side starts with.
    pub initial_ms: u64,
    /// Time added to a side after it moves.
    #[serde(default)]
    pub increment_ms: u64,
}

/// Time left for each side.
///
/// The state machine has no clock of its own: a caller that wants time to pass
/// passes the timestamp (`tick`, `apply_at`). That keeps a match replayable —
/// the same moves at the same timestamps always produce the same result — and
/// keeps tests deterministic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockState {
    pub white_ms: u64,
    pub black_ms: u64,
    /// When the running side's clock was last charged, in Unix milliseconds.
    #[serde(default)]
    pub last_at: Option<i64>,
}

impl ClockState {
    /// Both sides start with `control.initial_ms`.
    pub fn start(control: &TimeControl) -> Self {
        Self {
            white_ms: control.initial_ms,
            black_ms: control.initial_ms,
            last_at: None,
        }
    }

    /// Time left for `color`.
    pub fn remaining(&self, color: Color) -> u64 {
        match color {
            Color::White => self.white_ms,
            _ => self.black_ms,
        }
    }

    fn charge(&mut self, color: Color, elapsed_ms: u64) {
        let remaining = self.remaining(color).saturating_sub(elapsed_ms);
        match color {
            Color::White => self.white_ms = remaining,
            _ => self.black_ms = remaining,
        }
    }

    fn add(&mut self, color: Color, increment_ms: u64) {
        match color {
            Color::White => self.white_ms = self.white_ms.saturating_add(increment_ms),
            _ => self.black_ms = self.black_ms.saturating_add(increment_ms),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchConfig {
    pub start_fen: String,
    pub white: Player,
    pub black: Player,
    pub max_plies: u32,
    #[serde(default = "default_retries")]
    pub max_retries: u8,
    #[serde(default)]
    pub rated: bool,
    #[serde(default = "default_ruleset")]
    pub ruleset: String,
    /// Absent means an untimed match.
    #[serde(default)]
    pub time_control: Option<TimeControl>,
    /// Which sides keep their reasoning in the record. A tournament of models
    /// is often run with one side annotated and the other silent.
    #[serde(default)]
    pub watch: WatchSettings,
}

/// Per-side reasoning toggles for a watched game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WatchSettings {
    #[serde(default)]
    pub white_reasoning: bool,
    #[serde(default)]
    pub black_reasoning: bool,
}

impl WatchSettings {
    /// Whether this side's reasoning is kept.
    pub const fn for_side(&self, color: Color) -> bool {
        match color {
            Color::White => self.white_reasoning,
            Color::Black => self.black_reasoning,
        }
    }

    /// Both sides annotated.
    pub const fn both() -> Self {
        Self {
            white_reasoning: true,
            black_reasoning: true,
        }
    }
}

fn default_retries() -> u8 {
    3
}

/// The only rules a match is played by.
pub const STANDARD_RULESET: &str = "standard-v1";

fn default_ruleset() -> String {
    STANDARD_RULESET.into()
}

impl Default for MatchConfig {
    fn default() -> Self {
        Self {
            start_fen: START_FEN.into(),
            white: Player::Human {
                name: "White".into(),
            },
            black: Player::Model {
                provider: "test".into(),
                model: "test".into(),
            },
            max_plies: 300,
            max_retries: 3,
            rated: false,
            ruleset: default_ruleset(),
            time_control: None,
            watch: WatchSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchState {
    AwaitingWhite,
    AwaitingBlack,
    Finished,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchMove {
    pub ply: u32,
    /// `white` or `black`.
    pub color: String,
    pub san: String,
    pub uci: String,
    pub fen: String,
    /// PGN comment written after the move, as `{...}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// How many replies the model needed before one was legal. `0` means the
    /// move did not come from a model (a human, or a replay); `1` is a clean
    /// first answer, and more means the model had to be corrected.
    ///
    /// This is what "legal rate" is measured from, so it is recorded rather than
    /// inferred.
    #[serde(default)]
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchResult {
    /// Stored as `1-0`, `0-1` or `1/2-1/2`.
    #[serde(with = "pgn_score")]
    pub score: Outcome,
    pub termination: String,
}

/// [`Outcome`] as its PGN token. A tournament stores the same type by name.
mod pgn_score {
    use super::Outcome;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(score: &Outcome, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(score.pgn())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Outcome, D::Error> {
        let token = String::deserialize(deserializer)?;
        Outcome::from_pgn(&token).ok_or_else(|| D::Error::custom(format!("unknown score {token}")))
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
        Ok(Self {
            config,
            state,
            moves: Vec::new(),
            result: None,
            clock,
            position,
            mode,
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
            clock.charge(color, elapsed);
        }
        clock.last_at = Some(at_ms);
        if clock.remaining(color) > 0 {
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
            clock.add(color, control.increment_ms);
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
            game.apply(&logged.uci)?;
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
}
