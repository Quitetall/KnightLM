//! The Analysis dock's turn, without a network or a database.
//!
//! A scripted model asks for the dock's tools. What the person's board should
//! show comes back as actions in the shape the client reads, and nothing the
//! dock offers can store anything.

#[path = "common/scripted.rs"]
mod scripted;

use std::cell::RefCell;

use rbc_ai::analysis_dock::turn;
use rbc_ai::policy::{Origin, PermissionProfile, PolicyDecision};
use rbc_ai::protocol::{
    ErrorInfo, ModelRef, SessionMode, ToolCall, ToolResult, TurnRole, result_code,
};
use rbc_ai::provider::error_code;
use rbc_ai::reads::{Engine, EngineLine};
use rbc_ai::tools::{ToolEffect, ToolRegistry};
use rbc_wire::{Arrow, Circle, ClientAction, DockReply};
use scripted::{Scripted, Step, failure, reply, tool_reply};
use serde_json::json;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Default)]
struct FakeEngine {
    seen: RefCell<Vec<(String, u32)>>,
}

impl Engine for FakeEngine {
    fn analyse(&self, fen: &str, depth: u32) -> Result<EngineLine, String> {
        self.seen.borrow_mut().push((fen.to_string(), depth));
        Ok(EngineLine {
            best_move: Some("e2e4".into()),
            score_cp: Some(20),
            mate_in: None,
            pv: vec!["e2e4".into(), "e7e5".into()],
            depth,
        })
    }

    fn fingerprint(&self) -> String {
        "fake-engine".into()
    }
}

fn call(name: &str, arguments: serde_json::Value) -> ToolCall {
    ToolCall::new(format!("call_{name}"), name, arguments)
}

/// One dock turn on `fen` in which the model asks for `calls`, then says "done".
fn dock(
    fen: &str,
    calls: Vec<ToolCall>,
) -> (Result<DockReply, ErrorInfo>, Vec<ToolResult>, FakeEngine) {
    let model = Scripted::new(vec![
        Step::Reply(tool_reply(calls)),
        Step::Reply(reply("done")),
    ]);
    let engine = FakeEngine::default();
    let answer = turn(
        &model,
        ModelRef::new("openai_compatible", "knightlm"),
        &engine,
        fen,
        15,
        "what now?",
    );
    // What the model read back from the tools, in call order.
    let read = model
        .requests()
        .get(1)
        .map(|request| {
            request
                .messages
                .iter()
                .filter(|message| message.role == TurnRole::Tool)
                .map(|message| {
                    serde_json::from_str(message.content.as_deref().unwrap_or_default())
                        .expect("a tool result")
                })
                .collect()
        })
        .unwrap_or_default();
    (answer, read, engine)
}

#[test]
fn the_models_drawings_and_move_reach_the_reply_in_order() {
    let (answer, read, engine) = dock(
        START,
        vec![
            call("get_position", json!({})),
            call("legal_moves", json!({})),
            call("analyze", json!({})),
            call(
                "draw_arrow",
                json!({"from": "e2", "to": "e4", "color": "green"}),
            ),
            call("draw_circle", json!({"square": "f3", "color": "blue"})),
            call("clear_shapes", json!({})),
            call("play_move", json!({"move": "Nf3"})),
        ],
    );
    let answer = answer.expect("a reply");
    assert_eq!(answer.reply, "done");
    assert_eq!(
        answer.tools,
        [
            "get_position",
            "legal_moves",
            "analyze",
            "draw_arrow",
            "draw_circle",
            "clear_shapes",
            "play_move"
        ]
    );
    assert_eq!(
        answer.actions,
        [
            ClientAction::Arrow(Arrow {
                from: "e2".into(),
                to: "e4".into(),
                color: "green".into()
            }),
            ClientAction::Circle(Circle {
                square: "f3".into(),
                color: "blue".into()
            }),
            ClientAction::Clear,
            ClientAction::Move {
                uci: "g1f3".into(),
                san: "Nf3".into()
            },
        ]
    );
    // The shape the client's board reads.
    assert_eq!(
        serde_json::to_value(&answer.actions).unwrap(),
        json!([
            {"kind": "arrow", "from": "e2", "to": "e4", "color": "green"},
            {"kind": "circle", "square": "f3", "color": "blue"},
            {"kind": "clear"},
            {"kind": "move", "uci": "g1f3", "san": "Nf3"},
        ])
    );
    assert!(read.iter().all(|result| result.ok), "{read:?}");
    assert_eq!(read[0].data.as_ref().unwrap()["fen"], START);
    assert_eq!(read[1].summary, "20 legal move(s)");
    assert_eq!(*engine.seen.borrow(), [(START.to_string(), 15)]);
}

/// The client reads the reply's actions as the server writes them, and a
/// shape with no colour is green.
#[test]
fn the_reply_reads_back_as_the_client_reads_it() {
    let reply = DockReply {
        reply: "done".into(),
        actions: vec![
            ClientAction::Arrow(Arrow {
                from: "e2".into(),
                to: "e4".into(),
                color: "green".into(),
            }),
            ClientAction::Clear,
            ClientAction::Move {
                uci: "e2e4".into(),
                san: "e4".into(),
            },
        ],
        tools: vec!["draw_arrow".into()],
    };
    let written = serde_json::to_value(&reply).unwrap();
    assert_eq!(
        written["actions"][0],
        json!({"kind": "arrow", "from": "e2", "to": "e4", "color": "green"})
    );
    assert_eq!(written["actions"][1], json!({"kind": "clear"}));
    assert_eq!(serde_json::from_value::<DockReply>(written).unwrap(), reply);
    assert_eq!(
        serde_json::from_value::<ClientAction>(json!({"kind": "circle", "square": "e4"})).unwrap(),
        ClientAction::Circle(Circle {
            square: "e4".into(),
            color: "green".into(),
        })
    );
}

#[test]
fn the_model_is_told_the_position_and_offered_only_the_dock_tools() {
    let model = Scripted::says(&["fine"]);
    turn(
        &model,
        ModelRef::new("openai_compatible", "knightlm"),
        &FakeEngine::default(),
        START,
        15,
        "hello",
    )
    .expect("a reply");
    let request = &model.requests()[0];
    let offered: Vec<&str> = request
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect();
    assert_eq!(offered, ToolRegistry::analysis_dock().names());
    let system = request.messages[0].content.as_deref().unwrap();
    assert!(system.contains(START), "{system}");
}

#[test]
fn every_dock_tool_runs_without_a_grant_and_none_stores_anything() {
    let profile = PermissionProfile::default();
    for spec in ToolRegistry::analysis_dock().iter() {
        assert!(
            matches!(
                spec.effects,
                ToolEffect::Read | ToolEffect::External | ToolEffect::ClientBoard
            ),
            "{} would store something",
            spec.name
        );
        assert_eq!(
            profile.decide(spec, SessionMode::Chat, Origin::InApp),
            PolicyDecision::Allow,
            "{}",
            spec.name
        );
    }
}

#[test]
fn a_stored_board_write_cannot_run_from_the_dock() {
    let (answer, read, _) = dock(
        START,
        vec![
            call(
                "write_note",
                json!({"board_id": "b1", "markdown": "x", "expected_revision": 1}),
            ),
            call(
                "play_move",
                json!({"board_id": "b1", "move": "e4", "expected_revision": 1}),
            ),
        ],
    );
    let answer = answer.expect("a reply");
    assert!(answer.actions.is_empty(), "{:?}", answer.actions);
    assert_eq!(answer.tools, ["write_note", "play_move"]);
    let codes: Vec<&str> = read.iter().map(|result| result.code.as_str()).collect();
    assert_eq!(
        codes,
        [result_code::NOT_FOUND, result_code::INVALID_ARGUMENTS]
    );
}

#[test]
fn an_illegal_move_or_a_square_off_the_board_does_nothing() {
    let (answer, read, _) = dock(
        START,
        vec![
            call("play_move", json!({"move": "e5"})),
            call("draw_arrow", json!({"from": "e9", "to": "e4"})),
            call("draw_circle", json!({"square": "z1"})),
        ],
    );
    let answer = answer.expect("a reply");
    assert!(answer.actions.is_empty(), "{:?}", answer.actions);
    let codes: Vec<&str> = read.iter().map(|result| result.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            result_code::ILLEGAL,
            result_code::INVALID_ARGUMENTS,
            result_code::INVALID_ARGUMENTS
        ]
    );
}

#[test]
fn a_position_the_tools_cannot_read_still_lets_the_model_draw() {
    let (answer, read, engine) = dock(
        "not a position",
        vec![
            call("get_position", json!({})),
            call("analyze", json!({})),
            call("draw_circle", json!({"square": "e4"})),
        ],
    );
    let codes: Vec<&str> = read.iter().map(|result| result.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            result_code::UNAVAILABLE,
            result_code::UNAVAILABLE,
            result_code::APPLIED
        ]
    );
    assert!(engine.seen.borrow().is_empty());
    assert_eq!(answer.expect("a reply").actions.len(), 1);
}

#[test]
fn a_model_that_fails_before_saying_anything_is_the_failure() {
    let model = Scripted::new(vec![Step::Fail(failure(
        error_code::SERVER,
        "the model server is down",
        false,
    ))]);
    let answer = turn(
        &model,
        ModelRef::new("openai_compatible", "knightlm"),
        &FakeEngine::default(),
        START,
        15,
        "hello",
    );
    assert_eq!(
        answer.expect_err("no reply").message,
        "the model server is down"
    );
}

/// The engine on a fresh install: none is set.
struct NoEngine;

impl Engine for NoEngine {
    fn analyse(&self, _fen: &str, _depth: u32) -> Result<EngineLine, String> {
        Err("no engine is set".into())
    }

    fn fingerprint(&self) -> String {
        "none".into()
    }
}

#[test]
fn a_turn_the_loop_stops_keeps_what_the_model_already_drew() {
    let arrow = || {
        call(
            "draw_arrow",
            json!({"from": "e2", "to": "e4", "color": "green"}),
        )
    };
    // A tool that keeps failing, then a model that never stops calling tools.
    let scripts = [
        vec![
            Step::Reply(tool_reply(vec![arrow(), call("analyze", json!({}))])),
            Step::Reply(tool_reply(vec![call("analyze", json!({}))])),
            Step::Reply(tool_reply(vec![call("analyze", json!({}))])),
        ],
        (0..6)
            .map(|_| Step::Reply(tool_reply(vec![arrow()])))
            .collect(),
    ];
    for (steps, arrows) in scripts.into_iter().zip([1, 6]) {
        let answer = turn(
            &Scripted::new(steps),
            ModelRef::new("openai_compatible", "knightlm"),
            &NoEngine,
            START,
            15,
            "what now?",
        )
        .expect("the drawings, not a failure");
        assert_eq!(answer.reply, "");
        assert_eq!(answer.actions.len(), arrows, "{:?}", answer.actions);
        assert!(matches!(answer.actions[0], ClientAction::Arrow(_)));
    }
}

#[test]
fn a_move_is_played_however_the_model_writes_it() {
    const CASTLING: &str = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq - 0 1";
    for (fen, text, uci, san) in [
        (START, "Nf3", "g1f3", "Nf3"),
        (START, "g1f3", "g1f3", "Nf3"),
        (START, "Ngf3", "g1f3", "Nf3"),
        (START, "Ng1f3", "g1f3", "Nf3"),
        (START, "Nf3!?", "g1f3", "Nf3"),
        (CASTLING, "O-O", "e1g1", "O-O"),
        (CASTLING, "e1g1", "e1g1", "O-O"),
        (CASTLING, "e1h1", "e1g1", "O-O"),
        (CASTLING, "e1a1", "e1c1", "O-O-O"),
    ] {
        let (answer, _, _) = dock(fen, vec![call("play_move", json!({"move": text}))]);
        assert_eq!(
            answer.expect("a reply").actions,
            [ClientAction::Move {
                uci: uci.into(),
                san: san.into()
            }],
            "{text}"
        );
    }
}
