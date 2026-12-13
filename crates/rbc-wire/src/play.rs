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
/// The 409 message of a model call that Stop ended. The client knows it, so
/// it can say it in the person's language and treat it as no failure.
pub const MODEL_CALL_STOPPED: &str = "Stopped before the model answered.";
/// The 409 message of a model call asked for while the game waits on another.
pub const MODEL_CALL_BUSY: &str =
    "This game is already waiting for a model. Wait for it, or stop it.";

/// Stockfish's `UCI_Elo` range. An engine seat's strength is kept inside it;
/// other engines that honour the option clamp it themselves.
pub const ENGINE_ELO_MIN: u32 = 1320;
pub const ENGINE_ELO_MAX: u32 = 3190;

/// Standard chess from the start position or a set-up position.
pub const STANDARD_RULESET: &str = "standard-v1";
/// Chess960: castling as Fischer random chess has it. Played by people and
/// engines; a model seat plays standard chess only.
pub const CHESS960_RULESET: &str = "chess960-v1";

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

    pub const fn other(self) -> Self {
        match self {
            Self::White => Self::Black,
            Self::Black => Self::White,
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
    /// Feeds the rating pool. Games with a person are never rated.
    #[serde(default)]
    pub rated: bool,
    /// A game with a person played as a competition: no takebacks, no chat,
    /// and the model's reasoning kept for after the game.
    #[serde(default)]
    pub competitive: bool,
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
            competitive: false,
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
    /// The position stands for the third time: a person may claim a draw.
    #[serde(default)]
    pub can_claim_draw: bool,
    /// Played moves only: takebacks and chat are refused (a rated or a
    /// competitive game).
    #[serde(default)]
    pub competitive: bool,
    #[serde(default = "default_ruleset")]
    pub ruleset: String,
}

impl MatchView {
    pub const fn seat(&self, side: Side) -> &Player {
        match side {
            Side::White => &self.white,
            Side::Black => &self.black,
        }
    }
}

/// Mark colours, the `color` enum of the tool schemas. Green when omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkColor {
    Green,
    Red,
    Blue,
    Yellow,
}

impl MarkColor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Red => "red",
            Self::Blue => "blue",
            Self::Yellow => "yellow",
        }
    }
}

/// One thing the model drew on the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mark {
    Arrow {
        from: String,
        to: String,
        color: MarkColor,
    },
    Square {
        square: String,
        color: MarkColor,
    },
}

/// What the app should do on screen: structured data the frontend draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum UiEffect {
    /// Point at a ply of the real game (0 is the start, n is after n moves).
    ShowPly { ply: usize, fen: String },
    /// A mark was added (or replaced an identical one).
    AddMark { mark: Mark },
    /// Every mark the model drew was removed.
    ClearMarks,
}

/// Evidence for comparing a sampled turn against the pilot's direct reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnightLmVote {
    pub samples: u8,
    pub legal_samples: u8,
    pub winning_votes: u8,
    pub direct_move: String,
}

/// One ply of a watched game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchStep {
    pub mv: MatchMove,
    pub reasoning: Option<String>,
    pub attempts: u32,
    /// Whether the reasoning was written into the PGN as a comment.
    pub annotated: bool,
}

// --- requests and answers of the match routes -------------------------------

/// `POST /api/ai/matches`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateMatch {
    pub config: MatchConfig,
    pub session_id: Option<String>,
}

/// `POST /api/ai/matches/{id}/move`: a person's move, in UCI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayMove {
    pub mv: String,
}

/// `POST /api/ai/matches/{id}/resign`: the side that gives up.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Resign {
    pub color: Side,
}

/// One model seat: which provider, which model name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRef {
    pub provider: String,
    pub model: String,
}

/// Which model holds each seat, and whether chat is on (`/api/model-seats`).
/// Stored in the settings table, so it survives a restart; a match carries its
/// own seats and these are what a new match and a coach turn start from. Play
/// keeps the model you play against in `black`, and White's model when two
/// models play in `white`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSeats {
    #[serde(default)]
    pub white: Option<SeatRef>,
    #[serde(default)]
    pub black: Option<SeatRef>,
    #[serde(default)]
    pub coach: Option<SeatRef>,
    /// Chat on: a coach turn. Off: the competition (play) harness. Unset follows
    /// the match (a casual game chats, a rated one never does).
    #[serde(default)]
    pub chat: Option<bool>,
}

/// One chat message as the client keeps it: `role` is `user` or `assistant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatEntry {
    pub role: String,
    pub text: String,
}

/// The chat about a game as the server rolled it: a summary of what scrolled
/// away and the messages since. The client sends it back with the next turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolledChat {
    pub summary: Option<String>,
    pub recent: Vec<ChatEntry>,
}

/// `POST /api/ai/matches/{id}/model-move`: how the model seat should answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelMoveOptions {
    #[serde(default)]
    pub thinking: bool,
    pub knightlm_samples: Option<u8>,
    pub knightlm_temperature: Option<f32>,
    /// Chat on: a coach turn. Off: the competition (play) harness. Absent uses
    /// the stored seats setting, then the match (casual chats, rated never does).
    #[serde(default)]
    pub chat: Option<bool>,
    /// The model for a coach turn; defaults to the stored coach seat, then the
    /// seat that is playing.
    #[serde(default)]
    pub coach: Option<SeatRef>,
    /// The chat so far: a rolling summary and the messages since.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub history: Vec<ChatEntry>,
}

/// What the coach harness did on a model turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachTools {
    /// The constrained-decoding fallback chose the move.
    pub fallback: bool,
    /// Attempts the gate refused.
    pub rejected: u32,
    /// The coach's remark, once the move is legal and committed.
    pub reply: Option<String>,
    /// The marks on the board when the turn ended.
    pub marks: Vec<Mark>,
    /// UI effects of the coach tools, in call order.
    pub ui: Vec<UiEffect>,
}

/// What `model-move` answers: the match after the model's move and how it came.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMoveReply {
    /// The chat after this turn, when the coach said something.
    pub chat: Option<RolledChat>,
    pub chat_on: bool,
    #[serde(rename = "match")]
    pub view: MatchView,
    #[serde(rename = "move")]
    pub mv: MatchMove,
    pub reasoning: Option<String>,
    pub attempts: u32,
    /// A sampled KnightLM turn's vote.
    pub knightlm_vote: Option<KnightLmVote>,
    /// Absent unless a tools harness answered.
    pub tools: Option<CoachTools>,
}

/// What `takeback` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakenBack {
    #[serde(rename = "match")]
    pub view: MatchView,
    pub taken_back: MatchMove,
}

/// `POST /api/ai/matches/{id}/chat`: a message about the game.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchChat {
    pub message: String,
    /// The coach model for this message; defaults to the stored coach seat, then
    /// the seat that is playing.
    #[serde(default)]
    pub coach: Option<SeatRef>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub history: Vec<ChatEntry>,
}

/// What `chat` answers: the reply, and the chat rolled with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchChatReply {
    pub reply: String,
    pub chat: RolledChat,
}

/// `POST /api/ai/matches/{id}/watch/step`: how many plies to play; one when absent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WatchRun {
    #[serde(default)]
    pub plies: Option<u32>,
}

/// What `watch/step` answers: the match and the plies just played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchStepped {
    #[serde(rename = "match")]
    pub view: MatchView,
    pub steps: Vec<WatchStep>,
}

/// What `watch/pause` and `watch/resume` answer; `resume` also names the state
/// the game went back to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchPaused {
    pub paused: bool,
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<MatchState>,
}

/// What `watch/reset` answers: the new game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchReset {
    #[serde(rename = "match")]
    pub view: MatchView,
}

#[cfg(test)]
mod tests {
    use super::{MatchView, ModelMoveReply, Player, Side, WatchPaused};
    use serde_json::json;

    #[test]
    fn a_side_is_named_as_the_match_routes_name_it() {
        for side in [Side::White, Side::Black] {
            assert_eq!(serde_json::to_value(side).unwrap(), side.as_str());
            assert_ne!(side.other(), side);
            assert_eq!(side.other().other(), side);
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

    #[test]
    fn a_model_turn_reads_as_the_server_sends_it() {
        let reply: ModelMoveReply = serde_json::from_value(json!({
            "chat": {"summary": null, "recent": [{"role": "assistant", "text": "Nf3 develops."}]},
            "chat_on": true,
            "match": {
                "id": "m1", "tournament": false, "state": "awaiting_white",
                "white": {"kind": "human", "name": "You"},
                "black": {"kind": "model", "provider": "local:rbc-test-bot", "model": "rbc-test-bot"},
                "fen": "f", "turn": "white", "moves": [], "legal_moves": [],
                "result": null, "clock": null, "pgn": "*",
            },
            "move": {"ply": 2, "color": "black", "san": "Nf6", "uci": "g8f6", "fen": "f", "attempts": 1},
            "reasoning": null,
            "attempts": 1,
            "knightlm_vote": {"samples": 5, "legal_samples": 4, "winning_votes": 3, "direct_move": "g8f6"},
            "tools": {
                "fallback": false, "rejected": 0, "reply": "Nf3 develops.",
                "marks": [{"kind": "arrow", "from": "g1", "to": "f3", "color": "green"}],
                "ui": [{"effect": "show_ply", "ply": 1, "fen": "f"}, {"effect": "clear_marks"}],
            },
        }))
        .unwrap();
        assert_eq!(reply.view.id, "m1");
        assert_eq!(reply.mv.uci, "g8f6");
        assert_eq!(reply.knightlm_vote.unwrap().winning_votes, 3);
        assert_eq!(reply.tools.unwrap().marks.len(), 1);
    }

    #[test]
    fn a_pause_answer_names_no_state() {
        let paused = WatchPaused {
            paused: true,
            changed: true,
            state: None,
        };
        assert_eq!(
            serde_json::to_value(paused).unwrap(),
            json!({"paused": true, "changed": true})
        );
    }
}
