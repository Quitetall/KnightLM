//! Seats at a match: the names the server and the frontend both give the
//! built-in players and the bounds of an engine's strength.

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
