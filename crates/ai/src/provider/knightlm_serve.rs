//! The KnightLM move server (`python -m model.serve.server`, `POST /v1/move`).
//!
//! It is not a chat endpoint: it takes the canonical packet and answers one
//! move. This adapter sits behind the same [`Provider`] trait so a match seat
//! can name it. It reads the packet from the request `knightlm_move_request`
//! builds (the user message is a one-line instruction followed by the packet's
//! JSON), asks the server for a `constrained` move and returns the move as the
//! response text. The caller still validates it against the real position.

use std::time::Duration;

use serde_json::{Value, json};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{Connector, DefaultConnector};

use crate::protocol::{ErrorInfo, StopReason, Usage};
use crate::provider::{
    Cancellation, CompletionRequest, CompletionResponse, Provider, ProviderEvent, error,
    error_code, error_for_status, transport_error,
};

/// The seat provider id that selects this adapter.
pub const SERVE_PROVIDER: &str = "local:knightlm-serve";
/// The seat model id for the served checkpoint.
pub const SERVE_MODEL: &str = "knightlm-serve";

#[derive(Debug)]
pub struct KnightLmServeProvider {
    url: String,
    agent_config: ureq::config::Config,
    timeout: Duration,
}

impl KnightLmServeProvider {
    /// `url` is the full move endpoint, for example `http://127.0.0.1:8000/v1/move`.
    pub fn new(url: impl Into<String>, timeout_secs: u64) -> Result<Self, ErrorInfo> {
        let url = url.into();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(error(
                error_code::NOT_CONFIGURED,
                "the KnightLM move endpoint must be an http:// or https:// URL",
                false,
            ));
        }
        let timeout = Duration::from_secs(timeout_secs);
        let agent_config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .build();
        Ok(Self {
            url,
            agent_config,
            timeout,
        })
    }
}

/// The packet JSON in the last user message: everything after its first line.
fn packet_of(request: &CompletionRequest) -> Result<Value, ErrorInfo> {
    let text = request
        .messages
        .iter()
        .rev()
        .find_map(|message| message.content.as_deref())
        .and_then(|content| content.split_once('\n'))
        .map(|(_, rest)| rest)
        .ok_or_else(|| {
            error(
                error_code::BAD_REQUEST,
                "the request carries no packet",
                false,
            )
        })?;
    serde_json::from_str(text.trim()).map_err(|_| {
        error(
            error_code::BAD_REQUEST,
            "the request packet is not JSON",
            false,
        )
    })
}

fn token_count(value: &Value) -> u32 {
    u32::try_from(value.as_u64().unwrap_or(0)).unwrap_or(u32::MAX)
}

impl Provider for KnightLmServeProvider {
    fn complete(
        &self,
        request: &CompletionRequest,
        cancel: &Cancellation,
        _on_event: &mut dyn FnMut(ProviderEvent),
    ) -> Result<CompletionResponse, ErrorInfo> {
        cancel.check()?;
        let packet = packet_of(request)?;
        let version = packet["schema_version"].clone();
        let body = json!({
            "packet": packet,
            "packet_format_version": version,
            "mode": "constrained",
        });
        // The server answers in one piece, so the whole wait is one silence;
        // the cancel transport lets Stop and Pause end it.
        let agent = ureq::Agent::with_parts(
            self.agent_config.clone(),
            DefaultConnector::new().chain(super::cancel_transport::CancelConnector {
                cancel: cancel.clone(),
                idle: self.timeout,
            }),
            DefaultResolver::default(),
        );
        let stopped = |failure| {
            if cancel.is_cancelled() {
                super::cancelled()
            } else {
                transport_error(failure)
            }
        };
        let mut response = agent.post(&self.url).send_json(body).map_err(stopped)?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string();
        if status >= 400 {
            // The status is the error; its body is only a diagnostic.
            return Err(error_for_status(status, &text.unwrap_or_default()));
        }
        let text = text.map_err(stopped)?;
        let value: Value = serde_json::from_str(&text).map_err(|_| {
            error(
                error_code::PROTOCOL,
                "the move server did not answer JSON",
                false,
            )
        })?;
        let mv = value["move"].as_str().ok_or_else(|| {
            error(
                error_code::PROTOCOL,
                "the move server's answer has no `move`",
                false,
            )
        })?;
        Ok(CompletionResponse {
            content: mv.to_owned(),
            reasoning: None,
            tool_calls: Vec::new(),
            usage: Usage {
                tokens_in: token_count(&value["input_tokens"]),
                tokens_out: token_count(&value["output_tokens"]),
                latency_ms: value["latency_ms"].as_f64().unwrap_or(0.0) as u64,
            },
            stop_reason: StopReason::EndTurn,
            provider_request_id: None,
            knightlm: None,
        })
    }
}
