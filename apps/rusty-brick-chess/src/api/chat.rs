use super::*;

#[derive(Deserialize)]
pub struct ChatBody {
    pub message: String,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
}

#[derive(Serialize)]
pub struct ChatReply {
    pub reply: String,
    #[serde(default)]
    pub actions: Vec<serde_json::Value>,
    #[serde(default)]
    pub tools: Vec<String>,
}

fn chat_tools() -> serde_json::Value {
    let function = |name: &str, description: &str, parameters: serde_json::Value| {
        serde_json::json!({
            "type": "function",
            "function": { "name": name, "description": description, "parameters": parameters }
        })
    };
    serde_json::json!([
        function(
            "get_position",
            "The position on the board: FEN, side to move and piece count.",
            serde_json::json!({"type":"object","properties":{}})
        ),
        function(
            "legal_moves",
            "Every legal move in the current position as SAN.",
            serde_json::json!({"type":"object","properties":{}})
        ),
        function(
            "analyze",
            "Run the engine on the current position and return the best move, score and line.",
            serde_json::json!({"type":"object","properties":{"depth":{"type":"integer","minimum":1,"maximum":30}}})
        ),
        function(
            "draw_arrow",
            "Draw an arrow on the board to point something out.",
            serde_json::json!({"type":"object","properties":{"from":{"type":"string","description":"origin square, e.g. e2"},"to":{"type":"string","description":"target square, e.g. e4"},"color":{"type":"string","enum":["green","red","blue","yellow"]}},"required":["from","to"]})
        ),
        function(
            "draw_circle",
            "Circle a square on the board.",
            serde_json::json!({"type":"object","properties":{"square":{"type":"string"},"color":{"type":"string","enum":["green","red","blue","yellow"]}},"required":["square"]})
        ),
        function(
            "clear_shapes",
            "Remove every arrow and circle from the board.",
            serde_json::json!({"type":"object","properties":{}})
        ),
        function(
            "play_move",
            "Play a legal move on the board (SAN or UCI).",
            serde_json::json!({"type":"object","properties":{"move":{"type":"string","description":"e.g. Nf3 or g1f3"}},"required":["move"]})
        )
    ])
}

fn square_ok(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 2 && (b'a'..=b'h').contains(&bytes[0]) && (b'1'..=b'8').contains(&bytes[1])
}

fn legal_moves_san(fen: &str) -> anyhow::Result<Vec<(String, String)>> {
    let (pos, mode) = knightlm_core::state::parse_chess(fen)?;
    let mut out = Vec::new();
    for mv in pos.legal_moves() {
        let san = SanPlus::from_move(pos.clone(), mv).to_string();
        let uci = UciMove::from_move(mv, mode).to_string();
        out.push((san, uci));
    }
    Ok(out)
}

/// The engine a model round analyses with: started on its first `analyze`, in
/// an engine slot that goes back when the round's tool calls are answered, not
/// held while the model writes its next reply. The engine is first in the
/// pair so that it has quit before its slot is free.
type ChatEngine = Option<(
    knightlm_engine::Engine,
    tokio::sync::SemaphorePermit<'static>,
)>;

fn chat_engine<'a>(
    slot: &'a mut ChatEngine,
    settings: &SettingsResponse,
    fen: &str,
) -> Result<&'a mut knightlm_engine::Engine, String> {
    let (engine, _) = match slot {
        Some(started) => started,
        None => {
            let (path, options) =
                engine_for(settings, fen, "standard", None).map_err(|error| match error {
                    ApiError::BadRequest(message) => message,
                    ApiError::Unavailable(message) => message.to_owned(),
                    other => format!("{other:?}"),
                })?;
            // A chat runs on a blocking thread, where waiting for a slot is allowed.
            let permit = tokio::runtime::Handle::current()
                .block_on(ENGINES.acquire())
                .map_err(|e| e.to_string())?;
            let engine = knightlm_engine::Engine::spawn_with(&path, 30, options)
                .map_err(|e| e.to_string())?;
            slot.insert((engine, permit))
        }
    };
    Ok(engine)
}

fn run_chat_tool(
    name: &str,
    arguments: &serde_json::Value,
    fen: &str,
    settings: &SettingsResponse,
    depth: u32,
    engine: &mut ChatEngine,
) -> (String, Option<serde_json::Value>) {
    let color = arguments
        .get("color")
        .and_then(|v| v.as_str())
        .unwrap_or("green");
    match name {
        "get_position" => {
            let legal = legal_moves_san(fen).map(|m| m.len()).unwrap_or(0);
            let turn = fen.split_whitespace().nth(1).unwrap_or("w");
            (
                format!(
                    "FEN {fen} · {} to move · {legal} legal moves",
                    if turn == "b" { "Black" } else { "White" }
                ),
                None,
            )
        }
        "legal_moves" => match legal_moves_san(fen) {
            Ok(moves) => {
                let list: Vec<String> = moves.iter().take(60).map(|(san, _)| san.clone()).collect();
                (list.join(" "), None)
            }
            Err(error) => (format!("could not read the position: {error}"), None),
        },
        "analyze" => {
            let depth = arguments
                .get("depth")
                .and_then(|v| v.as_u64())
                .map(|v| v.min(30) as u32)
                .unwrap_or(depth)
                .clamp(1, 30);
            let analysed = chat_engine(engine, settings, fen).and_then(|engine| {
                engine
                    .analyse_lines(fen, depth, 1)
                    .map_err(|e| e.to_string())
            });
            match analysed {
                Ok(lines) => match lines.first() {
                    Some(line) => {
                        let score = line
                            .mate
                            .map(|m| format!("mate {m}"))
                            .or_else(|| line.score_cp.map(|c| format!("{:+.2}", c as f64 / 100.0)))
                            .unwrap_or_else(|| "?".into());
                        (
                            format!(
                                "best {} ({score}) · pv {}",
                                line.best_move,
                                line.pv.join(" ")
                            ),
                            None,
                        )
                    }
                    None => ("no analysis returned".into(), None),
                },
                Err(error) => (format!("engine unavailable: {error}"), None),
            }
        }
        "draw_arrow" => {
            let from = arguments.get("from").and_then(|v| v.as_str()).unwrap_or("");
            let to = arguments.get("to").and_then(|v| v.as_str()).unwrap_or("");
            if !square_ok(from) || !square_ok(to) {
                return ("invalid squares".into(), None);
            }
            (
                "arrow drawn".into(),
                Some(serde_json::json!({"kind":"arrow","from":from,"to":to,"color":color})),
            )
        }
        "draw_circle" => {
            let square = arguments
                .get("square")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !square_ok(square) {
                return ("invalid square".into(), None);
            }
            (
                "circle drawn".into(),
                Some(serde_json::json!({"kind":"circle","square":square,"color":color})),
            )
        }
        "clear_shapes" => (
            "shapes cleared".into(),
            Some(serde_json::json!({"kind":"clear"})),
        ),
        "play_move" => {
            let raw = arguments
                .get("move")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if raw.is_empty() {
                return ("no move given".into(), None);
            }
            let Ok((pos, mode)) = knightlm_core::state::parse_chess(fen) else {
                return ("the board position is invalid".into(), None);
            };
            let mv = if let Ok(uci) = UciMove::from_ascii(raw.as_bytes()) {
                uci.to_move(&pos).ok()
            } else {
                San::from_ascii(raw.as_bytes())
                    .ok()
                    .and_then(|san| san.to_move(&pos).ok())
            };
            match mv {
                Some(mv) if pos.is_legal(mv) => {
                    let san = SanPlus::from_move(pos.clone(), mv).to_string();
                    let uci = UciMove::from_move(mv, mode).to_string();
                    (
                        format!("played {san}"),
                        Some(serde_json::json!({"kind":"move","uci":uci,"san":san})),
                    )
                }
                _ => (format!("{raw} is not legal here"), None),
            }
        }
        other => (format!("unknown tool {other}"), None),
    }
}

/// Tool calls answered per model round; the rest of a longer list are dropped.
const MAX_TOOL_CALLS_PER_ROUND: usize = 8;

fn chat_with_tools(
    url: &str,
    message: &str,
    fen: &str,
    depth: u32,
    settings: &SettingsResponse,
) -> anyhow::Result<ChatReply> {
    let agent = crate::net::agent(crate::net::MODEL);
    let tools = chat_tools();
    let mut messages = vec![
        serde_json::json!({
            "role": "system",
            "content": "You are the KnightLM chess assistant. The board position is given as a FEN. Use the tools to read the position, run the engine, draw arrows/circles and play legal moves. Keep replies short; the board shows your actions automatically."
        }),
        serde_json::json!({ "role": "user", "content": message }),
    ];
    let mut actions = Vec::new();
    let mut used = Vec::new();
    let mut reply = String::new();
    for _ in 0..3 {
        let payload = serde_json::json!({
            "model": "knightlm",
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto",
            "temperature": 0.2,
            "fen": fen,
        });
        let mut response = agent.post(url).send_json(payload)?;
        let value: serde_json::Value = response.body_mut().read_json()?;
        // Plain-text servers that do not implement the OpenAI chat shape.
        if let Some(plain) = value.get("reply").and_then(|v| v.as_str()) {
            return Ok(ChatReply {
                reply: plain.to_owned(),
                actions,
                tools: used,
            });
        }
        let Some(choice) = value
            .get("choices")
            .and_then(|c| c.as_array())
            .and_then(|c| c.first())
        else {
            anyhow::bail!("model response has neither choices nor reply");
        };
        let msg = &choice["message"];
        if let Some(content) = msg.get("content").and_then(|v| v.as_str())
            && !content.trim().is_empty()
        {
            reply = content.trim().to_owned();
        }
        let mut calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        calls.truncate(MAX_TOOL_CALLS_PER_ROUND);
        if calls.is_empty() {
            return Ok(ChatReply {
                reply,
                actions,
                tools: used,
            });
        }
        messages.push(serde_json::json!({
            "role": "assistant",
            "content": msg.get("content").cloned().unwrap_or(serde_json::Value::Null),
            "tool_calls": calls,
        }));
        let mut engine: ChatEngine = None;
        for call in calls {
            let name = call["function"]["name"].as_str().unwrap_or_default();
            let raw_args = call["function"]["arguments"].as_str().unwrap_or("{}");
            let arguments: serde_json::Value =
                serde_json::from_str(raw_args).unwrap_or(serde_json::json!({}));
            let (result, action) =
                run_chat_tool(name, &arguments, fen, settings, depth, &mut engine);
            used.push(name.to_owned());
            if let Some(action) = action {
                actions.push(action);
            }
            messages.push(serde_json::json!({
                "role": "tool",
                "tool_call_id": call["id"].as_str().unwrap_or_default(),
                "content": result,
            }));
        }
    }
    Ok(ChatReply {
        reply,
        actions,
        tools: used,
    })
}

pub async fn chat(
    State(state): State<AppState>,
    Json(body): Json<ChatBody>,
) -> Result<Json<ChatReply>, ApiError> {
    let settings = effective(&state).await?;
    let url = settings
        .model_url
        .clone()
        .ok_or(ApiError::Unavailable("model URL is not set"))?;
    let fen = body
        .fen
        .clone()
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| knightlm_core::state::START_FEN.to_owned());
    let depth = body.depth.unwrap_or(settings.depth).clamp(1, 30);
    let message = body.message;
    let reply = tokio::task::spawn_blocking(move || {
        chat_with_tools(&url, &message, &fen, depth, &settings)
    })
    .await?
    // Every failure here is the model server's: unreachable, or an answer
    // that is not a chat reply.
    .map_err(|e| ApiError::Upstream(format!("the model did not answer: {e:#}")))?;
    Ok(Json(reply))
}
