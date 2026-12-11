//! A model that answers from a script and records what it was asked.
#![allow(dead_code)] // each test file uses its own part of this

use std::collections::VecDeque;
use std::sync::Mutex;

use rbc_ai::protocol::{ErrorInfo, StopReason, ToolCall};
use rbc_ai::provider::{
    Cancellation, CompletionRequest, CompletionResponse, Provider, ProviderEvent, error_code,
};

pub enum Step {
    /// Stream the content, then answer.
    Reply(CompletionResponse),
    Fail(ErrorInfo),
    /// Stream this text, then fail as a timeout would.
    CutOff(String),
}

/// A plain text answer.
pub fn reply(content: &str) -> CompletionResponse {
    CompletionResponse {
        content: content.into(),
        reasoning: None,
        tool_calls: Vec::new(),
        usage: Default::default(),
        stop_reason: StopReason::EndTurn,
        provider_request_id: None,
        knightlm: None,
    }
}

/// An answer that asks for these tools and says nothing else.
pub fn tool_reply(tool_calls: Vec<ToolCall>) -> CompletionResponse {
    CompletionResponse {
        tool_calls,
        stop_reason: StopReason::ToolCalls,
        ..reply("")
    }
}

pub fn failure(code: &str, message: &str, retryable: bool) -> ErrorInfo {
    ErrorInfo {
        code: code.into(),
        message: message.into(),
        retryable,
        provider_code: None,
    }
}

pub struct Scripted {
    steps: Mutex<VecDeque<Step>>,
    seen: Mutex<Vec<CompletionRequest>>,
}

impl Scripted {
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn says(texts: &[&str]) -> Self {
        Self::new(texts.iter().map(|text| Step::Reply(reply(text))).collect())
    }

    /// One `(content, reasoning)` answer per request.
    pub fn explains(answers: &[(&str, &str)]) -> Self {
        Self::new(
            answers
                .iter()
                .map(|(content, reasoning)| {
                    Step::Reply(CompletionResponse {
                        reasoning: Some((*reasoning).into()),
                        ..reply(content)
                    })
                })
                .collect(),
        )
    }

    pub fn requests(&self) -> Vec<CompletionRequest> {
        self.seen.lock().unwrap().clone()
    }
}

impl Provider for Scripted {
    fn complete(
        &self,
        request: &CompletionRequest,
        _cancel: &Cancellation,
        on_event: &mut dyn FnMut(ProviderEvent),
    ) -> Result<CompletionResponse, ErrorInfo> {
        self.seen.lock().unwrap().push(request.clone());
        let step = self.steps.lock().unwrap().pop_front();
        match step.expect("the model was asked for more replies than scripted") {
            Step::Reply(response) => {
                if !response.content.is_empty() {
                    on_event(ProviderEvent::ContentDelta(response.content.clone()));
                }
                Ok(response)
            }
            Step::Fail(error) => Err(error),
            Step::CutOff(text) => {
                on_event(ProviderEvent::ContentDelta(text));
                Err(failure(error_code::TIMEOUT, "too slow", true))
            }
        }
    }
}
