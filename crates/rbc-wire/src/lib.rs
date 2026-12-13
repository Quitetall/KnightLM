//! The JSON shapes between the RustyBrickChess server and its frontend.
//!
//! The server answers with these types and the frontend reads into them, so a
//! field cannot change on one side only. The crate depends on serde alone and
//! builds for wasm32 as well as natively: nothing here may pull in storage,
//! networking or an async runtime.
//!
//! The `...Query` types are query strings: the frontend encodes them with
//! serde_urlencoded and axum's `Query` decodes them with it. That format has
//! no nesting, so their fields are strings, numbers, bools and `Option`s of
//! them; a `None` is left out of the string.

mod accounts;
mod ai;
mod analysis;
mod assets;
mod boards;
mod compare;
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
    AiEvent, AiEventPayload, AiMatch, AiSession, AiSessionsQuery, AiTurn, AiTurnReplayed,
    AiTurnSent, ApprovalQueue, ApprovalRequest, ApprovalResolved, ApprovalStatus, AuditEntry,
    AuditQuery, Cancelled, CompileContext, ContextQuery, CreateAiSession, ErrorInfo, Origin,
    PermissionScope, RenameAiSession, SendAiTurn, SessionMode, SetAiBudget, SetAiTarget,
    SetPermissions, SteerAiTurn, StopReason, ToolResult, Usage,
};
pub use ai::{McpConfig, McpScopes, McpToken};
pub use analysis::{
    AnalyzeBody, AnalyzeReply, CloudQuery, ConsoleCommand, ConsoleOutput, ConsoleStart,
    ConsoleStarted, EngineAnalysis, EngineInfo, EngineLine, EngineOptionInfo, EngineTest, Engines,
    GameOver, TablebaseReply,
};
pub use assets::{PieceSet, PieceSetUpload, Recognition, SoundUpload, VisionImage, VisionStatus};
pub use boards::{
    Board, BoardRevision, CopyBoard, CopyRevision, CreateBoard, CreateWorkspace, RenameWorkspace,
    ReparentBoard, UpdateBoard, Workspace, WorkspaceListQuery,
};
pub use compare::{
    BoardDiff, Change, ChapterDiff, CompareMarkdown, CompareQuery, CompareScope, DiffReport,
    FieldChange, LuaDiff, ProgressDiff, ScopeState, StudySummary, TextDiff,
};
pub use context::{ContextDiff, ContextSection, ContextSummary, SectionChange};
pub use dock::{Arrow, Circle, ClientAction, DEFAULT_COLOR, DockChat, DockReply};
pub use games::{
    AddTreeMove, Annotation, Collection, Continuation, DatabaseInfo, EvalRow, EventRow, Explorer,
    Game, GameQuery, GameTags, GamesImported, Named, NewAnnotation, OnlineImport, OnlineImported,
    OpeningQuery, PgnText, PlayerRow, PositionQuery, Profile, ProfileQuery, QueryResponse, Stats,
    TreeMoveAdded, TreePath, TruncateMoves,
};
pub use play::{
    CHESS960_RULESET, ChatEntry, ClockState, CoachTools, CreateMatch, ENGINE_ELO_MAX,
    ENGINE_ELO_MIN, KnightLmVote, LAMU_KNIGHTLM_MODEL, LAMU_PROVIDER, MODEL_CALL_BUSY,
    MODEL_CALL_STOPPED, Mark, MarkColor, MatchChat, MatchChatReply, MatchConfig, MatchMove,
    MatchResult, MatchState, MatchView, ModelMoveOptions, ModelMoveReply, ModelSeats, Outcome,
    PlayMove, Player, Resign, RolledChat, STANDARD_RULESET, SeatRef, Side, TEST_BOT_MODEL,
    TEST_BOT_PROVIDER, TakenBack, TimeControl, UiEffect, WatchPaused, WatchReset, WatchRun,
    WatchSettings, WatchStep, WatchStepped,
};
pub use providers::EditProvider;
pub use providers::{
    LamuAction, LamuModel, LocalEndpoint, LocalScan, ModelCard, NewProvider, ProbeFailure,
    Provider, ProviderList, ProviderTest,
};
pub use review::{AnalyzedMove, GameReport, LabelCounts, MoveLabel, ReportQuery, ReportReply};
pub use runtime::{BaseModel, Code, Phase, PythonInfo, RuntimeMode, RuntimeStatus};
pub use settings::{
    EngineEntry, SaveSession, SessionNotice, SessionQuery, Settings, SettingsInput, StoredSession,
    UI_LOOKS,
};
pub use studies::{
    BranchStudy, Chapter, CreateChapter, CreateStudy, DEFAULT_READER, ImportStudyPgn, LockStudy,
    NewChapterBoard, PlyAnnotation, PlyShape, PracticeRun, PrimaryBoard, ProgressQuery,
    PublishStudy, ReorderChapters, SetProgress, Study, StudyImported, StudyProgress, StudyVersion,
    StudyVersionSummary, UpdateChapter, UpdateStudy,
};
pub use tournaments::{
    CreateTournament, LeaderboardRow, ModelMetrics, ScheduledTournament, StandingRow, StartedGame,
    TokenCap, TournamentBudget, TournamentDetail, TournamentEntrant, TournamentGame,
    TournamentMatch, TournamentRound, TournamentRow, TournamentSchedule, TournamentStep,
};
pub use training::{
    AttemptsQuery, CardReview, Imported, NewRepertoire, Puzzle, PuzzleAttempt, PuzzleCsv,
    PuzzleQuery, PuzzleRated, PuzzleTry, Repertoire, RepertoireCard, ThemeCount,
};
pub use you::{You, YouQuery, YourGame, YourMistake, YourOpening};
