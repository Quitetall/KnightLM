//! The JSON shapes between the RustyBrickChess server and its frontend.
//!
//! The server answers with these types and the frontend reads into them, so a
//! field cannot change on one side only. The crate depends on serde alone and
//! builds for wasm32 as well as natively: nothing here may pull in storage,
//! networking or an async runtime.

mod ai;
mod analysis;
mod boards;
mod games;
mod runtime;
mod settings;
mod studies;
mod training;

pub use ai::{AiMatch, AiSession, AiTurn};
pub use analysis::{AnalyzeBody, AnalyzeReply, EngineAnalysis, EngineLine, Engines, GameOver};
pub use boards::{Board, Workspace};
pub use games::{
    Annotation, Collection, Continuation, EvalRow, EventRow, Explorer, Game, PlayerRow,
    QueryResponse, Stats,
};
pub use runtime::{BaseModel, Code, Phase, PythonInfo, RuntimeMode, RuntimeStatus};
pub use settings::{EngineEntry, Settings, SettingsInput, UI_LOOKS};
pub use studies::{Chapter, Study, StudyProgress, StudyVersion};
pub use training::{Puzzle, PuzzleAttempt, Repertoire, RepertoireCard};
