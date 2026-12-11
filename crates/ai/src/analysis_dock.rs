//! The Analysis dock: a chat about the position on the person's own board.
//!
//! The server holds no board here. Reads answer from the FEN the client sent,
//! the engine runs on it, and drawing or playing becomes a [`ClientAction`]
//! the client applies to the board the person is looking at. The host has no
//! database, so no tool it serves can store anything; and the turn runs under
//! the default permission profile, so a stored write offered here would need
//! an approval this host cannot queue, and would be refused.

// See `board.rs`: a refusal is the tool's whole answer.
#![allow(clippy::result_large_err)]

use serde::{Deserialize, Serialize};
use shakmaty::{CastlingMode, Chess, san::SanPlus, uci::UciMove};

use crate::agent::{AgentLoop, ToolHost, TurnContext, TurnPlan};
use crate::board::{Arrow, Circle, args, parse_position, resolve_move, square_ok};
use crate::protocol::{ErrorInfo, ModelRef, ToolCall, ToolResult, result_code};
use crate::provider::{Cancellation, Provider};
use crate::reads::{Engine, engine_answer, legal_moves_answer, position_answer};
use crate::result::{ok, refused};
use crate::tools::ToolRegistry;

/// A change for the client to make on the person's board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ClientAction {
    Arrow(Arrow),
    Circle(Circle),
    /// Remove every arrow and circle the assistant drew.
    Clear,
    /// Play this move from the position the turn was about.
    Move {
        uci: String,
        san: String,
    },
}

/// What one dock turn said and did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reply {
    pub reply: String,
    /// In the order the model asked for them.
    pub actions: Vec<ClientAction>,
    /// Every tool the model called, refused calls too.
    pub tools: Vec<String>,
}

/// One dock turn: `provider` answers `message` about the position `fen` with
/// the dock's tools. `depth` is the engine's depth when the model names none.
///
/// A model that fails before it says anything is the turn's failure: there is
/// no reply to show, and its actions are not shown without one. A turn the
/// loop stops itself (out of rounds, calls or retries) is not the model
/// failing, so what the tools already drew and played still reaches the board.
pub fn turn(
    provider: &dyn Provider,
    model: ModelRef,
    engine: &dyn Engine,
    fen: &str,
    depth: u32,
    message: &str,
) -> Result<Reply, ErrorInfo> {
    let registry = ToolRegistry::analysis_dock();
    let mut host = DockHost {
        position: parse_position(fen),
        engine,
        depth,
        actions: Vec::new(),
    };
    // Nothing of a dock turn is stored, so it has no session or turn to name.
    let plan = TurnPlan::chat(
        String::new(),
        String::new(),
        model,
        TurnContext {
            system: format!(
                "You are the KnightLM chess assistant. The board position is given as a FEN: {fen}\n\
                 Use the tools to read the position, run the engine, draw arrows/circles and play \
                 legal moves. Keep replies short; the board shows your actions automatically."
            ),
            ..TurnContext::default()
        },
        message,
    );
    let outcome = AgentLoop::new(provider, &registry, &mut host).run(
        &plan,
        &Cancellation::new(),
        &mut |_| {},
    );
    let reply = outcome.reply();
    // Only a provider failure closes a draft with its error; the loop's own
    // stops record theirs on the outcome alone.
    if reply.trim().is_empty()
        && let Some(error) = outcome.drafts.last().and_then(|draft| draft.error.clone())
    {
        return Err(error);
    }
    Ok(Reply {
        reply,
        actions: host.actions,
        tools: outcome
            .tool_results
            .into_iter()
            .map(|result| result.tool)
            .collect(),
    })
}

struct DockHost<'a> {
    /// The position the client sent, or why these tools cannot read it.
    position: Result<(Chess, CastlingMode), String>,
    engine: &'a dyn Engine,
    depth: u32,
    actions: Vec<ClientAction>,
}

#[derive(Deserialize)]
struct PlayMove {
    #[serde(rename = "move")]
    text: String,
}

impl ToolHost for DockHost<'_> {
    fn call(&mut self, call: &ToolCall) -> ToolResult {
        self.answer(call).unwrap_or_else(|refusal| refusal)
    }
}

impl DockHost<'_> {
    fn answer(&mut self, call: &ToolCall) -> Result<ToolResult, ToolResult> {
        let (action, summary) = match call.name.as_str() {
            "get_position" => return Ok(position_answer(call, &self.position(call)?.0)),
            "legal_moves" => {
                let (position, mode) = self.position(call)?;
                return Ok(legal_moves_answer(call, position, *mode));
            }
            "analyze" => {
                let (position, _) = self.position(call)?;
                return Ok(engine_answer(call, self.engine, position, self.depth));
            }
            "draw_arrow" => {
                let arrow: Arrow = args(call)?;
                if !square_ok(&arrow.from) || !square_ok(&arrow.to) {
                    return Err(refused(
                        call,
                        result_code::INVALID_ARGUMENTS,
                        "from and to must be squares like e2 and e4",
                    ));
                }
                let summary = format!("drew {}-{}", arrow.from, arrow.to);
                (ClientAction::Arrow(arrow), summary)
            }
            "draw_circle" => {
                let circle: Circle = args(call)?;
                if !square_ok(&circle.square) {
                    return Err(refused(
                        call,
                        result_code::INVALID_ARGUMENTS,
                        "square must be a square like e4",
                    ));
                }
                let summary = format!("circled {}", circle.square);
                (ClientAction::Circle(circle), summary)
            }
            "clear_shapes" => (ClientAction::Clear, "cleared the drawings".to_string()),
            "play_move" => {
                let PlayMove { text } = args(call)?;
                let (position, mode) = self.position(call)?;
                let mv = resolve_move(position, *mode, &text).ok_or_else(|| {
                    refused(
                        call,
                        result_code::ILLEGAL,
                        format!("{text} is not a legal move in this position"),
                    )
                })?;
                let san = SanPlus::from_move(position.clone(), mv).to_string();
                let uci = UciMove::from_move(mv, *mode).to_string();
                let summary = format!("played {san}");
                (ClientAction::Move { uci, san }, summary)
            }
            other => {
                return Err(refused(
                    call,
                    result_code::NOT_FOUND,
                    format!("no tool called {other}"),
                ));
            }
        };
        let data = serde_json::to_value(&action).unwrap_or_default();
        self.actions.push(action);
        Ok(ok(call, summary, data))
    }

    fn position(&self, call: &ToolCall) -> Result<&(Chess, CastlingMode), ToolResult> {
        self.position.as_ref().map_err(|error| {
            refused(
                call,
                result_code::UNAVAILABLE,
                format!("the position on the board cannot be read: {error}"),
            )
        })
    }
}
