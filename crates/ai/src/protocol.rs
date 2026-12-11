//! Protocol DTOs shared by the server, the frontend and MCP adapters.
//!
//! These types are deliberately storage- and transport-agnostic. Identifiers are
//! opaque strings (the host stores UUIDs) and timestamps are Unix milliseconds.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::policy::Origin;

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

/// Who produced a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
    Tool,
    System,
}

impl TurnRole {
    /// Stable wire/database spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
            Self::System => "system",
        }
    }
}

impl std::fmt::Display for TurnRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A provider-qualified model identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    /// Provider id, for example `openai` or `ollama`.
    pub provider: String,
    /// Provider-side model id, for example `gpt-4.1`.
    pub model: String,
    /// Optional human-readable label shown in the UI.
    #[serde(default)]
    pub display_name: Option<String>,
}

impl ModelRef {
    /// Build a reference without a display label.
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            display_name: None,
        }
    }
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

/// A tool invocation proposed by the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Provider call id, echoed by the matching [`ToolResult`].
    pub id: String,
    /// Registered tool name.
    pub name: String,
    /// Arguments as JSON. Validation happens in [`crate::tools`].
    pub arguments: Value,
}

impl ToolCall {
    /// Build a tool call with JSON arguments.
    pub fn new(id: impl Into<String>, name: impl Into<String>, arguments: Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            arguments,
        }
    }
}

/// The canonical outcome of a tool invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// The [`ToolCall::id`] this result answers.
    pub call_id: String,
    /// The tool name, repeated for observable transcripts.
    pub tool: String,
    /// Whether the tool did what was asked.
    pub ok: bool,
    /// Stable result code, see [`result_code`].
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

/// Result codes shared by tools and the event stream.
pub mod result_code {
    pub const APPLIED: &str = "applied";
    pub const APPROVAL_REQUIRED: &str = "approval_required";
    pub const ILLEGAL: &str = "illegal";
    pub const CONFLICT: &str = "conflict";
    pub const COPY_REQUIRED: &str = "copy_required";
    pub const DENIED: &str = "denied";
    pub const NOT_FOUND: &str = "not_found";
    pub const INVALID_ARGUMENTS: &str = "invalid_arguments";
    pub const INTERNAL: &str = "internal";
    /// The tool exists but the service behind it is not configured here.
    pub const UNAVAILABLE: &str = "unavailable";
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

/// An event on an assistant session's stream.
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

    /// `as_str`, `parse` and serde must agree: rows are written with one and
    /// read with another.
    #[test]
    fn spellings_agree_with_serde_and_parse_back() {
        fn check<T>(all: &[T], as_str: fn(T) -> &'static str, parse: fn(&str) -> Option<T>)
        where
            T: Copy + Serialize + PartialEq + std::fmt::Debug,
        {
            for value in all {
                let spelling = as_str(*value);
                assert_eq!(serde_json::to_value(value).unwrap(), spelling);
                assert_eq!(parse(spelling), Some(*value));
            }
            assert_eq!(parse("something new"), None);
        }
        use crate::policy::PermissionScope as Scope;
        use {ApprovalStatus as Status, SessionMode as Mode};
        check(
            &[Mode::Chat, Mode::Play, Mode::Watch],
            Mode::as_str,
            Mode::parse,
        );
        check(
            &[
                Status::Pending,
                Status::Approved,
                Status::Denied,
                Status::Expired,
            ],
            Status::as_str,
            Status::parse,
        );
        check(&[Origin::InApp, Origin::Mcp], Origin::as_str, Origin::parse);
        check(
            &[Scope::BoardWrite, Scope::StudyContent, Scope::Destructive],
            Scope::as_str,
            Scope::parse,
        );
    }

    #[test]
    fn approval_serializes_stably() {
        let approval = ApprovalRequest {
            id: "ap1".into(),
            origin: Origin::InApp,
            session_id: Some("s1".into()),
            target_kind: Some("board".into()),
            target_id: Some("b1".into()),
            action: "play_move".into(),
            tool: "play_move".into(),
            changeset_summary: "play Nf3".into(),
            changeset: None,
            status: ApprovalStatus::Pending,
            created_at: 1,
            resolved_at: None,
            expires_at: Some(900_001),
        };
        let value = serde_json::to_value(&approval).unwrap();
        assert_eq!(value["origin"], "in_app");
        assert_eq!(value["status"], "pending");
    }
}
