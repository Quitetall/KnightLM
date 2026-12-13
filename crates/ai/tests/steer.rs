//! Steering: a message a person sends while a turn runs reaches the model
//! before its next round, and one the turn ends without reading is handed back.

#[path = "common/scripted.rs"]
mod scripted;

use rbc_ai::agent::{AgentLoop, Steering, ToolHost, TurnContext, TurnPlan};
use rbc_ai::protocol::{AiEventPayload, ModelRef, ToolCall, ToolResult, TurnRole, result_code};
use rbc_ai::provider::Cancellation;
use rbc_ai::tools::ToolRegistry;
use scripted::{Scripted, reply, tool_reply};

/// Answers every read, and sends `message` on the turn's steering while the
/// first one runs, as a person typing during a tool round would.
struct TypingHost {
    steering: Steering,
    message: Option<String>,
}

impl ToolHost for TypingHost {
    fn call(&mut self, call: &ToolCall) -> ToolResult {
        if let Some(message) = self.message.take() {
            assert!(self.steering.push(message), "the running turn took it");
        }
        ToolResult {
            call_id: call.id.clone(),
            tool: call.name.clone(),
            ok: true,
            code: result_code::APPLIED.into(),
            summary: "read".into(),
            data: None,
            revision: None,
            audit_id: None,
            error: None,
        }
    }
}

fn plan() -> TurnPlan {
    TurnPlan::chat(
        "session-1",
        "turn-1",
        ModelRef::new("scripted", "model"),
        TurnContext::default(),
        "what is on my board?",
    )
}

fn read_call() -> ToolCall {
    ToolCall::new(
        "c1",
        "get_board",
        serde_json::json!({"board_id": "board-1"}),
    )
}

/// The last user message of each request the model received.
fn last_user_messages(provider: &Scripted) -> Vec<String> {
    provider
        .requests()
        .iter()
        .map(|request| {
            request
                .messages
                .iter()
                .rev()
                .find(|message| message.role == TurnRole::User)
                .and_then(|message| message.content.clone())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn a_message_sent_during_a_tool_round_reaches_the_next_round() {
    let provider = Scripted::new(vec![
        scripted::Step::Reply(tool_reply(vec![read_call()])),
        scripted::Step::Reply(reply("Then I will look at the Najdorf.")),
    ]);
    let steering = Steering::default();
    let mut host = TypingHost {
        steering: steering.clone(),
        message: Some("only the Najdorf, please".into()),
    };
    let registry = ToolRegistry::builtin();
    let mut events = Vec::new();
    let outcome = AgentLoop::new(&provider, &registry, &mut host)
        .with_steering(steering.clone())
        .run(&plan(), &Cancellation::new(), &mut |event| {
            events.push(event)
        });

    assert_eq!(outcome.reply(), "Then I will look at the Najdorf.");
    assert_eq!(
        last_user_messages(&provider),
        ["what is on my board?", "only the Najdorf, please"]
    );
    // It is announced between the tool's result and the second answer.
    let steered = events
        .iter()
        .position(|event| matches!(event, AiEventPayload::Steered { text } if text == "only the Najdorf, please"))
        .expect("the steer was announced");
    let result = events
        .iter()
        .position(|event| matches!(event, AiEventPayload::ToolResult { .. }))
        .unwrap();
    assert!(result < steered);
    assert!(steering.close().is_empty(), "nothing was left unread");
}

#[test]
fn a_message_the_turn_never_read_is_handed_back_and_a_closed_turn_refuses_more() {
    let provider = Scripted::new(vec![scripted::Step::Reply(reply("Done."))]);
    let steering = Steering::default();
    let mut host = TypingHost {
        steering: steering.clone(),
        message: None,
    };
    let registry = ToolRegistry::builtin();
    AgentLoop::new(&provider, &registry, &mut host)
        .with_steering(steering.clone())
        .run(&plan(), &Cancellation::new(), &mut |_| {});

    // Sent after the model's last round: the loop never saw it.
    assert!(steering.push("and the Dragon?".into()));
    assert_eq!(steering.close(), ["and the Dragon?"]);
    assert!(!steering.push("too late".into()));
    assert!(steering.close().is_empty());
}
