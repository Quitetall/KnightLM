use super::*;
use rbc_ai::reads::{Engine, EngineLine};

#[derive(Deserialize)]
pub struct ChatBody {
    pub message: String,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
}

/// The engine a dock turn analyses with. Each analysis starts it in an engine
/// slot and quits it before the slot goes back, so no slot is held while the
/// model writes its next reply.
struct SlotEngine {
    /// The engine and its options, or why there is none for this position.
    setup: Result<(String, knightlm_engine::EngineOptions), String>,
    name: std::cell::RefCell<String>,
}

impl Engine for SlotEngine {
    fn analyse(&self, fen: &str, depth: u32) -> Result<EngineLine, String> {
        let (path, options) = self.setup.as_ref().map_err(Clone::clone)?;
        // A dock turn runs on a blocking thread, where waiting for a slot is allowed.
        let _slot = tokio::runtime::Handle::current()
            .block_on(ENGINES.acquire())
            .map_err(|e| e.to_string())?;
        // Started after the slot is taken, so it has quit before the slot is free.
        let engine = crate::ai_host::LocalEngine::spawn(path, options.clone())
            .map_err(|e| format!("the engine could not start: {e:#}"))?;
        *self.name.borrow_mut() = engine.fingerprint();
        engine.analyse(fen, depth)
    }

    fn fingerprint(&self) -> String {
        self.name.borrow().clone()
    }
}

/// `POST /api/chat`: one turn of the Analysis dock.
pub async fn chat(
    State(state): State<AppState>,
    Json(body): Json<ChatBody>,
) -> Result<Json<rbc_ai::analysis_dock::Reply>, ApiError> {
    let settings = effective(&state).await?;
    let url = settings
        .model_url
        .clone()
        .ok_or(ApiError::Unavailable("model URL is not set"))?;
    let fen = body
        .fen
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| knightlm_core::state::START_FEN.to_owned());
    let depth = body.depth.unwrap_or(settings.depth).clamp(1, 30);
    let engine = SlotEngine {
        setup: engine_for(&settings, &fen, "standard", None).map_err(|error| match error {
            ApiError::BadRequest(message) => message,
            ApiError::Unavailable(message) => message.to_owned(),
            other => format!("{other:?}"),
        }),
        name: Default::default(),
    };
    let model = rbc_ai::protocol::ModelRef::new("openai_compatible", "knightlm");
    let reply = blocking(move || {
        let provider = rbc_ai::provider::OpenAiProvider::new(
            rbc_ai::provider::ProviderConfig::openai_compatible(
                &url,
                &model.provider,
                &model.model,
            ),
        )?;
        rbc_ai::analysis_dock::turn(&provider, model, &engine, &fen, depth, &body.message)
    })
    .await?
    // Every failure here is the model server's: unreachable, or an answer
    // that is not a chat reply.
    .map_err(|e| ApiError::Upstream(format!("the model did not answer: {}", e.message)))?;
    Ok(Json(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// A model server that asks for `calls` and, once their answers are back,
    /// says "done".
    async fn model_asking_for(calls: serde_json::Value) -> String {
        let model = move |Json(request): Json<serde_json::Value>| {
            let calls = calls.clone();
            async move {
                let answered = request["messages"]
                    .as_array()
                    .is_some_and(|messages| messages.iter().any(|m| m["role"] == "tool"));
                Json(if answered {
                    serde_json::json!({"choices": [{"message": {"content": "done"}, "finish_reason": "stop"}]})
                } else {
                    serde_json::json!({"choices": [{"message": {"tool_calls": calls}, "finish_reason": "tool_calls"}]})
                })
            }
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(model));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        url
    }

    fn tool_call(name: &str, arguments: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "id": name,
            "type": "function",
            "function": {"name": name, "arguments": arguments.to_string()}
        })
    }

    async fn ask_dock(state: &AppState, fen: &str) -> (StatusCode, serde_json::Value) {
        let request = axum::http::Request::post("/api/chat")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(
                serde_json::json!({"message": "Analyse", "fen": fen}).to_string(),
            ))
            .unwrap();
        let response = crate::router(state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    fn state_with_model(url: String) -> AppState {
        AppState {
            model_url: Some(url),
            ..AppState::new(
                Db::open_memory().unwrap(),
                std::env::temp_dir(),
                std::env::temp_dir(),
            )
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_docks_drawings_and_move_reach_the_board_as_actions() {
        let url = model_asking_for(serde_json::json!([
            tool_call(
                "draw_arrow",
                serde_json::json!({"from": "e2", "to": "e4", "color": "green"})
            ),
            tool_call(
                "draw_circle",
                serde_json::json!({"square": "f3", "color": "blue"})
            ),
            tool_call("clear_shapes", serde_json::json!({})),
            tool_call("play_move", serde_json::json!({"move": "e4"})),
        ]))
        .await;
        let state = state_with_model(url);
        let (status, reply) = ask_dock(&state, knightlm_core::state::START_FEN).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        assert_eq!(
            reply,
            serde_json::json!({
                "reply": "done",
                "actions": [
                    {"kind": "arrow", "from": "e2", "to": "e4", "color": "green"},
                    {"kind": "circle", "square": "f3", "color": "blue"},
                    {"kind": "clear"},
                    {"kind": "move", "uci": "e2e4", "san": "e4"},
                ],
                "tools": ["draw_arrow", "draw_circle", "clear_shapes", "play_move"],
            })
        );
    }

    /// The Assistant's board tools write stored boards and need a person's
    /// approval in a chat; the dock can show neither, and cannot reach them.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stored_board_write_asked_from_the_dock_changes_nothing() {
        let db = Db::open_memory().unwrap();
        let workspace = db.create_workspace("Analysis", "analysis").unwrap();
        let board = db
            .create_board(
                "workspace",
                &workspace.id,
                "analysis",
                "Board 1",
                knightlm_core::state::START_FEN,
                "",
            )
            .unwrap();
        let url = model_asking_for(serde_json::json!([
            tool_call(
                "play_move",
                serde_json::json!({"board_id": board.id, "move": "e4", "expected_revision": board.revision})
            ),
            tool_call(
                "write_note",
                serde_json::json!({"board_id": board.id, "markdown": "x", "expected_revision": board.revision})
            ),
        ]))
        .await;
        let state = AppState {
            db: db.clone(),
            ..state_with_model(url)
        };
        let (status, reply) = ask_dock(&state, knightlm_core::state::START_FEN).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        assert_eq!(reply["actions"], serde_json::json!([]));
        assert_eq!(
            reply["tools"],
            serde_json::json!(["play_move", "write_note"])
        );
        let after = db.board(&board.id).unwrap().unwrap();
        assert_eq!(
            (after.revision, after.content_json),
            (board.revision, board.content_json)
        );
        assert!(db.ai_approvals("pending").unwrap().is_empty());
    }
}
