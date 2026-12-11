//! One way to build a [`ToolResult`].
//!
//! Every host — board writes, read tools, and the server's own adapters — builds
//! results here, so a tool card renders the same fields whatever produced it:
//! a stem, a code from [`crate::protocol::result_code`], a short summary and,
//! when the tool wrote something, the new revision.

use rbc_db::Refusal;
use serde_json::Value;

use crate::protocol::{ErrorInfo, ToolCall, ToolResult, result_code};

/// A call that did what was asked.
pub fn ok(call: &ToolCall, summary: impl Into<String>, data: Value) -> ToolResult {
    ToolResult {
        call_id: call.id.clone(),
        tool: call.name.clone(),
        ok: true,
        code: result_code::APPLIED.to_string(),
        summary: summary.into(),
        data: (!data.is_null()).then_some(data),
        revision: None,
        audit_id: None,
        error: None,
    }
}

/// A call on one board: `ok`, carrying the revision it read or wrote.
pub fn applied(
    call: &ToolCall,
    revision: u64,
    summary: impl Into<String>,
    data: Value,
) -> ToolResult {
    let mut result = ok(call, summary, data);
    result.revision = Some(revision);
    result
}

/// A call that refused, for a reason the model can read and act on.
pub fn refused(call: &ToolCall, code: &str, summary: impl Into<String>) -> ToolResult {
    refused_with(call, code, summary, Value::Null)
}

/// A refusal that carries data, for example the revision that caused a
/// conflict.
pub fn refused_with(
    call: &ToolCall,
    code: &str,
    summary: impl Into<String>,
    data: Value,
) -> ToolResult {
    ToolResult {
        call_id: call.id.clone(),
        tool: call.name.clone(),
        ok: false,
        code: code.to_string(),
        summary: summary.into(),
        data: (!data.is_null()).then_some(data),
        revision: None,
        audit_id: None,
        error: None,
    }
}

/// A repository error: the caller's to fix when the database turned the request
/// down, an internal failure otherwise.
pub fn failed(call: &ToolCall, what: &str, error: anyhow::Error) -> ToolResult {
    let code = match error.downcast_ref::<Refusal>() {
        Some(Refusal::Invalid(_)) => result_code::INVALID_ARGUMENTS,
        Some(Refusal::NotFound(_)) => result_code::NOT_FOUND,
        Some(Refusal::Conflict(_)) => result_code::CONFLICT,
        None => result_code::INTERNAL,
    };
    refused(call, code, format!("could not {what}: {error}"))
}

/// A write that needs a person, whose request could not be recorded.
pub fn not_queued(call: &ToolCall) -> ToolResult {
    refused(
        call,
        result_code::INTERNAL,
        format!(
            "{} needs approval, but the request could not be queued; it did not run",
            call.name
        ),
    )
}

/// A failure the tool could not describe any other way.
pub fn internal(call: &ToolCall, error: ErrorInfo) -> ToolResult {
    refused_with(call, &error.code, error.message.clone(), Value::Null).with_error(error)
}

/// A service this build cannot reach, with what would make it available.
pub fn unavailable(call: &ToolCall, what: &str) -> ToolResult {
    refused(
        call,
        result_code::UNAVAILABLE,
        format!("{what} is not configured on this server"),
    )
}

impl ToolResult {
    /// Attach the detail a failure carries into the transcript.
    fn with_error(mut self, error: ErrorInfo) -> Self {
        self.error = Some(error);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;

    #[test]
    fn a_repository_refusal_is_the_callers_to_fix_and_anything_else_is_not() {
        let call = ToolCall::new("c1", "add_chapter", Value::Null);
        let code = |error: anyhow::Error| failed(&call, "add the chapter", error).code;
        let refusal = |refusal: Refusal| Err::<(), _>(refusal).context("chapter 2").unwrap_err();
        assert_eq!(
            code(refusal(Refusal::Invalid("no".into()))),
            result_code::INVALID_ARGUMENTS
        );
        assert_eq!(
            code(refusal(Refusal::NotFound("no".into()))),
            result_code::NOT_FOUND
        );
        assert_eq!(
            code(refusal(Refusal::Conflict("no".into()))),
            result_code::CONFLICT
        );
        assert_eq!(
            code(anyhow::anyhow!("disk I/O error")),
            result_code::INTERNAL
        );
    }
}
