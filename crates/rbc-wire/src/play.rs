//! Matches on the Play page: the seats, the config a match is created from,
//! the match as every match route answers it, and the names the server and
//! the frontend both give the built-in players.
//!
//! The seat, config, move, result and clock types are also what a stored match
//! snapshot holds, so their JSON is stored data as well as wire data.

use serde::{Deserialize, Serialize};

/// The built-in test bot: random legal moves, always available.
pub const TEST_BOT_PROVIDER: &str = "local:rbc-test-bot";
/// The model a test-bot seat names.
pub const TEST_BOT_MODEL: &str = "rbc-test-bot";
/// The seat provider id of the LAMU runtime on this machine.
pub const LAMU_PROVIDER: &str = "local:LAMU";
/// The model id LAMU serves the KnightLM checkpoint under.
pub const LAMU_KNIGHTLM_MODEL: &str = "knightlm-smolvlm-500m";

/// Stockfish's `UCI_Elo` range. An engine seat's strength is kept inside it;
/// other engines that honour the option clamp it themselves.
pub const ENGINE_ELO_MIN: u32 = 1320;
pub const ENGINE_ELO_MAX: u32 = 3190;

/// The only rules a match is played by.
pub const STANDARD_RULESET: &str = "standard-v1";

const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Who sits on one side of a match.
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

/// A side of the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    White,
    Black,
}

impl Side {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Black => "black",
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
/// passes the timestamp. That keeps a match replayable — the same moves at the
/// same timestamps always produce the same result — and keeps tests
/// deterministic.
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
    pub const fn for_side(&self, side: Side) -> bool {
        match side {
            Side::White => self.white_reasoning,
            Side::Black => self.black_reasoning,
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

/// The result of a game, from white's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    White,
    Black,
    Draw,
}

impl Outcome {
    /// White's score.
    pub const fn white_score(self) -> f64 {
        match self {
            Self::White => 1.0,
            Self::Draw => 0.5,
            Self::Black => 0.0,
        }
    }

    /// Black's score.
    pub const fn black_score(self) -> f64 {
        1.0 - self.white_score()
    }

    /// The PGN result token.
    pub const fn pgn(self) -> &'static str {
        match self {
            Self::White => "1-0",
            Self::Black => "0-1",
            Self::Draw => "1/2-1/2",
        }
    }

    /// The outcome a PGN result token names; `None` for `*` and anything else.
    pub fn from_pgn(token: &str) -> Option<Self> {
        [Self::White, Self::Black, Self::Draw]
            .into_iter()
            .find(|outcome| outcome.pgn() == token)
    }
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

/// A match as every match route answers it, bare or under `match`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchView {
    pub id: String,
    /// A tournament's match, which moves only through the tournament.
    pub tournament: bool,
    pub state: MatchState,
    pub white: Player,
    pub black: Player,
    pub fen: String,
    pub turn: Side,
    pub moves: Vec<MatchMove>,
    /// In SAN.
    pub legal_moves: Vec<String>,
    pub result: Option<MatchResult>,
    pub clock: Option<ClockState>,
    pub pgn: String,
}

impl MatchView {
    pub const fn seat(&self, side: Side) -> &Player {
        match side {
            Side::White => &self.white,
            Side::Black => &self.black,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MatchView, Player, Side};
    use serde_json::json;

    #[test]
    fn a_side_is_named_as_the_match_routes_name_it() {
        for side in [Side::White, Side::Black] {
            assert_eq!(serde_json::to_value(side).unwrap(), side.as_str());
        }
    }

    #[test]
    fn a_match_reads_as_the_server_sends_it() {
        let view: MatchView = serde_json::from_value(json!({
            "id": "m1",
            "tournament": false,
            "state": "awaiting_black",
            "white": {"kind": "human", "name": "You"},
            "black": {"kind": "engine", "engine": "", "elo": 1500},
            "fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
            "turn": "black",
            "moves": [{"ply": 1, "color": "white", "san": "e4", "uci": "e2e4",
                       "fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
                       "attempts": 0}],
            "legal_moves": ["e5"],
            "result": null,
            "clock": {"white_ms": 60000, "black_ms": 60000, "last_at": 5},
            "pgn": "1. e4 *",
        }))
        .unwrap();
        assert_eq!(view.moves[0].uci, "e2e4");
        assert!(matches!(
            view.seat(view.turn),
            Player::Engine {
                elo: Some(1500),
                ..
            }
        ));
    }
}
