//! Assistant sessions, their turns, the approvals they wait on, and matches
//! against or between AI players.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ContextDiff, ContextSection, ContextSummary, MatchConfig, Player};

/// The interaction mode of an assistant session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    /// Free-form analysis and authoring. Writes go through the approval policy.
    #[default]
    Chat,
    /// The assistant plays one side of a game.
    Play,
    /// The assistant drives both sides while the user observes.
    Watch,
}

impl SessionMode {
    /// Stable wire/database spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Play => "play",
            Self::Watch => "watch",
        }
    }

    /// The mode a stored spelling names, if this build knows it.
    pub fn parse(spelling: &str) -> Option<Self> {
        [Self::Chat, Self::Play, Self::Watch]
            .into_iter()
            .find(|mode| mode.as_str() == spelling)
    }
}

impl std::fmt::Display for SessionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Auto-approve class. Scopes are independent: granting one never grants another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionScope {
    /// In-game board content: moves, shapes, annotations and notes.
    BoardWrite,
    /// Study structure and study prose.
    StudyContent,
    /// Deletes, imports and other irreversible operations. There is intentionally
    /// no built-in tool in this class in R1, but the policy supports it.
    Destructive,
}

impl PermissionScope {
    /// Stable wire/database spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BoardWrite => "board-write",
            Self::StudyContent => "study-content",
            Self::Destructive => "destructive",
        }
    }

    /// The scope a spelling names, if there is one.
    pub fn parse(spelling: &str) -> Option<Self> {
        [Self::BoardWrite, Self::StudyContent, Self::Destructive]
            .into_iter()
            .find(|scope| scope.as_str() == spelling)
    }
}

impl std::fmt::Display for PermissionScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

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

/// A stored match as the match list answers it. The seats and the config it
/// was created from are strings of JSON, as their columns hold them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiMatch {
    pub id: String,
    pub session_id: Option<String>,
    #[serde(rename = "white_json", with = "json_text")]
    pub white: Option<Player>,
    #[serde(rename = "black_json", with = "json_text")]
    pub black: Option<Player>,
    #[serde(rename = "config_json", with = "json_text")]
    pub config: Option<MatchConfig>,
    pub state_json: String,
    pub pgn: String,
    pub result_json: Option<String>,
    pub termination: Option<String>,
    pub created: i64,
    pub ended: Option<i64>,
}

/// A value carried as a string of JSON. One its type cannot read (a row
/// written before the type, or by hand) is `None`, so one odd row cannot
/// fail the list it is in.
mod json_text {
    use serde::de::DeserializeOwned;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::Error};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let text = serde_json::to_string(value).map_err(S::Error::custom)?;
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(serde_json::from_str(&text).ok())
    }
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

/// `POST /api/ai/approvals/{id}/approve` and `/deny`: the request as resolved
/// and, when it was approved, what the write it allowed did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalResolved {
    pub approval: ApprovalRequest,
    /// Null for a denial, or for a request with no call to replay.
    pub result: Option<ToolResult>,
}

/// The canonical outcome of a tool invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// The id of the tool call this result answers.
    pub call_id: String,
    /// The tool name, repeated for observable transcripts.
    pub tool: String,
    /// Whether the tool did what was asked.
    pub ok: bool,
    /// Stable result code, from `rbc_ai::protocol::result_code`.
    pub code: String,
    /// Short summary shown in a tool card.
    pub summary: String,
    /// Structured payload; shape depends on the tool.
    #[serde(default)]
    pub data: Option<Value>,
    /// The new board/study revision when the call wrote content.
    #[serde(default)]
    pub revision: Option<u64>,
    /// Audit row id when the call was recorded.
    #[serde(default)]
    pub audit_id: Option<String>,
    /// Failure details when `ok` is false.
    #[serde(default)]
    pub error: Option<ErrorInfo>,
}

/// A normalized error, suitable for both provider and tool failures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorInfo {
    /// Stable machine-readable code, for example `provider_timeout`.
    pub code: String,
    /// Human-readable message. Secrets must already be redacted.
    pub message: String,
    /// Whether retrying the same operation may succeed.
    #[serde(default)]
    pub retryable: bool,
    /// Optional provider-specific error code.
    #[serde(default)]
    pub provider_code: Option<String>,
}

/// Token and latency accounting for one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Usage {
    #[serde(default)]
    pub tokens_in: u32,
    #[serde(default)]
    pub tokens_out: u32,
    #[serde(default)]
    pub latency_ms: u64,
}

/// Why a turn stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolCalls,
    MaxTokens,
    Cancelled,
    Error,
}

/// A normalized, replayable streaming event payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AiEventPayload {
    TurnStarted {
        turn_id: String,
        seq: u64,
    },
    ContextReady {
        sha256: String,
        tokens: u32,
        spec_version: String,
    },
    ReasoningDelta {
        text: String,
    },
    ContentDelta {
        text: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        id: String,
        ok: bool,
        code: String,
        summary: String,
    },
    BoardAction {
        board_id: String,
        revision: u64,
        action: String,
    },
    ApprovalRequired {
        approval_id: String,
        changeset_summary: String,
    },
    /// A message the person sent while the turn ran, given to the model
    /// before its next round.
    Steered {
        text: String,
    },
    Usage {
        #[serde(flatten)]
        usage: Usage,
    },
    TurnDone {
        turn_id: String,
        stop_reason: StopReason,
    },
    Error {
        #[serde(flatten)]
        error: ErrorInfo,
    },
}

/// An event on an assistant session's stream, `GET /api/ai/sessions/{id}/stream`.
///
/// `event_id` increases monotonically per stream; clients reconnect with the
/// last id they saw. The payload is flattened so the wire shape is
/// `{"event_id":1,"type":"content_delta","text":"..."}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiEvent {
    pub event_id: u64,
    #[serde(flatten)]
    pub payload: AiEventPayload,
}

impl AiEvent {
    /// Build an event with the next stream id.
    pub fn new(event_id: u64, payload: AiEventPayload) -> Self {
        Self { event_id, payload }
    }
}

/// `POST /api/ai/sessions`. Its scopes are granted through `PUT /permissions`
/// and its board through `POST /target`, where they are checked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAiSession {
    pub title: String,
    #[serde(default)]
    pub mode: SessionMode,
}

/// `GET /api/ai/sessions?archived=true` lists the archived sessions instead
/// of the open ones.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiSessionsQuery {
    #[serde(default)]
    pub archived: bool,
}

/// `GET /api/ai/audit?limit=`: the newest rows of the audit log.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}

/// One row of the audit log: who did what, to which target. An approval's
/// row names its tool and origin in `detail`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: String,
    /// Unix seconds.
    pub at: i64,
    pub actor: String,
    pub action: String,
    pub target_kind: String,
    pub target_id: String,
    pub detail: serde_json::Value,
}

/// `POST /api/ai/sessions/{id}/rename`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameAiSession {
    pub title: String,
}

/// `POST /api/ai/sessions/{id}/target`: the board the session works on, or none.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetAiTarget {
    pub board_id: Option<String>,
}

/// `PUT /api/ai/sessions/{id}/budget`: the most tokens the session may spend,
/// or null for no ceiling of its own.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetAiBudget {
    pub tokens: Option<i64>,
}

/// `POST /api/ai/sessions/{id}/send`: one message of a session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendAiTurn {
    pub message: String,
    pub fen: Option<String>,
    pub depth: Option<u32>,
    /// Sampling temperature for this turn. Absent means the session's default.
    pub temperature: Option<f32>,
    /// Model id for this turn. Absent means the session's configured model.
    pub model: Option<String>,
    /// `provider:<id>` to answer with a provider registered in Settings, and
    /// then `model` names one of its models. Absent means the Model URL, or
    /// LAMU for the KnightLM model.
    #[serde(default)]
    pub provider: Option<String>,
}

/// `POST /api/ai/sessions/{id}/steer`: a message for the turn running now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteerAiTurn {
    pub message: String,
}

/// The answer to a [`SendAiTurn`]: the question and the answer as stored, and
/// either the reply with the context it was sent with or why there is none.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTurnSent {
    pub user_turn: AiTurn,
    /// When the model failed, this turn carries the error.
    pub assistant_turn: AiTurn,
    /// Messages sent while the turn ran that the model read, as stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steered: Vec<AiTurn>,
    /// Messages sent while the turn ran that it ended before reading. Nothing
    /// stored them; the client sends them on as the next message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    /// Messages a stopped or failed turn never read. Nothing stored them; the
    /// client gives them back to the person rather than asking again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The tools the turn ran, by name.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextSummary>,
    /// Why there is no reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `GET /api/ai/sessions/{id}/context` and `/replay/{seq}`: the position on
/// screen, which a context is built for when its conversation has no board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextQuery {
    pub fen: Option<String>,
}

/// `GET /api/ai/sessions/{id}/replay/{seq}`: a stored turn's context rebuilt
/// for a position, and how it differs from the one the turn was sent with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiTurnReplayed {
    pub seq: i64,
    pub stored_sha256: String,
    /// `spec_id@spec_version` of the stored context.
    pub stored_spec: String,
    pub diff: ContextDiff,
    pub rebuilt_sha256: String,
    pub rebuilt_spec: String,
    /// Whether the rebuilt context hashes the same as the stored one.
    #[serde(rename = "match")]
    pub matches: bool,
    /// The rebuilt context's size and sections.
    pub tokens: u32,
    pub sections: Vec<ContextSection>,
}

/// `POST /api/ai/context/compile`: the context a message would be sent with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileContext {
    pub fen: Option<String>,
    #[serde(default)]
    pub history: Vec<String>,
    /// Absent or null is chat.
    pub mode: Option<SessionMode>,
    pub side: Option<crate::Side>,
    pub variant: Option<String>,
    pub preset: Option<String>,
    pub token_budget: Option<u32>,
}

/// `PUT /api/ai/sessions/{id}/permissions`: the scopes an in-app session may
/// take without asking. MCP's grants are the app-wide `mcp_auto_approve`
/// setting, not a session's.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SetPermissions {
    #[serde(default)]
    pub in_app: Vec<PermissionScope>,
}

/// `GET /api/mcp/config`: what an MCP client needs to connect, and the scopes
/// MCP may take without asking.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct McpConfig {
    /// The Streamable HTTP endpoint, at the address this request arrived on.
    pub http: String,
    /// The stdio command, with the database it must open. None in the desktop
    /// app, which ships no server binary to run it.
    pub stdio: Option<String>,
    pub token: String,
    pub protocol: String,
    pub max_message_bytes: usize,
    pub requests_per_minute: u32,
    pub connections: usize,
    #[serde(default)]
    pub auto_approve: Vec<PermissionScope>,
}

/// `PUT /api/mcp/scopes`: every scope MCP may take without asking. A name
/// that is not a scope is refused, not stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct McpScopes {
    pub scopes: Vec<String>,
}

/// `POST /api/mcp/rotate`: the new token; the old one stops working at once.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct McpToken {
    pub token: String,
}

/// `POST /api/ai/sessions/{id}/cancel`: whether a running turn was stopped.
/// Cancelling a session with nothing running is a no-op, not an error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cancelled {
    pub session_id: String,
    pub cancelled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_wire_shape_and_round_trip() {
        let event = AiEvent::new(
            7,
            AiEventPayload::ContentDelta {
                text: "hello".into(),
            },
        );
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["event_id"], 7);
        assert_eq!(value["type"], "content_delta");
        assert_eq!(value["text"], "hello");

        let decoded: AiEvent = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, event);
    }

    #[test]
    fn error_and_usage_events_round_trip() {
        let usage = AiEvent::new(
            1,
            AiEventPayload::Usage {
                usage: Usage {
                    tokens_in: 3,
                    tokens_out: 5,
                    latency_ms: 9,
                },
            },
        );
        let error = AiEvent::new(
            2,
            AiEventPayload::Error {
                error: ErrorInfo {
                    code: "provider_timeout".into(),
                    message: "timed out".into(),
                    retryable: true,
                    provider_code: Some("ETIMEDOUT".into()),
                },
            },
        );
        for event in [usage, error] {
            let value = serde_json::to_value(&event).unwrap();
            assert_eq!(
                value["type"],
                if event.event_id == 1 {
                    "usage"
                } else {
                    "error"
                }
            );
            let encoded = serde_json::to_string(&event).unwrap();
            let decoded: AiEvent = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, event);
        }
        let usage_event = AiEvent::new(
            3,
            AiEventPayload::Usage {
                usage: Usage {
                    tokens_in: 3,
                    tokens_out: 5,
                    latency_ms: 9,
                },
            },
        );
        let value = serde_json::to_value(&usage_event).unwrap();
        assert_eq!(value["tokens_in"], 3);
        assert!(value.get("usage").is_none());
    }

    /// The browser suites read the replay's hashes by name, and the send
    /// answer carries only the half that applies: a reply with its context, or
    /// an error.
    #[test]
    fn assistant_answers_keep_their_keys() {
        let diff = ContextDiff {
            identical: true,
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
        };
        let replayed = serde_json::to_value(AiTurnReplayed {
            seq: 3,
            stored_sha256: "aa".into(),
            stored_spec: "chat-v1@1".into(),
            diff,
            rebuilt_sha256: "aa".into(),
            rebuilt_spec: "chat-v1@1".into(),
            matches: true,
            tokens: 9,
            sections: Vec::new(),
        })
        .unwrap();
        assert_eq!(replayed["match"], true);
        assert_eq!(replayed["stored_sha256"], "aa");
        assert_eq!(replayed["rebuilt_sha256"], "aa");
        assert_eq!(replayed["diff"]["identical"], true);

        let failed = serde_json::to_value(AiTurnSent {
            user_turn: AiTurn::default(),
            assistant_turn: AiTurn::default(),
            steered: Vec::new(),
            unread: Vec::new(),
            unsent: Vec::new(),
            reply: None,
            tools: Vec::new(),
            context: None,
            error: Some("provider down".into()),
        })
        .unwrap();
        let mut keys: Vec<_> = failed.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["assistant_turn", "error", "tools", "user_turn"]);
        let read: AiTurnSent = serde_json::from_value(failed).unwrap();
        assert_eq!(read.error.as_deref(), Some("provider down"));
        assert!(read.reply.is_none() && read.context.is_none());
    }

    /// The match list carries each seat and config as a string of JSON, and a
    /// row whose string the type cannot read still reads, without it.
    #[test]
    fn a_match_row_keeps_its_seats_as_strings_of_json() {
        let row: AiMatch = serde_json::from_value(serde_json::json!({
            "id": "m1",
            "session_id": null,
            "white_json": r#"{"kind":"human","name":"You"}"#,
            "black_json": r#"{"model":"Quartz"}"#,
            "config_json": "{}",
            "state_json": "{}",
            "pgn": "",
            "result_json": null,
            "termination": null,
            "created": 1,
            "ended": null,
        }))
        .unwrap();
        let you = Player::Human { name: "You".into() };
        assert_eq!(row.white, Some(you.clone()));
        assert_eq!((row.black.as_ref(), row.config.as_ref()), (None, None));

        let sent = serde_json::to_value(&row).unwrap();
        assert_eq!(sent["white_json"], r#"{"kind":"human","name":"You"}"#);
        assert_eq!(sent["black_json"], "null");
        let read: AiMatch = serde_json::from_value(sent).unwrap();
        assert_eq!((read.white, read.black), (Some(you), None));
    }
}
