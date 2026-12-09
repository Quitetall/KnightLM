use super::*;

#[derive(Deserialize)]
pub struct LinesQuery {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
    #[serde(default)]
    pub lines: Option<u32>,
}

pub async fn analyze_lines(
    State(state): State<AppState>,
    Query(q): Query<LinesQuery>,
) -> Result<Json<Vec<knightlm_engine::Analysis>>, ApiError> {
    let settings = effective(&state);
    let depth = q.depth.unwrap_or(settings.depth).clamp(1, 30);
    let lines = q.lines.unwrap_or(3).clamp(1, 8);
    let fen = q.fen;
    let variant = q.variant.unwrap_or_else(|| "standard".into());
    let (path, options) = engine_for(&settings, &fen, &variant)?;
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let mut engine = knightlm_engine::Engine::spawn_with(&path, 60, options)?;
        engine.analyse_lines(&fen, depth, lines)
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(out))
}

#[derive(Serialize)]
pub struct EngineAnalysis {
    pub name: String,
    pub path: String,
    pub lines: Vec<knightlm_engine::Analysis>,
    pub error: Option<String>,
}

pub async fn analyze_engines(
    State(state): State<AppState>,
    Query(q): Query<LinesQuery>,
) -> Result<Json<Vec<EngineAnalysis>>, ApiError> {
    let settings = effective(&state);
    let engines: Vec<EngineEntry> = settings.engines.iter().take(4).cloned().collect();
    if engines.is_empty() {
        return Err(ApiError::Unavailable(crate::engine_locate::NO_ENGINE));
    }
    let depth = q.depth.unwrap_or(settings.depth).clamp(1, 30);
    let lines = q.lines.unwrap_or(3).clamp(1, 8);
    let fen = q.fen;
    let variant = canonical_variant(q.variant.as_deref().unwrap_or("standard"));
    if variant_uci(&variant).is_some() && settings.variant_engine_path.is_none() {
        return Err(ApiError::Unavailable(
            "configure a variant-capable engine (e.g. Fairy-Stockfish)",
        ));
    }

    let engines: Vec<EngineEntry> = if variant_uci(&variant).is_some() {
        vec![EngineEntry {
            name: "Variant engine".into(),
            path: settings.variant_engine_path.clone().unwrap_or_default(),
            options: BTreeMap::new(),
        }]
    } else {
        settings.engines.iter().take(4).cloned().collect()
    };
    let out = tokio::task::spawn_blocking(move || {
        std::thread::scope(|scope| {
            let handles: Vec<_> = engines
                .iter()
                .map(|engine| {
                    let fen = fen.clone();
                    let mut options = engine_options(&settings, &fen, &variant);
                    apply_entry_options(&mut options, Some(engine));
                    scope.spawn(move || {
                        let result = knightlm_engine::Engine::spawn_with(&engine.path, 30, options)
                            .and_then(|mut e| e.analyse_lines(&fen, depth, lines));
                        (engine.clone(), result)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    let (engine, result) = handle.join().expect("engine thread");
                    match result {
                        Ok(lines) => EngineAnalysis {
                            name: engine.name,
                            path: engine.path,
                            lines,
                            error: None,
                        },
                        Err(e) => EngineAnalysis {
                            name: engine.name,
                            path: engine.path,
                            lines: Vec::new(),
                            error: Some(e.to_string()),
                        },
                    }
                })
                .collect::<Vec<_>>()
        })
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    pub depth: Option<u32>,
}

/// Replay a stored game, evaluate every position with Stockfish, and classify
/// the moves with Lichess labels + clean-room Expected Points V2.
pub async fn game_report(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<ReportResponse>, ApiError> {
    let game = state.db.get(id)?.ok_or(ApiError::NotFound)?;
    let settings = effective(&state);
    let variant = game.variant.clone().unwrap_or_else(|| "standard".into());
    let depth = q.depth.unwrap_or(settings.depth).clamp(1, 20);
    let (path, options) = engine_for(&settings, &game.fen, &variant)?;
    let (report, eval_rows) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let canonical = canonical_variant(&variant);
        let variant_type = knightlm_core::state::variant_for_name(&canonical);
        let mode = if variant_type == shakmaty::variant::Variant::Chess {
            if canonical == "chess960" {
                shakmaty::CastlingMode::Chess960
            } else {
                shakmaty::CastlingMode::Standard
            }
        } else {
            shakmaty::CastlingMode::Standard
        };
        let (mut pos, mode) =
            knightlm_core::state::parse_variant_fen(&game.fen, variant_type, mode)?;
        let white_first = pos.turn() == shakmaty::Color::White;
        let sans: Vec<String> = game.moves.split_whitespace().map(str::to_owned).collect();
        let mut ucis = Vec::new();
        let mut fens = vec![fen_of(&pos)];
        for san in &sans {
            let mv = SanPlus::from_ascii(san.as_bytes())?.san.to_move(&pos)?;
            ucis.push(UciMove::from_move(mv, mode).to_string());
            pos = pos.play(mv)?;
            fens.push(fen_of(&pos));
        }
        let mut engine = knightlm_engine::Engine::spawn_with(&path, 120, options)?;
        let mut evals = Vec::with_capacity(fens.len());
        for f in &fens {
            let terminal = knightlm_core::state::parse_variant_fen(f, variant_type, mode)
                .ok()
                .filter(|(pos, _)| pos.legal_moves().is_empty())
                .map(|(pos, _)| pos.is_checkmate());
            if let Some(mated) = terminal {
                // No move for the engine to play: mated (the side to move has lost)
                // or stalemated (a draw).
                evals.push(knightlm_engine::Analysis {
                    engine: String::new(),
                    version: String::new(),
                    depth,
                    best_move: "-".into(),
                    score_cp: (!mated).then_some(0),
                    mate: mated.then_some(0),
                    pv: Vec::new(),
                    nodes: None,
                    nps: None,
                    multipv: None,
                });
            } else {
                evals.push(engine.analyse(f, depth)?);
            }
        }
        let eval_rows: Vec<(i64, Option<i32>, Option<i32>)> = evals
            .iter()
            .enumerate()
            .map(|(i, a)| (i as i64, a.score_cp, a.mate))
            .collect();
        let mut inputs = Vec::with_capacity(sans.len());
        for i in 0..ucis.len() {
            inputs.push(MoveInput {
                san: sans[i].clone(),
                uci: ucis[i].clone(),
                eval_before: to_eval(&evals[i]),
                // The eval after the move is from the opponent's point of view. A
                // mated opponent (mate 0) has lost: for the mover that is a won
                // position, which negating mate 0 would not say.
                eval_after: if evals[i + 1].mate == Some(0) {
                    Eval::Mate(1)
                } else {
                    negate(to_eval(&evals[i + 1]))
                },
                best_move: Some(evals[i].best_move.clone()),
            });
        }
        Ok((
            brick_chess_analysis::analyze(
                &inputs,
                &AnalysisConfig {
                    white_first,
                    ..AnalysisConfig::default()
                },
            ),
            eval_rows,
        ))
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    state.db.save_evals(id, depth, &eval_rows)?;
    state
        .db
        .save_review(id, depth, &serde_json::to_string(&report)?)?;
    Ok(Json(ReportResponse { report }))
}

#[derive(Deserialize)]
pub struct AnalyzeBody {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
}

pub async fn analyze(
    State(state): State<AppState>,
    Json(body): Json<AnalyzeBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let settings = effective(&state);
    let depth = body.depth.unwrap_or(settings.depth).clamp(1, 30);
    let fen = body.fen;
    let variant = body.variant.unwrap_or_else(|| "standard".into());
    let (path, options) = engine_for(&settings, &fen, &variant)?;
    let analysis = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let mut engine = knightlm_engine::Engine::spawn_with(&path, 60, options)?;
        engine.analyse(&fen, depth)
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(serde_json::to_value(analysis)?))
}

#[derive(Deserialize)]
pub struct EngineMoveBody {
    pub fen: String,
    pub engine: String,
    #[serde(default)]
    pub depth: Option<u32>,
    #[serde(default)]
    pub variant: Option<String>,
}

#[derive(Serialize)]
pub struct EngineMove {
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub game_over: Option<String>,
}

fn game_over_for(fen: &str) -> Option<String> {
    let (pos, _) = knightlm_core::state::parse_chess(fen).ok()?;
    if pos.is_checkmate() {
        Some("checkmate".into())
    } else if pos.is_stalemate() {
        Some("stalemate".into())
    } else if pos.is_insufficient_material() {
        Some("insufficient material".into())
    } else if pos.legal_moves().is_empty() {
        Some("no legal moves".into())
    } else {
        None
    }
}

/// One move from a specific configured engine (engine-vs-engine matches).
pub async fn analyze_engine(
    State(state): State<AppState>,
    Json(body): Json<EngineMoveBody>,
) -> Result<Json<EngineMove>, ApiError> {
    let settings = effective(&state);
    let depth = body.depth.unwrap_or(settings.depth).clamp(1, 30);
    let variant = body.variant.unwrap_or_else(|| "standard".into());
    let entry = settings
        .engines
        .iter()
        .find(|e| e.path == body.engine || e.name == body.engine)
        .cloned()
        .ok_or_else(|| ApiError::BadRequest("unknown engine".into()))?;
    let game_over = game_over_for(&body.fen);
    if game_over.is_some() {
        return Ok(Json(EngineMove {
            best_move: String::new(),
            score_cp: None,
            mate: None,
            pv: Vec::new(),
            game_over,
        }));
    }
    let mut options = engine_options(&settings, &body.fen, &variant);
    apply_entry_options(&mut options, Some(&entry));
    let fen = body.fen.clone();
    let lines = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let mut engine = knightlm_engine::Engine::spawn_with(&entry.path, 60, options)?;
        engine.analyse_lines(&fen, depth, 1)
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    let best = lines
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("engine returned no analysis")))?;
    Ok(Json(EngineMove {
        best_move: best.best_move,
        score_cp: best.score_cp,
        mate: best.mate,
        pv: best.pv,
        game_over,
    }))
}

/// Stockfish's `UCI_Elo` range; other engines that honour the option clamp
/// it themselves.
pub(crate) const ENGINE_ELO_MIN: u32 = 1320;
pub(crate) const ENGINE_ELO_MAX: u32 = 3190;
/// Depth cap for a strength-limited opponent: a weakened engine gains
/// nothing from a deep search and should answer quickly.
const LIMITED_DEPTH: u32 = 14;

/// The `setoption` pairs that limit an engine to `elo`.
pub(crate) fn strength_options(elo: Option<u32>) -> Vec<(String, String)> {
    match elo {
        Some(elo) => vec![
            ("UCI_LimitStrength".into(), "true".into()),
            (
                "UCI_Elo".into(),
                elo.clamp(ENGINE_ELO_MIN, ENGINE_ELO_MAX).to_string(),
            ),
        ],
        None => Vec::new(),
    }
}

/// One move for an engine seat in a match: the named engine (or the default
/// one when `engine` is empty), limited to `elo` when given.
pub(crate) async fn engine_seat_move(
    state: &AppState,
    fen: &str,
    engine: &str,
    elo: Option<u32>,
) -> Result<String, ApiError> {
    let settings = effective(state);
    let (path, mut options) = if engine.trim().is_empty() {
        engine_for(&settings, fen, "standard")?
    } else {
        let entry = settings
            .engines
            .iter()
            .find(|e| e.path == engine || e.name == engine)
            .cloned()
            .ok_or_else(|| ApiError::BadRequest(format!("unknown engine {engine}")))?;
        let mut options = engine_options(&settings, fen, "standard");
        apply_entry_options(&mut options, Some(&entry));
        (entry.path, options)
    };
    // The seat's strength wins over any strength option the entry carries.
    options
        .extra
        .retain(|(name, _)| name != "UCI_LimitStrength" && name != "UCI_Elo");
    options.extra.extend(strength_options(elo));
    let depth = if elo.is_some() {
        settings.depth.clamp(1, LIMITED_DEPTH)
    } else {
        settings.depth.clamp(1, 30)
    };
    let fen = fen.to_string();
    let analysis = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let mut engine = knightlm_engine::Engine::spawn_with(&path, 60, options)?;
        engine.analyse(&fen, depth)
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(analysis.best_move)
}

#[derive(Deserialize)]
pub struct ReportBody {
    pub moves: Vec<brick_chess_analysis::MoveInput>,
    #[serde(default)]
    pub config: Option<brick_chess_analysis::AnalysisConfig>,
}

#[derive(Serialize)]
pub struct ReportResponse {
    pub report: brick_chess_analysis::GameReport,
}

pub async fn report(Json(body): Json<ReportBody>) -> Json<ReportResponse> {
    let config = body.config.unwrap_or_default();
    Json(ReportResponse {
        report: brick_chess_analysis::analyze(&body.moves, &config),
    })
}

/// The open tablebase, with the path it was opened from so a changed path
/// reopens rather than silently serving the old one.
type TablebaseSlot = Option<(String, Tablebase<Chess>)>;

static TABLEBASE: OnceLock<Mutex<TablebaseSlot>> = OnceLock::new();

#[derive(Serialize)]
pub struct TablebaseReply {
    pub wdl: String,
    pub best_move: Option<String>,
    pub pieces: usize,
    pub path: String,
}

pub async fn tablebase(
    State(state): State<AppState>,
    Query(q): Query<OpeningQuery>,
) -> Result<Json<TablebaseReply>, ApiError> {
    let path = effective(&state)
        .syzygy_path
        .ok_or(ApiError::Unavailable("syzygy path is not set"))?;
    let fen = q.fen;
    let variant_name = q.variant.as_deref().unwrap_or("standard");
    if canonical_variant(variant_name) != "standard" {
        return Err(ApiError::Unavailable(
            "tablebases are only supported for standard chess",
        ));
    }
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<TablebaseReply> {
        let mut guard = TABLEBASE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .expect("tablebase lock");
        let needs_load = guard
            .as_ref()
            .map(|(loaded, _)| loaded != &path)
            .unwrap_or(true);
        if needs_load {
            let mut tb = Tablebase::new();
            tb.add_directory(&path)?;
            *guard = Some((path.clone(), tb));
        }
        let tb = &guard.as_ref().expect("tablebase").1;
        let pos: Chess = Fen::from_ascii(fen.as_bytes())?.into_position(CastlingMode::Standard)?;
        let pieces = pos.board().occupied().count();
        let wdl = tb.probe_wdl_after_zeroing(&pos)?;
        let wdl = match wdl {
            shakmaty_syzygy::Wdl::Win => "win",
            shakmaty_syzygy::Wdl::CursedWin => "cursed-win",
            shakmaty_syzygy::Wdl::Draw => "draw",
            shakmaty_syzygy::Wdl::BlessedLoss => "blessed-loss",
            shakmaty_syzygy::Wdl::Loss => "loss",
        };
        let best = tb
            .best_move(&pos)?
            .map(|(mv, _)| UciMove::from_move(mv, CastlingMode::Standard).to_string());
        Ok(TablebaseReply {
            wdl: wdl.to_owned(),
            best_move: best,
            pieces,
            path,
        })
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CloudQuery {
    pub fen: String,
}

fn url_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Lichess cloud evaluation for a position (no key required).
pub async fn cloud_eval(Query(q): Query<CloudQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let url = format!(
        "https://lichess.org/api/cloud-eval?fen={}&multiPv=1",
        url_component(q.fen.trim())
    );
    let value = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let agent = ureq::Agent::new_with_defaults();
        match agent.get(&url).call() {
            Ok(mut response) => Ok(response.body_mut().read_json::<serde_json::Value>()?),
            Err(ureq::Error::StatusCode(404)) => Ok(serde_json::json!({ "available": false })),
            Err(error) => Err(error.into()),
        }
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct EngineTestBody {
    pub path: String,
}

pub async fn test_engine(Json(body): Json<EngineTestBody>) -> Json<crate::console::EngineInfo> {
    let info = tokio::task::spawn_blocking(move || crate::console::probe(&body.path))
        .await
        .unwrap_or_else(|e| crate::console::EngineInfo {
            ok: false,
            name: String::new(),
            author: String::new(),
            options: Vec::new(),
            error: Some(e.to_string()),
        });
    Json(info)
}

#[derive(Deserialize)]
pub struct ConsoleStartBody {
    #[serde(default)]
    pub path: Option<String>,
}

pub async fn console_start(
    State(state): State<AppState>,
    Json(body): Json<ConsoleStartBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let settings = effective(&state);
    let path = body
        .path
        .filter(|p| !p.trim().is_empty())
        .or_else(|| settings.engines.first().map(|e| e.path.clone()))
        .ok_or(ApiError::Unavailable("no engine is configured"))?;
    let slot = state.console.clone();
    let name = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        let mut guard = slot.lock().expect("console lock");
        if let Some(old) = guard.take() {
            old.stop();
        }
        let console = crate::console::Console::spawn(&path)?;
        let name = console.name.clone();
        *guard = Some(console);
        Ok(name)
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(serde_json::json!({
        "running": true,
        "name": if name.is_empty() { "engine".to_string() } else { name },
    })))
}

#[derive(Deserialize)]
pub struct ConsoleCommandBody {
    pub command: String,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

pub async fn console_command(
    State(state): State<AppState>,
    Json(body): Json<ConsoleCommandBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let slot = state.console.clone();
    let output = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<String>> {
        let mut guard = slot.lock().expect("console lock");
        let console = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("engine console is not running"))?;
        console.command(&body.command, body.wait_ms.unwrap_or(500))
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(serde_json::json!({ "output": output })))
}

pub async fn console_stop(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let slot = state.console.clone();
    tokio::task::spawn_blocking(move || {
        let mut guard = slot.lock().expect("console lock");
        if let Some(console) = guard.take() {
            console.stop();
        }
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?;
    Ok(Json(serde_json::json!({ "running": false })))
}

pub async fn console_status(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let guard = state.console.lock().expect("console lock");
    let (running, name) = match guard.as_ref() {
        Some(console) => (true, console.name.clone()),
        None => (false, String::new()),
    };
    Ok(Json(
        serde_json::json!({ "running": running, "name": name }),
    ))
}
