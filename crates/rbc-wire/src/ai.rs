//! Assistant sessions, their turns, and matches against or between AI players.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSession {
    /// Absent means this session has no ceiling of its own.
    #[serde(default)]
    pub token_budget: Option<i64>,
    /// What this session has spent so far.
    #[serde(default)]
    pub tokens_used: i64,
    pub id: String,
    pub title: String,
    pub mode: String,
    pub home_board_id: Option<String>,
    pub target_board_id: Option<String>,
    pub model_json: String,
    pub context_spec_json: String,
    pub permissions_json: String,
    pub created: i64,
    pub updated: i64,
    pub archived: bool,
}

impl AiSession {
    /// Whether this session may take another turn. One with no ceiling always may.
    pub fn has_budget(&self) -> bool {
        self.token_budget
            .is_none_or(|budget| self.tokens_used < budget)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AiTurn {
    pub id: String,
    pub session_id: String,
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub tool_calls_json: String,
    pub tool_results_json: String,
    pub context_json: String,
    pub context_sha256: String,
    pub spec_version: String,
    pub template_version: String,
    pub tool_schema_version: String,
    pub engine_fingerprint: Option<String>,
    pub model_json: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub latency_ms: i64,
    pub error_json: Option<String>,
    pub created: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiMatch {
    pub id: String,
    pub session_id: Option<String>,
    pub white_json: String,
    pub black_json: String,
    pub config_json: String,
    pub state_json: String,
    pub pgn: String,
    pub result_json: Option<String>,
    pub termination: Option<String>,
    pub created: i64,
    pub ended: Option<i64>,
}
