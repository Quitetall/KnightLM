//! The JSON shapes between the RustyBrickChess server and its frontend.
//!
//! The server answers with these types and the frontend reads into them, so a
//! field cannot change on one side only. The crate depends on serde alone and
//! builds for wasm32 as well as natively: nothing here may pull in storage,
//! networking or an async runtime.

mod ai;
mod analysis;
mod boards;
mod dock;
mod games;
mod play;
mod runtime;
mod settings;
mod studies;
mod training;

pub use ai::{AiMatch, AiSession, AiTurn, ApprovalQueue, ApprovalRequest, ApprovalStatus, Origin};
pub use analysis::{
    AnalyzeBody, AnalyzeReply, EngineAnalysis, EngineLine, Engines, GameOver, TablebaseReply,
};
pub use boards::{Board, Workspace};
pub use dock::{Arrow, Circle, ClientAction, DEFAULT_COLOR, DockReply};
pub use games::{
    Annotation, Collection, Continuation, DatabaseInfo, EvalRow, EventRow, Explorer, Game,
    PlayerRow, Profile, QueryResponse, Stats,
};
pub use play::{
    ClockState, ENGINE_ELO_MAX, ENGINE_ELO_MIN, LAMU_KNIGHTLM_MODEL, LAMU_PROVIDER, MatchConfig,
    MatchMove, MatchResult, MatchState, MatchView, Outcome, Player, STANDARD_RULESET, Side,
    TEST_BOT_MODEL, TEST_BOT_PROVIDER, TimeControl, WatchSettings,
};
pub use runtime::{BaseModel, Code, Phase, PythonInfo, RuntimeMode, RuntimeStatus};
pub use settings::{EngineEntry, Settings, SettingsInput, UI_LOOKS};
pub use studies::{Chapter, Study, StudyProgress, StudyVersion};
pub use training::{Puzzle, PuzzleAttempt, Repertoire, RepertoireCard, ThemeCount};
