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
        ),
        function(
            "list_boards",
            "List open workspaces and their boards with stable ids and revisions.",
            serde_json::json!({"type":"object","properties":{}})
        ),
        function(
            "get_board",
            "Read one board by id: title, FEN, revision, mutability and content.",
            serde_json::json!({"type":"object","properties":{"board_id":{"type":"string"}},"required":["board_id"]})
        ),
        function(
            "create_board",
            "Create a board in a workspace or study chapter.",
            serde_json::json!({"type":"object","properties":{"parent_kind":{"type":"string"},"parent_id":{"type":"string"},"title":{"type":"string"},"start_fen":{"type":"string"},"content_json":{"type":"string"}},"required":["parent_kind","parent_id","title","start_fen"]})
        ),
        function(
            "copy_board",
            "Copy a board (required when it is locked or published).",
            serde_json::json!({"type":"object","properties":{"board_id":{"type":"string"},"title":{"type":"string"}},"required":["board_id"]})
        ),
        function(
            "lock_board",
            "Lock a board so writes require a copy.",
            serde_json::json!({"type":"object","properties":{"board_id":{"type":"string"}},"required":["board_id"]})
        ),
        function(
            "unlock_board",
            "Unlock a board.",
            serde_json::json!({"type":"object","properties":{"board_id":{"type":"string"}},"required":["board_id"]})
        ),
        function(
            "list_studies",
            "List studies with ids, versions and lifecycle.",
            serde_json::json!({"type":"object","properties":{}})
        ),
        function(
            "get_study",
            "Read a study and its ordered chapters.",
            serde_json::json!({"type":"object","properties":{"study_id":{"type":"string"}},"required":["study_id"]})
        ),
        function(
            "create_study",
            "Create a study.",
            serde_json::json!({"type":"object","properties":{"title":{"type":"string"},"description_md":{"type":"string"}},"required":["title"]})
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

fn run_chat_tool(
    name: &str,
    arguments: &serde_json::Value,
    fen: &str,
    settings: &SettingsResponse,
    depth: u32,
    db: Option<&Db>,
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
                .map(|v| v as u32)
                .unwrap_or(depth)
                .clamp(1, 30);
            let analysed: Result<Vec<knightlm_engine::Analysis>, String> =
                match engine_for(settings, fen, "standard") {
                    Ok((path, options)) => knightlm_engine::Engine::spawn_with(&path, 30, options)
                        .and_then(|mut engine| engine.analyse_lines(fen, depth, 1))
                        .map_err(|e| e.to_string()),
                    Err(error) => Err(format!("{error:?}")),
                };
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
                Err(error) => (format!("engine unavailable: {error:?}"), None),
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
        "list_boards" => {
            let Some(db) = db else {
                return ("board storage is unavailable".into(), None);
            };
            let mut out = Vec::new();
            match db.workspaces(false) {
                Ok(workspaces) => {
                    for workspace in workspaces {
                        let boards = db.boards("workspace", &workspace.id).unwrap_or_default();
                        out.push(serde_json::json!({
                            "workspace": workspace,
                            "boards": boards,
                        }));
                    }
                    (serde_json::to_string(&out).unwrap_or_default(), None)
                }
                Err(error) => (format!("could not list boards: {error}"), None),
            }
        }
        "get_board" => {
            let Some(db) = db else {
                return ("board storage is unavailable".into(), None);
            };
            let id = arguments
                .get("board_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match db.board(id) {
                Ok(Some(board)) => (serde_json::to_string(&board).unwrap_or_default(), None),
                Ok(None) => (format!("board {id} not found"), None),
                Err(error) => (format!("could not read board: {error}"), None),
            }
        }
        "create_board" => {
            let Some(db) = db else {
                return ("board storage is unavailable".into(), None);
            };
            let parent_kind = arguments
                .get("parent_kind")
                .and_then(|v| v.as_str())
                .unwrap_or("workspace");
            let parent_id = arguments
                .get("parent_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let title = arguments
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Board");
            let start_fen = arguments
                .get("start_fen")
                .and_then(|v| v.as_str())
                .unwrap_or(fen);
            let content = arguments
                .get("content_json")
                .and_then(|v| v.as_str())
                .unwrap_or("{}");
            match db.create_board(
                parent_kind,
                parent_id,
                "analysis",
                title,
                start_fen,
                content,
            ) {
                Ok(board) => (
                    format!("created board {}", board.id),
                    Some(serde_json::json!({"kind":"board_created","board":board})),
                ),
                Err(error) => (format!("could not create board: {error}"), None),
            }
        }
        "copy_board" => {
            let Some(db) = db else {
                return ("board storage is unavailable".into(), None);
            };
            let id = arguments
                .get("board_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let title = arguments.get("title").and_then(|v| v.as_str());
            match db.copy_board(id, None, None, title) {
                Ok(board) => (
                    format!("copied to board {}", board.id),
                    Some(serde_json::json!({"kind":"board_created","board":board})),
                ),
                Err(error) => (format!("could not copy board: {error}"), None),
            }
        }
        "lock_board" | "unlock_board" => {
            let Some(db) = db else {
                return ("board storage is unavailable".into(), None);
            };
            let id = arguments
                .get("board_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let value = if name == "lock_board" {
                "locked"
            } else {
                "mutable"
            };
            match db.set_board_mutability(id, value) {
                Ok(board) => (format!("board {} is {value}", board.id), None),
                Err(error) => (format!("could not update board: {error}"), None),
            }
        }
        "list_studies" => {
            let Some(db) = db else {
                return ("study storage is unavailable".into(), None);
            };
            match db.studies() {
                Ok(studies) => (serde_json::to_string(&studies).unwrap_or_default(), None),
                Err(error) => (format!("could not list studies: {error}"), None),
            }
        }
        "get_study" => {
            let Some(db) = db else {
                return ("study storage is unavailable".into(), None);
            };
            let id = arguments
                .get("study_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match db.study(id) {
                Ok(Some(study)) => {
                    let chapters = db.chapters(id).unwrap_or_default();
                    (
                        serde_json::to_string(&serde_json::json!({
                            "study": study,
                            "chapters": chapters,
                        }))
                        .unwrap_or_default(),
                        None,
                    )
                }
                Ok(None) => (format!("study {id} not found"), None),
                Err(error) => (format!("could not read study: {error}"), None),
            }
        }
        "create_study" => {
            let Some(db) = db else {
                return ("study storage is unavailable".into(), None);
            };
            let title = arguments
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Study");
            let description = arguments
                .get("description_md")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match db.create_study(title, description) {
                Ok(study) => (
                    format!("created study {}", study.id),
                    Some(serde_json::json!({"kind":"study_created","study":study})),
                ),
                Err(error) => (format!("could not create study: {error}"), None),
            }
        }
        other => (format!("unknown tool {other}"), None),
    }
}

pub(crate) fn chat_with_tools(
    url: &str,
    message: &str,
    fen: &str,
    depth: u32,
    settings: &SettingsResponse,
    db: Option<Db>,
    target_board: Option<String>,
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
        let calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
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
        for call in calls {
            let name = call["function"]["name"].as_str().unwrap_or_default();
            let raw_args = call["function"]["arguments"].as_str().unwrap_or("{}");
            let arguments: serde_json::Value =
                serde_json::from_str(raw_args).unwrap_or(serde_json::json!({}));
            let _ = &target_board;
            let (result, action) =
                run_chat_tool(name, &arguments, fen, settings, depth, db.as_ref());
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
        .unwrap_or_else(|| "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_owned());
    let depth = body.depth.unwrap_or(settings.depth).clamp(1, 30);
    let message = body.message;
    let reply = tokio::task::spawn_blocking(move || {
        chat_with_tools(
            &url,
            &message,
            &fen,
            depth,
            &settings,
            Some(state.db.clone()),
            None,
        )
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(reply))
}
