//! Match state machine: a pure, replayable chess game with players and clocks.
//!
//! The rules engine is `shakmaty`; the context/agent layers drive this type.
//! No I/O and no model calls happen here.

use anyhow::{Context, Result, bail};
use knightlm_core::state::parse_chess;
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::{San, SanPlus};
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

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

fn default_ruleset() -> String {
    "standard-v1".into()
}

impl Default for MatchConfig {
    fn default() -> Self {
        Self {
            start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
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
            ruleset: "standard-v1".into(),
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
    Aborted,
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
    /// `1-0`, `0-1` or `1/2-1/2`.
    pub score: String,
    pub termination: String,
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
        if matches!(self.state, MatchState::Finished | MatchState::Aborted) {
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
        let score = if color == Color::White { "0-1" } else { "1-0" };
        let result = MatchResult {
            score: score.into(),
            termination: "timeout".into(),
        };
        self.result = Some(result.clone());
        self.state = MatchState::Finished;
        Some(result)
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
        self.play(input, None)
    }

    /// Apply one move at `at_ms`, charging the mover's clock first and adding
    /// its increment after the move.
    pub fn apply_at(&mut self, input: &str, at_ms: i64) -> Result<MatchMove> {
        if self.tick(at_ms).is_some() {
            bail!("the clock ran out");
        }
        let played = self.play(input, None)?;
        let control = self.config.time_control;
        let color = if played.color == "white" {
            Color::White
        } else {
            Color::Black
        };
        if let (Some(clock), Some(control)) = (self.clock.as_mut(), control) {
            if control.increment_ms > 0 {
                clock.add(color, control.increment_ms);
            }
            clock.last_at = Some(at_ms);
        }
        Ok(played)
    }

    fn play(&mut self, input: &str, _at_ms: Option<i64>) -> Result<MatchMove> {
        if matches!(self.state, MatchState::Finished | MatchState::Aborted) {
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

    fn update_state(&mut self) {
        if self.position.is_checkmate() {
            let score = if self.position.turn() == Color::White {
                "0-1"
            } else {
                "1-0"
            };
            self.result = Some(MatchResult {
                score: score.into(),
                termination: "checkmate".into(),
            });
            self.state = MatchState::Finished;
        } else if self.position.is_stalemate() {
            self.result = Some(MatchResult {
                score: "1/2-1/2".into(),
                termination: "stalemate".into(),
            });
            self.state = MatchState::Finished;
        } else if self.position.is_insufficient_material() {
            self.result = Some(MatchResult {
                score: "1/2-1/2".into(),
                termination: "insufficient material".into(),
            });
            self.state = MatchState::Finished;
        } else if self.position.halfmoves() >= 100 {
            self.result = Some(MatchResult {
                score: "1/2-1/2".into(),
                termination: "fifty-move rule".into(),
            });
            self.state = MatchState::Finished;
        } else if self.moves.len() >= self.config.max_plies as usize {
            self.result = Some(MatchResult {
                score: "1/2-1/2".into(),
                termination: "max plies".into(),
            });
            self.state = MatchState::Finished;
        } else {
            self.state = match self.position.turn() {
                Color::White => MatchState::AwaitingWhite,
                Color::Black => MatchState::AwaitingBlack,
            };
        }
    }

    /// Take back the last move, returning it.
    ///
    /// The position is rebuilt from the move list rather than reversed, so a
    /// takeback cannot leave a half-applied move behind. The clock is untouched:
    /// time already spent is time spent, which is what a casual game wants.
    pub fn takeback(&mut self) -> Option<MatchMove> {
        if matches!(self.state, MatchState::Finished | MatchState::Aborted) {
            return None;
        }
        let mut taken = self.moves.pop()?;
        let replay: Vec<String> = self.moves.iter().map(|mv| mv.uci.clone()).collect();
        let clock = self.clock;
        let mut rebuilt = Match::new(self.config.clone()).ok()?;
        for uci in replay {
            rebuilt.apply(&uci).ok()?;
        }
        self.position = rebuilt.position;
        self.mode = rebuilt.mode;
        self.moves = rebuilt.moves;
        self.state = rebuilt.state;
        self.result = rebuilt.result;
        self.clock = clock;
        taken.comment = None;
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
        if matches!(
            self.state,
            MatchState::Finished | MatchState::Aborted | MatchState::Paused
        ) {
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
        if matches!(self.state, MatchState::Finished | MatchState::Aborted) {
            return false;
        }
        self.result = Some(MatchResult {
            score: "1/2-1/2".into(),
            termination: "agreement".into(),
        });
        self.state = MatchState::Finished;
        true
    }

    pub fn resign(&mut self, color: Color) {
        let score = if color == Color::White { "0-1" } else { "1-0" };
        self.result = Some(MatchResult {
            score: score.into(),
            termination: "resignation".into(),
        });
        self.state = MatchState::Finished;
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
        let mut game = Self::new(snapshot.config)?;
        for mv in &snapshot.moves {
            game.apply(&mv.uci)?;
        }
        // A comment is not part of the position, so replaying the moves cannot
        // restore it; it comes back from the snapshot's move log.
        for mv in &snapshot.moves {
            if let Some(comment) = &mv.comment {
                game.annotate_ply(mv.ply, comment.clone());
            }
        }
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
        out.push_str(&format!("[White \"{white}\"]\n"));
        out.push_str(&format!("[Black \"{black}\"]\n"));
        out.push_str(&format!(
            "[Result \"{}\"]\n",
            self.result
                .as_ref()
                .map(|r| r.score.as_str())
                .unwrap_or("*")
        ));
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
        out.push_str(
            self.result
                .as_ref()
                .map(|r| r.score.as_str())
                .unwrap_or("*"),
        );
        out.push('\n');
        out
    }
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
    fn fools_mate_finishes_and_exports_pgn() {
        let mut game = Match::new(MatchConfig::default()).unwrap();
        for mv in ["e4", "e5", "Qh5", "Nc6", "Bc4", "Nf6", "Qxf7#"] {
            game.apply(mv).unwrap();
        }
        let result = game.result().expect("finished");
        assert_eq!(result.score, "1-0");
        assert_eq!(result.termination, "checkmate");
        assert_eq!(game.state(), &MatchState::Finished);
        assert!(game.pgn().contains("Qxf7#"));
        assert!(game.pgn().contains("[Result \"1-0\"]"));
    }

    #[test]
    fn an_agreed_draw_ends_the_game_once() {
        let mut game = Match::new(MatchConfig::default()).unwrap();
        game.apply("e4").unwrap();
        assert!(game.agree_draw());
        let result = game.result().expect("finished");
        assert_eq!(result.score, "1/2-1/2");
        assert_eq!(result.termination, "agreement");
        assert!(!game.agree_draw(), "a finished game cannot be drawn again");
        assert!(game.pgn().contains("[Result \"1/2-1/2\"]"));
    }

    #[test]
    fn illegal_move_is_refused() {
        let mut game = Match::new(MatchConfig::default()).unwrap();
        assert!(game.apply("e5").is_err());
        assert!(game.moves().is_empty());
    }

    #[test]
    fn snapshot_replays_to_the_same_position() {
        let mut game = Match::new(MatchConfig::default()).unwrap();
        for mv in ["e4", "e5", "Nf3", "Nc6"] {
            game.apply(mv).unwrap();
        }
        let replay = Match::from_snapshot(game.snapshot()).unwrap();
        assert_eq!(game.fen(), replay.fen());
        assert_eq!(game.moves(), replay.moves());
    }
}
