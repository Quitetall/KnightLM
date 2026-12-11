//! Protocol DTOs shared by the server, the frontend and MCP adapters.
//!
//! These types are deliberately storage- and transport-agnostic. Identifiers are
//! opaque strings (the host stores UUIDs) and timestamps are Unix milliseconds.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use rbc_wire::{
    AiEvent, AiEventPayload, ApprovalRequest, ApprovalStatus, ErrorInfo, SessionMode, StopReason,
    ToolResult, Usage,
};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Origin;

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
