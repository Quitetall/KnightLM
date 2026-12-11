//! Assistant domain for RustyBrickChess.
//!
//! The protocol types, the tool registry and the permission policy are shared by
//! the in-app assistant and MCP. Around them sit the model providers, the agent
//! loop, and matches, tournaments and ratings. Network access lives in
//! [`provider`]; everything that touches the database goes through `rbc-db`. The
//! app server is the only consumer.

pub mod agent;
pub mod approval;
pub mod board;
pub mod coach;
pub mod context_diff;
pub mod diff;
pub mod events;
pub mod game;
pub mod glicko;
pub mod mcp;
pub mod model_turn;
pub mod play;
pub mod policy;
pub mod protocol;
pub mod provider;
pub mod ratings;
pub mod reads;
pub mod result;
pub mod store;
pub mod study_bundle;
pub mod tools;
pub mod tournament;
pub mod tournament_store;

/// Protocol/schema revision shared by the in-app assistant and MCP.
pub const PROTOCOL_VERSION: &str = "1";
