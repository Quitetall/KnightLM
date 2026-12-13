//! Conformance tests against a real HTTP server.
//!
//! These drive [`OpenAiProvider`] over a loopback socket rather than a fake
//! transport, so chunked transfer encoding, streaming reads, headers and
//! status handling are all exercised as they are in production.

mod common;

use std::thread;
use std::time::Duration;

use common::{MockServer, Reply};
use rbc_ai::protocol::{StopReason, Usage};
use rbc_ai::provider::{
    Cancellation, ChatMessage, CompletionRequest, KnightLmServeProvider, OpenAiProvider, Provider,
    ProviderConfig, ProviderEvent, RetryPolicy, ToolDefinition, error_code,
};

/// A chunk carrying visible text.
fn delta(text: &str) -> String {
    format!(
        r#"{{"id":"chatcmpl-1","choices":[{{"index":0,"delta":{{"content":{}}}}}]}}"#,
        serde_json::json!(text)
    )
}

// --- provider fixture ------------------------------------------------------

fn provider(mock: &MockServer, retry: RetryPolicy) -> OpenAiProvider {
    let config = ProviderConfig::openai_compatible(mock.url(), "mock", "knightlm-test")
        .with_api_key("sk-test-secret")
        .with_retry(retry);
    OpenAiProvider::new(config).expect("provider configuration")
}

fn short_retry() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(5),
    }
}

/// Allows 350 ms of silence, and three seconds in all.
fn impatient(mock: &MockServer) -> OpenAiProvider {
    let config = ProviderConfig::openai_compatible(mock.url(), "mock", "m")
        .with_retry(RetryPolicy::none())
        .with_timeouts(
            Duration::from_secs(1),
            Duration::from_millis(350),
            Duration::from_secs(3),
        );
    OpenAiProvider::new(config).expect("provider configuration")
}

/// Accepts a response of at most 1024 bytes.
fn capped(mock: &MockServer) -> OpenAiProvider {
    let mut config =
        ProviderConfig::openai_compatible(mock.url(), "mock", "m").with_retry(RetryPolicy::none());
    config.max_response_bytes = 1024;
    OpenAiProvider::new(config).expect("provider configuration")
}

fn ask(tools: Vec<ToolDefinition>) -> CompletionRequest {
    CompletionRequest::new("knightlm-test", vec![ChatMessage::user("analyze this")])
        .with_tools(tools)
}

/// Run a request, collecting both the deltas and the assembled answer.
fn run(
    provider: &OpenAiProvider,
    request: &CompletionRequest,
    cancel: &Cancellation,
) -> (
    Result<rbc_ai::provider::CompletionResponse, rbc_ai::protocol::ErrorInfo>,
    Vec<ProviderEvent>,
) {
    let mut events = Vec::new();
    let result = provider.complete(request, cancel, &mut |event| events.push(event));
    (result, events)
}

// --- streaming -------------------------------------------------------------

#[test]
fn provider_streams_content_in_order_and_reports_usage() {
    let mock = MockServer::start(vec![Reply::Sse(vec![
        delta("The position "),
        delta("is equal."),
        r#"{"id":"chatcmpl-1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#
            .to_string(),
        r#"{"id":"chatcmpl-1","choices":[],"usage":{"prompt_tokens":24,"completion_tokens":7}}"#
            .to_string(),
    ])]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("streamed response");
    assert_eq!(response.content, "The position is equal.");
    assert_eq!(response.stop_reason, StopReason::EndTurn);
    assert_eq!(response.usage.tokens_in, 24);
    assert_eq!(response.usage.tokens_out, 7);
    assert_eq!(response.provider_request_id.as_deref(), Some("chatcmpl-1"));

    let texts: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::ContentDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, vec!["The position ", "is equal."]);
    assert!(matches!(
        events.last(),
        Some(ProviderEvent::Usage(Usage { tokens_in: 24, .. }))
    ));
    assert_eq!(mock.count(), 1);
}

#[test]
fn provider_hands_back_the_knightlm_extension_and_sends_one() {
    let body = r#"{"id":"chatcmpl-2","choices":[{"index":0,"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"submit_move","arguments":"{\"reasoning\":\"r\",\"move\":\"e2e4\"}"}}]},"finish_reason":"tool_calls"}],"knightlm":{"path":"model","code":"ok","raw_code":"ok","legal":true,"manifest_hash":"h"}}"#;
    let mock = MockServer::start(vec![Reply::Json(body.to_string())]);
    let provider = provider(&mock, RetryPolicy::none());
    let request = ask(Vec::new())
        .with_stream(false)
        .with_knightlm(serde_json::json!({"turn": "play"}));
    let (result, _) = run(&provider, &request, &Cancellation::new());
    let response = result.expect("a response");
    let extension = response.knightlm.expect("the extension is kept");
    assert_eq!(extension["path"], "model");
    assert_eq!(response.tool_calls[0].name, "submit_move");
}

#[test]
fn provider_keeps_reasoning_deltas_out_of_the_answer() {
    let mock = MockServer::start(vec![Reply::Sse(vec![
        r#"{"choices":[{"index":0,"delta":{"reasoning_content":"because e4 "}}]}"#.to_string(),
        r#"{"choices":[{"index":0,"delta":{"reasoning_content":"controls d5"}}]}"#.to_string(),
        delta("Play e4."),
    ])]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("streamed response");
    assert_eq!(response.content, "Play e4.");
    assert_eq!(
        response.reasoning.as_deref(),
        Some("because e4 controls d5")
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ProviderEvent::ReasoningDelta(_)))
    );
}

#[test]
fn provider_assembles_tool_calls_split_across_chunks() {
    let mock = MockServer::start(vec![Reply::Sse(vec![
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"get_board","arguments":"{\"board_"}}]}}]}"#.to_string(),
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"id\":\"b1\"}"}}]}}]}"#.to_string(),
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_b","function":{"name":"list_boards","arguments":"{}"}}]}}]}"#.to_string(),
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#.to_string(),
    ])]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("streamed response");
    assert_eq!(response.stop_reason, StopReason::ToolCalls);
    assert_eq!(response.tool_calls.len(), 2);
    assert_eq!(response.tool_calls[0].id, "call_a");
    assert_eq!(response.tool_calls[0].name, "get_board");
    assert_eq!(
        response.tool_calls[0].arguments,
        serde_json::json!({"board_id": "b1"})
    );
    assert_eq!(response.tool_calls[1].name, "list_boards");
    assert_eq!(response.tool_calls[1].arguments, serde_json::json!({}));
}

#[test]
fn provider_surfaces_an_in_stream_error_object() {
    let mock = MockServer::start(vec![Reply::Sse(vec![
        delta("partial"),
        r#"{"error":{"message":"context window exceeded","type":"context_length_exceeded"}}"#
            .to_string(),
    ])]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let error = result.expect_err("stream error");
    assert_eq!(error.code, error_code::CONTEXT_TOO_LONG);
    assert!(error.message.contains("context window exceeded"));
}

// --- request shape ---------------------------------------------------------

#[test]
fn provider_sends_the_model_tools_and_bearer_token() {
    let mock = MockServer::start(vec![Reply::Sse(vec![delta("ok")])]);
    let provider = provider(&mock, RetryPolicy::none());
    let registry = rbc_ai::tools::ToolRegistry::builtin();
    let tools: Vec<ToolDefinition> = ["get_board", "play_move"]
        .iter()
        .filter_map(|name| registry.get(name))
        .map(ToolDefinition::from)
        .collect();
    let (result, _events) = run(&provider, &ask(tools), &Cancellation::new());
    result.expect("streamed response");

    let sent = &mock.requests()[0];
    assert_eq!(sent.header("authorization"), Some("Bearer sk-test-secret"));
    assert_eq!(sent.header("accept"), Some("text/event-stream"));
    let body: serde_json::Value = serde_json::from_str(&sent.body).expect("request json");
    assert_eq!(body["model"], serde_json::json!("knightlm-test"));
    assert_eq!(body["stream"], serde_json::json!(true));
    assert_eq!(
        body["stream_options"]["include_usage"],
        serde_json::json!(true)
    );
    assert_eq!(body["tool_choice"], serde_json::json!("auto"));
    assert_eq!(body["messages"][0]["role"], serde_json::json!("user"));
    assert_eq!(
        body["messages"][0]["content"],
        serde_json::json!("analyze this")
    );
    let names: Vec<&str> = body["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| tool["function"]["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(names, vec!["get_board", "play_move"]);
    // Secrets must never be baked into the body.
    assert!(!sent.body.contains("sk-test-secret"));
}

// --- failures and retries --------------------------------------------------

#[test]
fn provider_retries_a_rate_limit_and_then_succeeds() {
    let mock = MockServer::start(vec![
        Reply::Status(429, r#"{"error":{"message":"slow down"}}"#.to_string()),
        Reply::Sse(vec![delta("recovered")]),
    ]);
    let provider = provider(&mock, short_retry());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("second attempt succeeds");
    assert_eq!(response.content, "recovered");
    assert_eq!(mock.count(), 2);
}

#[test]
fn provider_gives_up_after_the_retry_budget() {
    let mock = MockServer::start(vec![Reply::Status(503, "upstream unavailable".to_string())]);
    let provider = provider(&mock, short_retry());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let error = result.expect_err("all attempts fail");
    assert_eq!(error.code, error_code::SERVER);
    assert!(error.retryable);
    assert!(error.message.contains("upstream unavailable"));
    assert_eq!(mock.count(), 3, "three attempts, no more");
}

#[test]
fn provider_does_not_retry_a_rejected_key() {
    let mock = MockServer::start(vec![Reply::Status(
        401,
        r#"{"error":{"message":"invalid api key"}}"#.to_string(),
    )]);
    let provider = provider(&mock, short_retry());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let error = result.expect_err("rejected key");
    assert_eq!(error.code, error_code::AUTH);
    assert!(!error.retryable);
    assert_eq!(mock.count(), 1);
    // The key must not be echoed back to the user.
    assert!(!error.message.contains("sk-test-secret"));
}

#[test]
fn provider_does_not_retry_after_content_was_shown() {
    let mock = MockServer::start(vec![Reply::BrokenSse(vec![delta("half an ")])]);
    let provider = provider(&mock, short_retry());
    let mut events = Vec::new();
    let result = provider.complete(&ask(Vec::new()), &Cancellation::new(), &mut |event| {
        events.push(event);
    });

    let error = result.expect_err("stream died");
    assert!(!error.retryable || error.code == error_code::CANCELLED);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ProviderEvent::ContentDelta(text) if text == "half an ")),
        "the partial answer should still have been streamed"
    );
    assert_eq!(mock.count(), 1, "a half-shown turn is not replayed");
}

#[test]
fn provider_caps_a_stream_that_never_ends_its_line() {
    // Nothing after the first bytes: only the cap can end this before the
    // silence does.
    let mock = MockServer::start(vec![Reply::Stalled(format!("data: {}", "x".repeat(4096)))]);
    let (result, _) = run(&capped(&mock), &ask(Vec::new()), &Cancellation::new());
    assert_eq!(
        result.expect_err("over the cap").code,
        error_code::TOO_LARGE
    );
}

#[test]
fn provider_calls_an_oversized_json_body_too_large_not_malformed() {
    let body = |text: &str| format!(r#"{{"reply":"{text}"}}"#);
    let fits = body(&"x".repeat(1024 - body("").len()));
    let mock = MockServer::start(vec![
        Reply::Json(fits),
        Reply::Json(body(&"x".repeat(1024))),
    ]);
    let provider = capped(&mock);
    let (exact, _) = run(&provider, &ask(Vec::new()), &Cancellation::new());
    exact.expect("a body of exactly the cap is accepted");
    let (over, _) = run(&provider, &ask(Vec::new()), &Cancellation::new());
    assert_eq!(over.expect_err("over the cap").code, error_code::TOO_LARGE);
}

// --- non-streaming and legacy servers --------------------------------------

#[test]
fn provider_reads_a_single_json_completion() {
    let mock = MockServer::start(vec![Reply::Json(
        r#"{"id":"cmpl-9","choices":[{"message":{"content":"One shot."},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":2}}"#.to_string(),
    )]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("json completion");
    assert_eq!(response.content, "One shot.");
    assert_eq!(response.usage.tokens_in, 11);
    assert_eq!(response.stop_reason, StopReason::EndTurn);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, ProviderEvent::ContentDelta(_)))
            .count(),
        1
    );
}

// --- the KnightLM chat-completions server (docs/model/seam.md) -----------------

#[test]
fn provider_reads_the_knightlm_chat_completion_with_its_extension_field() {
    let mock = MockServer::start(vec![Reply::Json(
        knightlm_contract::CHAT_COMPLETION_EXAMPLE_JSON.to_string(),
    )]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("knightlm completion");
    assert_eq!(response.stop_reason, StopReason::ToolCalls);
    assert_eq!(response.tool_calls[0].name, "submit_move");
    assert_eq!(
        response.tool_calls[0].arguments,
        serde_json::json!({"reasoning": "White to move. I choose e2e4.", "move": "e2e4"})
    );
    assert_eq!(response.usage.tokens_in, 9);
}

#[test]
fn provider_assembles_the_knightlm_streamed_tool_call() {
    let frames = [
        r#"{"id":"c","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"role":"assistant","content":null},"finish_reason":null}]}"#,
        r#"{"id":"c","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"submit_move","arguments":""}}]},"finish_reason":null}]}"#,
        r#"{"id":"c","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"reasoning\": \"Open.\", "}}]},"finish_reason":null}]}"#,
        r#"{"id":"c","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"move\": \"e2e4\"}"}}]},"finish_reason":null}]}"#,
        r#"{"id":"c","object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}],"knightlm":{"path":"model","code":"ok","raw_code":"ok","legal":true,"manifest_hash":"h"}}"#,
        r#"{"id":"c","object":"chat.completion.chunk","choices":[],"usage":{"prompt_tokens":9,"completion_tokens":5,"total_tokens":14}}"#,
    ];
    let mock = MockServer::start(vec![Reply::Sse(frames.map(str::to_string).to_vec())]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("streamed knightlm completion");
    assert_eq!(response.stop_reason, StopReason::ToolCalls);
    assert_eq!(response.tool_calls[0].id, "call_1");
    assert_eq!(
        response.tool_calls[0].arguments,
        serde_json::json!({"reasoning": "Open.", "move": "e2e4"})
    );
}

#[test]
fn provider_reads_a_tool_call_from_a_single_json_completion() {
    let mock = MockServer::start(vec![Reply::Json(
        r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"call_x","type":"function","function":{"name":"play_move","arguments":"{\"move\":\"e4\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string(),
    )]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("json completion");
    assert_eq!(response.stop_reason, StopReason::ToolCalls);
    assert_eq!(response.tool_calls.len(), 1);
    assert_eq!(
        response.tool_calls[0].arguments,
        serde_json::json!({"move": "e4"})
    );
}

#[test]
fn provider_reads_the_plain_text_reply_shape() {
    let mock = MockServer::start(vec![Reply::Json(
        r#"{"reply":"Plain servers still work."}"#.to_string(),
    )]);
    let provider = provider(&mock, RetryPolicy::none());
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let response = result.expect("plain reply");
    assert_eq!(response.content, "Plain servers still work.");
    assert_eq!(response.stop_reason, StopReason::EndTurn);
}

// --- the KnightLM move server -------------------------------------------------

#[test]
fn the_move_server_reports_a_broken_read_as_one_and_saturates_its_counts() {
    let mock = MockServer::start(vec![
        Reply::CutJson(r#"{"move":"#.to_string()),
        Reply::Json(r#"{"move":"e2e4","input_tokens":5000000000}"#.to_string()),
    ]);
    let provider = KnightLmServeProvider::new(mock.url(), 5).expect("provider");
    let request = CompletionRequest::new("knightlm-serve", vec![ChatMessage::user("Move.\n{}")]);
    let ask = || provider.complete(&request, &Cancellation::new(), &mut |_| {});

    let cut = ask().expect_err("the body broke off");
    assert_eq!(cut.code, error_code::NETWORK, "{}", cut.message);
    let whole = ask().expect("a complete answer");
    assert_eq!(whole.content, "e2e4");
    assert_eq!(whole.usage.tokens_in, u32::MAX);
}

#[test]
fn stop_ends_a_move_server_request_that_never_answers() {
    let mock = MockServer::start(vec![Reply::Hang]);
    let provider = KnightLmServeProvider::new(mock.url(), 120).expect("provider");
    let request = CompletionRequest::new("knightlm-serve", vec![ChatMessage::user("Move.\n{}")]);
    let cancel = Cancellation::new();
    let started = std::time::Instant::now();
    let stopping = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            cancel.cancel();
        })
    };
    let result = provider.complete(&request, &cancel, &mut |_| {});
    stopping.join().unwrap();
    assert_eq!(result.expect_err("stopped").code, error_code::CANCELLED);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the stop waited {:?} on the silent server",
        started.elapsed()
    );
}

// --- cancellation ----------------------------------------------------------

#[test]
fn provider_stops_before_connecting_when_already_cancelled() {
    let mock = MockServer::start(vec![Reply::Sse(vec![delta("never")])]);
    let provider = provider(&mock, short_retry());
    let cancel = Cancellation::new();
    cancel.cancel();
    let (result, _events) = run(&provider, &ask(Vec::new()), &cancel);

    let error = result.expect_err("cancelled");
    assert_eq!(error.code, error_code::CANCELLED);
    assert_eq!(mock.count(), 0, "a cancelled turn makes no request");
}

#[test]
fn provider_stops_mid_stream_when_cancelled() {
    let mock = MockServer::start(vec![Reply::Sse(vec![
        delta("first "),
        delta("second "),
        delta("third"),
    ])]);
    let provider = provider(&mock, short_retry());
    let cancel = Cancellation::new();
    let mut events = Vec::new();
    let result = provider.complete(&ask(Vec::new()), &cancel, &mut |event| {
        // A person hitting stop after the first visible delta.
        if matches!(event, ProviderEvent::ContentDelta(_)) {
            cancel.cancel();
        }
        events.push(event);
    });

    let error = result.expect_err("cancelled mid-stream");
    assert_eq!(error.code, error_code::CANCELLED);
    assert_eq!(mock.count(), 1, "cancelling is not a retryable failure");
}

#[test]
fn cancellation_interrupts_a_silent_stream_read() {
    let mock = MockServer::start(vec![Reply::Stalled(format!(
        "data: {}\n\n",
        delta("first")
    ))]);
    let provider = provider(&mock, RetryPolicy::none());
    let cancel = Cancellation::new();
    let started = std::time::Instant::now();
    let mut cancelling = None;
    let result = provider.complete(&ask(Vec::new()), &cancel, &mut |event| {
        if matches!(event, ProviderEvent::ContentDelta(_)) && cancelling.is_none() {
            let cancel = cancel.clone();
            cancelling = Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(100));
                cancel.cancel();
            }));
        }
    });
    cancelling.expect("the first chunk arrived").join().unwrap();
    assert_eq!(result.unwrap_err().code, error_code::CANCELLED);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "cancellation waited on the silent socket"
    );
    assert_eq!(mock.count(), 1);
}

#[test]
fn polling_preserves_the_configured_body_timeout() {
    let mock = MockServer::start(vec![Reply::Stalled(format!(
        "data: {}\n\n",
        delta("first")
    ))]);
    let provider = impatient(&mock);
    let started = std::time::Instant::now();
    let (result, _) = run(&provider, &ask(Vec::new()), &Cancellation::new());
    assert_eq!(result.unwrap_err().code, error_code::TIMEOUT);
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "polling shortened the configured timeout"
    );
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_steady_stream_outlives_the_idle_bound() {
    let mock = MockServer::start(vec![Reply::SlowSse {
        frames: ["a", "b", "c", "d", "e", "f"].map(delta).to_vec(),
        before: Duration::ZERO,
        gap: Duration::from_millis(150),
    }]);
    let (result, _) = run(&impatient(&mock), &ask(Vec::new()), &Cancellation::new());
    assert_eq!(
        result.expect("no silence passed the bound").content,
        "abcdef"
    );
}

#[test]
fn the_wait_for_the_first_byte_is_bounded_by_the_total_not_the_idle_timeout() {
    let mock = MockServer::start(vec![Reply::SlowSse {
        frames: vec![delta("awake")],
        before: Duration::from_millis(600),
        gap: Duration::ZERO,
    }]);
    let (result, _) = run(&impatient(&mock), &ask(Vec::new()), &Cancellation::new());
    assert_eq!(
        result.expect("a slow start is not a stall").content,
        "awake"
    );
}

// --- configuration ---------------------------------------------------------

#[test]
fn provider_refuses_to_stream_to_an_unconfigured_endpoint() {
    let config = ProviderConfig::openai_compatible("", "mock", "m");
    let error = OpenAiProvider::new(config).expect_err("no endpoint");
    assert_eq!(error.code, error_code::NOT_CONFIGURED);
}

#[test]
fn provider_reports_a_connection_failure_as_network_and_retries() {
    // Port 1 on loopback refuses connections immediately.
    let config =
        ProviderConfig::openai_compatible("http://127.0.0.1:1/v1/chat/completions", "mock", "m")
            .with_retry(short_retry())
            .with_timeouts(
                Duration::from_millis(200),
                Duration::from_millis(200),
                Duration::from_millis(500),
            );
    let provider = OpenAiProvider::new(config).expect("valid config");
    let (result, _events) = run(&provider, &ask(Vec::new()), &Cancellation::new());

    let error = result.expect_err("nothing is listening");
    assert_eq!(error.code, error_code::NETWORK);
    assert!(error.retryable);
}
