//! The JSON shapes between the RustyBrickChess server and its frontend.
//!
//! The server answers with these types and the frontend reads into them, so a
//! field cannot change on one side only. The crate depends on serde alone and
//! builds for wasm32 as well as natively: nothing here may pull in storage,
//! networking or an async runtime.

mod accounts;
mod ai;
mod analysis;
mod assets;
mod boards;
mod context;
mod dock;
mod games;
mod play;
mod providers;
mod review;
mod runtime;
mod settings;
mod studies;
mod tournaments;
mod training;
mod you;

pub use accounts::{
    AccountImport, AccountImported, AccountProfile, AccountView, LinkAccount, UnlinkAccount,
};
pub use ai::{
    AiEvent, AiEventPayload, AiMatch, AiSession, AiTurn, AiTurnReplayed, AiTurnSent, ApprovalQueue,
    ApprovalRequest, ApprovalResolved, ApprovalStatus, Cancelled, CompileContext, CreateAiSession,
    ErrorInfo, Origin, PermissionScope, RenameAiSession, SendAiTurn, SessionMode, SetAiTarget,
    SetPermissions, StopReason, ToolResult, Usage,
};
pub use analysis::{
    AnalyzeBody, AnalyzeReply, ConsoleCommand, ConsoleOutput, ConsoleStart, ConsoleStarted,
    EngineAnalysis, EngineInfo, EngineLine, EngineOptionInfo, EngineTest, Engines, GameOver,
    TablebaseReply,
};
pub use assets::{PieceSet, PieceSetUpload, Recognition, SoundUpload, VisionImage, VisionStatus};
pub use boards::{
    Board, CopyBoard, CreateBoard, CreateWorkspace, ReparentBoard, UpdateBoard, Workspace,
};
pub use context::{ContextDiff, ContextSection, ContextSummary, SectionChange};
pub use dock::{Arrow, Circle, ClientAction, DEFAULT_COLOR, DockChat, DockReply};
pub use games::{
    AddTreeMove, Annotation, Collection, Continuation, DatabaseInfo, EvalRow, EventRow, Explorer,
    Game, GameTags, GamesImported, Named, NewAnnotation, OnlineImport, OnlineImported, PgnText,
    PlayerRow, Profile, QueryResponse, Stats, TreeMoveAdded, TreePath, TruncateMoves,
};
pub use play::{
    ChatEntry, ClockState, CoachTools, CreateMatch, ENGINE_ELO_MAX, ENGINE_ELO_MIN, KnightLmVote,
    LAMU_KNIGHTLM_MODEL, LAMU_PROVIDER, Mark, MarkColor, MatchChat, MatchChatReply, MatchConfig,
    MatchMove, MatchResult, MatchState, MatchView, ModelMoveOptions, ModelMoveReply, ModelSeats,
    Outcome, PlayMove, Player, Resign, RolledChat, STANDARD_RULESET, SeatRef, Side, TEST_BOT_MODEL,
    TEST_BOT_PROVIDER, TakenBack, TimeControl, UiEffect, WatchPaused, WatchReset, WatchRun,
    WatchSettings, WatchStep, WatchStepped,
};
pub use providers::{
    LocalEndpoint, LocalScan, ModelCard, NewProvider, ProbeFailure, Provider, ProviderList,
    ProviderTest,
};
pub use review::{AnalyzedMove, GameReport, LabelCounts, MoveLabel, ReportReply};
pub use runtime::{BaseModel, Code, Phase, PythonInfo, RuntimeMode, RuntimeStatus};
pub use settings::{
    EngineEntry, SaveSession, SessionNotice, Settings, SettingsInput, StoredSession, UI_LOOKS,
};
pub use studies::{
    Chapter, CompareMarkdown, CompareScope, CreateChapter, CreateStudy, DEFAULT_READER,
    NewChapterBoard, PrimaryBoard, PublishStudy, ReorderChapters, ScopeState, SetProgress, Study,
    StudyProgress, StudyVersion, UpdateChapter, UpdateStudy,
};
pub use tournaments::{
    CreateTournament, LeaderboardRow, ModelMetrics, ScheduledTournament, StandingRow, StartedGame,
    TournamentDetail, TournamentGame, TournamentRound, TournamentRow, TournamentSchedule,
    TournamentStep,
};
pub use training::{
    CardReview, Imported, NewRepertoire, Puzzle, PuzzleAttempt, PuzzleCsv, PuzzleRated, PuzzleTry,
    Repertoire, RepertoireCard, ThemeCount,
};
pub use you::{You, YourGame, YourMistake, YourOpening};
