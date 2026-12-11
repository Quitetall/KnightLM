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

/// The deepest search an engine is asked for, and the most lines.
const MAX_DEPTH: u32 = 30;
const MAX_LINES: u32 = 8;
/// Seconds an engine gets to start, and then to finish one search.
const SEARCH_TIMEOUT_S: u64 = 60;

/// The depth to search: the one asked for, else the saved one.
fn depth(settings: &SettingsResponse, asked: Option<u32>) -> u32 {
    asked.unwrap_or(settings.depth).clamp(1, MAX_DEPTH)
}

/// An engine chosen to answer, and the options it starts with.
struct Chosen {
    name: String,
    path: String,
    options: knightlm_engine::EngineOptions,
}

/// The configured engine called `name`, by its name or its path.
fn configured<'a>(settings: &'a SettingsResponse, name: &str) -> Result<&'a EngineEntry, ApiError> {
    settings
        .engines
        .iter()
        .find(|e| e.path == name || e.name == name)
        .ok_or_else(|| ApiError::BadRequest(format!("unknown engine {name}")))
}

/// The engine that answers about `fen`: `entry`, else the variant engine for a
/// variant and the default engine for chess. `variant` is normalized.
fn choose(
    settings: &SettingsResponse,
    fen: &str,
    variant: &str,
    entry: Option<&EngineEntry>,
) -> Result<Chosen, ApiError> {
    let (path, options) = engine_for(settings, fen, variant, entry)?;
    let name = match entry {
        Some(entry) => entry.name.clone(),
        None if variant_uci(variant).is_some() => "Variant engine".into(),
        None => settings
            .engines
            .iter()
            .find(|e| e.path == path)
            .map_or("Engine", |e| e.name.as_str())
            .into(),
    };
    Ok(Chosen {
        name,
        path,
        options,
    })
}

/// `lines` lines from `engine` at `depth`, in an engine slot. One line is the
/// engine's own `bestmove`: a strength-limited engine prints its best line and
/// plays a weaker move.
async fn search(
    engine: &Chosen,
    fen: String,
    depth: u32,
    lines: u32,
) -> anyhow::Result<Vec<knightlm_engine::Analysis>> {
    run_engine(
        engine.path.clone(),
        SEARCH_TIMEOUT_S,
        engine.options.clone(),
        move |engine| {
            if lines == 1 {
                Ok(vec![engine.analyse(&fen, depth)?])
            } else {
                engine.analyse_lines(&fen, depth, lines)
            }
        },
    )
    .await
}

/// Each engine's lines, in the order given. The searches take their slots
/// in turn and run at once as slots allow; an engine that fails costs only its
/// own entry.
async fn answers(
    engines: Vec<Chosen>,
    fen: String,
    depth: u32,
    lines: u32,
) -> Result<Vec<EngineAnalysis>, ApiError> {
    let mut searches = tokio::task::JoinSet::new();
    for (index, engine) in engines.into_iter().enumerate() {
        let fen = fen.clone();
        searches.spawn(async move {
            let (lines, error) = match search(&engine, fen, depth, lines).await {
                Ok(lines) => (lines, None),
                Err(error) => (Vec::new(), Some(error.to_string())),
            };
            let answer = EngineAnalysis {
                name: engine.name,
                path: engine.path,
                lines,
                error,
            };
            (index, answer)
        });
    }
    let mut answers = Vec::with_capacity(searches.len());
    while let Some(answer) = searches.join_next().await {
        answers.push(answer?);
    }
    answers.sort_by_key(|(index, _)| *index);
    Ok(answers.into_iter().map(|(_, answer)| answer).collect())
}

/// Why the game is over in `pos`, if it is.
fn game_over(pos: &Chess) -> Option<String> {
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

pub async fn analyze_lines(
    State(state): State<AppState>,
    Query(q): Query<LinesQuery>,
) -> Result<Json<Vec<knightlm_engine::Analysis>>, ApiError> {
    let settings = effective(&state).await?;
    let variant = rbc_db::normalize_variant(q.variant.as_deref());
    let engine = choose(&settings, &q.fen, &variant, None)?;
    let depth = depth(&settings, q.depth);
    let lines = q.lines.unwrap_or(3).clamp(1, MAX_LINES);
    Ok(Json(search(&engine, q.fen, depth, lines).await?))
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
    let settings = effective(&state).await?;
    let variant = rbc_db::normalize_variant(q.variant.as_deref());
    // A variant has one engine that plays it; chess has every configured one.
    let entries: Vec<Option<&EngineEntry>> = if variant_uci(&variant).is_some() {
        vec![None]
    } else {
        settings
            .engines
            .iter()
            .take(ENGINE_SLOTS)
            .map(Some)
            .collect()
    };
    if entries.is_empty() {
        return Err(ApiError::Unavailable(crate::engine_locate::NO_ENGINE));
    }
    let engines = entries
        .into_iter()
        .map(|entry| choose(&settings, &q.fen, &variant, entry))
        .collect::<Result<_, _>>()?;
    let depth = depth(&settings, q.depth);
    let lines = q.lines.unwrap_or(3).clamp(1, MAX_LINES);
    Ok(Json(answers(engines, q.fen, depth, lines).await?))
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
    let game = state
        .with_db(move |db| db.get(id))
        .await?
        .ok_or(ApiError::NotFound)?;
    let settings = effective(&state).await?;
    let variant = rbc_db::normalize_variant(game.variant.as_deref());
    let depth = q.depth.unwrap_or(settings.depth).clamp(1, 20);
    let (path, options) = engine_for(&settings, &game.fen, &variant, None)?;
    let (start, moves) = (game.fen.clone(), game.moves.clone());
    let (report, eval_rows) = engine_task(move || {
        let variant_type = knightlm_core::state::variant_for_name(&variant);
        let mode = if variant_type == shakmaty::variant::Variant::Chess {
            if variant == "chess960" {
                shakmaty::CastlingMode::Chess960
            } else {
                shakmaty::CastlingMode::Standard
            }
        } else {
            shakmaty::CastlingMode::Standard
        };
        let (mut pos, mode) = knightlm_core::state::parse_variant_fen(&start, variant_type, mode)?;
        let white_first = pos.turn() == shakmaty::Color::White;
        let sans: Vec<String> = moves.split_whitespace().map(str::to_owned).collect();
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
    .await?;
    let report_json = serde_json::to_string(&report)?;
    let kept = state
        .with_db(move |db| db.save_report_if(&game, depth, &eval_rows, &report_json))
        .await?;
    if !kept {
        return Err(ApiError::Conflict(
            "The game changed while it was being reviewed, so the review was not kept. \
             Review it again."
                .into(),
        ));
    }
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
    let settings = effective(&state).await?;
    let variant = rbc_db::normalize_variant(body.variant.as_deref());
    let engine = choose(&settings, &body.fen, &variant, None)?;
    let depth = depth(&settings, body.depth);
    let best = search(&engine, body.fen, depth, 1)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("engine returned no analysis")))?;
    Ok(Json(serde_json::to_value(best)?))
}

#[derive(Deserialize)]
pub struct EngineMoveBody {
    pub fen: String,
    pub engine: String,
    #[serde(default)]
    pub depth: Option<u32>,
}

#[derive(Serialize)]
pub struct EngineMove {
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub game_over: Option<String>,
}

/// One move from a specific configured engine (engine-vs-engine matches).
pub async fn analyze_engine(
    State(state): State<AppState>,
    Json(body): Json<EngineMoveBody>,
) -> Result<Json<EngineMove>, ApiError> {
    let settings = effective(&state).await?;
    let entry = configured(&settings, &body.engine)?;
    let game_over = knightlm_core::state::parse_chess(&body.fen)
        .ok()
        .and_then(|(pos, _)| game_over(&pos));
    if game_over.is_some() {
        return Ok(Json(EngineMove {
            best_move: String::new(),
            score_cp: None,
            mate: None,
            pv: Vec::new(),
            game_over,
        }));
    }
    let engine = choose(&settings, &body.fen, "standard", Some(entry))?;
    let depth = depth(&settings, body.depth);
    let best = search(&engine, body.fen, depth, 1)
        .await?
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
    let settings = effective(state).await?;
    let entry = (!engine.trim().is_empty())
        .then(|| configured(&settings, engine))
        .transpose()?;
    let mut chosen = choose(&settings, fen, "standard", entry)?;
    // The seat's strength wins over any strength option the entry carries.
    chosen
        .options
        .extra
        .retain(|(name, _)| name != "UCI_LimitStrength" && name != "UCI_Elo");
    chosen.options.extra.extend(strength_options(elo));
    let depth = match elo {
        Some(_) => depth(&settings, None).min(LIMITED_DEPTH),
        None => depth(&settings, None),
    };
    let best = search(&chosen, fen.to_owned(), depth, 1).await?;
    Ok(best
        .into_iter()
        .next()
        .map(|line| line.best_move)
        .unwrap_or_default())
}

#[derive(Serialize)]
pub struct ReportResponse {
    pub report: brick_chess_analysis::GameReport,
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
        .await?
        .syzygy_path
        .ok_or(ApiError::Unavailable("syzygy path is not set"))?;
    if rbc_db::normalize_variant(q.variant.as_deref()) != "standard" {
        return Err(ApiError::Unavailable(
            "tablebases are only supported for standard chess",
        ));
    }
    let pos: Chess = Fen::from_ascii(q.fen.trim().as_bytes())
        .ok()
        .and_then(|fen| fen.into_position(CastlingMode::Standard).ok())
        .ok_or_else(|| ApiError::BadRequest("That is not a valid FEN.".into()))?;
    let pieces = pos.board().occupied().count();
    if pieces > 7 {
        return Err(ApiError::BadRequest(
            "Tablebases cover positions of at most 7 pieces.".into(),
        ));
    }
    let out = tokio::task::spawn_blocking(move || -> Result<TablebaseReply, ApiError> {
        let mut guard = lock(TABLEBASE.get_or_init(|| Mutex::new(None)));
        if guard.as_ref().is_none_or(|(loaded, _)| loaded != &path) {
            let mut tb = Tablebase::new();
            tb.add_directory(&path)
                .map_err(|_| ApiError::Unavailable("the syzygy path could not be read"))?;
            *guard = Some((path.clone(), tb));
        }
        let tb = &guard.as_ref().expect("tablebase").1;
        let refused = |error: shakmaty_syzygy::SyzygyError| match error {
            shakmaty_syzygy::SyzygyError::MissingTable { .. } => {
                ApiError::Unavailable("no tablebase file on the syzygy path covers this position")
            }
            shakmaty_syzygy::SyzygyError::Castling => ApiError::BadRequest(
                "Tablebases do not cover positions where castling is still possible.".into(),
            ),
            other => ApiError::Internal(other.into()),
        };
        let wdl = match tb.probe_wdl_after_zeroing(&pos).map_err(refused)? {
            shakmaty_syzygy::Wdl::Win => "win",
            shakmaty_syzygy::Wdl::CursedWin => "cursed-win",
            shakmaty_syzygy::Wdl::Draw => "draw",
            shakmaty_syzygy::Wdl::BlessedLoss => "blessed-loss",
            shakmaty_syzygy::Wdl::Loss => "loss",
        };
        let best = tb
            .best_move(&pos)
            .map_err(refused)?
            .map(|(mv, _)| UciMove::from_move(mv, CastlingMode::Standard).to_string());
        Ok(TablebaseReply {
            wdl: wdl.to_owned(),
            best_move: best,
            pieces,
            path,
        })
    })
    .await??;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CloudQuery {
    pub fen: String,
}

/// Lichess cloud evaluation for a position (no key required).
pub async fn cloud_eval(Query(q): Query<CloudQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let url = format!(
        "https://lichess.org/api/cloud-eval?fen={}&multiPv=1",
        crate::net::url_component(q.fen.trim())
    );
    let value = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let agent = crate::net::agent(crate::net::LOOKUP);
        match agent.get(&url).call() {
            Ok(mut response) => Ok(response.body_mut().read_json::<serde_json::Value>()?),
            Err(ureq::Error::StatusCode(404)) => Ok(serde_json::json!({ "available": false })),
            Err(error) => Err(error.into()),
        }
    })
    .await??;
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
    let settings = effective(&state).await?;
    let path = body
        .path
        .filter(|p| !p.trim().is_empty())
        .or_else(|| settings.engines.first().map(|e| e.path.clone()))
        .ok_or(ApiError::Unavailable("no engine is configured"))?;
    let slot = state.console.clone();
    let name = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        let mut guard = lock(&slot);
        if let Some(old) = guard.take() {
            old.stop();
        }
        let console = crate::console::Console::spawn(&path)?;
        let name = console.name.clone();
        *guard = Some(console);
        Ok(name)
    })
    .await??;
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
        let mut guard = lock(&slot);
        let console = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("engine console is not running"))?;
        console.command(&body.command, body.wait_ms.unwrap_or(500))
    })
    .await??;
    Ok(Json(serde_json::json!({ "output": output })))
}

pub async fn console_stop(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let slot = state.console.clone();
    tokio::task::spawn_blocking(move || {
        let mut guard = lock(&slot);
        if let Some(console) = guard.take() {
            console.stop();
        }
    })
    .await?;
    Ok(Json(serde_json::json!({ "running": false })))
}
