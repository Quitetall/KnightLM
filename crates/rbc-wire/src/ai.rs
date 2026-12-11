//! Assistant sessions, their turns, the approvals they wait on, and matches
//! against or between AI players.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// Where a tool call came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The assistant running inside the RustyBrickChess UI.
    InApp,
    /// An external MCP client.
    Mcp,
}

impl Origin {
    /// Stable wire/database spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InApp => "in_app",
            Self::Mcp => "mcp",
        }
    }

    /// The origin a stored spelling names, if this build knows it.
    pub fn parse(spelling: &str) -> Option<Self> {
        [Self::InApp, Self::Mcp]
            .into_iter()
            .find(|origin| origin.as_str() == spelling)
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle of an approval job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    #[default]
    Pending,
    Approved,
    Denied,
    Expired,
}

impl ApprovalStatus {
    /// Stable wire/database spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }

    /// The status a stored spelling names, if this build knows it.
    pub fn parse(spelling: &str) -> Option<Self> {
        [Self::Pending, Self::Approved, Self::Denied, Self::Expired]
            .into_iter()
            .find(|status| status.as_str() == spelling)
    }
}

/// A request that a person approve a tool's changeset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    /// Whether the request came from the app UI or an MCP connection.
    pub origin: Origin,
    #[serde(default)]
    pub session_id: Option<String>,
    /// The kind of object being changed, for example `board` or `study`.
    #[serde(default)]
    pub target_kind: Option<String>,
    #[serde(default)]
    pub target_id: Option<String>,
    /// The action or tool being approved.
    pub action: String,
    pub tool: String,
    /// One-line description shown in the approval queue.
    pub changeset_summary: String,
    /// Structured diff. Its shape is owned by the approval service.
    #[serde(default)]
    pub changeset: Option<Value>,
    #[serde(default)]
    pub status: ApprovalStatus,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub resolved_at: Option<i64>,
    /// When an untouched request stops being actionable, in Unix milliseconds.
    #[serde(default)]
    pub expires_at: Option<i64>,
}

/// `GET /api/ai/approvals`: everything still actionable, oldest first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalQueue {
    pub pending: Vec<ApprovalRequest>,
}
