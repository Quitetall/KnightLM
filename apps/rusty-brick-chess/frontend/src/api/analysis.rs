//! Engine analysis, explorer, reports, chat and the engine console.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Analysis {
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub depth: u32,
    pub pv: Vec<String>,
    pub nodes: Option<u64>,
}

pub async fn analyze(fen: &str, depth: u32, variant: &str) -> Result<Analysis, String> {
    let resp = Request::post("/api/analyze")
        .json(&serde_json::json!({ "fen": fen, "depth": depth, "variant": variant }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Continuation {
    pub uci: String,
    pub san: String,
    pub games: i64,
    pub white: i64,
    pub draw: i64,
    pub black: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Explorer {
    pub eco: Option<String>,
    pub name: Option<String>,
    pub continuations: Vec<Continuation>,
}

pub async fn explore(fen: &str, source: Option<&str>) -> Result<Explorer, String> {
    let mut url = format!("/api/openings?fen={}", encode(fen));
    if let Some(source) = source {
        url.push_str(&format!("&source={}", encode(source)));
    }
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LabelCounts {
    pub best: usize,
    pub excellent: usize,
    pub good: usize,
    pub inaccuracy: usize,
    pub mistake: usize,
    pub blunder: usize,
}

/// The review's verdict on a move (Lichess's labels; it never says
/// "excellent", which the report's counts still carry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveLabel {
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
    /// No label yet, or one this version does not know. Shows as nothing.
    #[default]
    #[serde(other)]
    Unknown,
}

impl MoveLabel {
    pub fn is_error(self) -> bool {
        self == Self::Inaccuracy || self.is_serious()
    }

    pub fn is_serious(self) -> bool {
        matches!(self, Self::Mistake | Self::Blunder)
    }
}

/// The label as the stylesheet, exported reports and saved comments name it.
impl std::fmt::Display for MoveLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Best => "best",
            Self::Excellent => "excellent",
            Self::Good => "good",
            Self::Inaccuracy => "inaccuracy",
            Self::Mistake => "mistake",
            Self::Blunder => "blunder",
            Self::Unknown => "",
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AnalyzedMove {
    pub ply: usize,
    pub san: String,
    pub uci: String,
    pub lichess: MoveLabel,
    pub win_before: f64,
    pub win_after: f64,
    pub accuracy: f64,
    pub best_move: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameReport {
    pub moves: Vec<AnalyzedMove>,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub lichess_counts: LabelCounts,
    pub expected_points_counts: LabelCounts,
    /// Lichess labels of each side's moves (older servers send none).
    #[serde(default)]
    pub white_counts: LabelCounts,
    #[serde(default)]
    pub black_counts: LabelCounts,
}

#[derive(Deserialize)]
struct ReportResponse {
    report: GameReport,
}

pub async fn game_report(id: i64, depth: u32) -> Result<GameReport, String> {
    let resp = Request::get(&format!("/api/games/{id}/report?depth={depth}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    let r: ReportResponse = resp.json().await.map_err(|e| e.to_string())?;
    Ok(r.report)
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineLine {
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub depth: u32,
    pub pv: Vec<String>,
    pub multipv: Option<u16>,
}

pub async fn engine_lines(
    fen: &str,
    depth: u32,
    lines: u32,
    variant: &str,
) -> Result<Vec<EngineLine>, String> {
    let resp = Request::get(&format!(
        "/api/analyze/lines?fen={}&depth={depth}&lines={lines}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .send()
    .await
    .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn chat(fen: &str, message: &str) -> Result<ChatReply, String> {
    let resp = Request::post("/api/chat")
        .json(&serde_json::json!({ "message": message, "fen": fen }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    let r: ChatReply = resp.json().await.map_err(|e| e.to_string())?;
    Ok(r)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatReply {
    pub reply: String,
    #[serde(default)]
    pub actions: Vec<serde_json::Value>,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineOptionInfo {
    pub name: String,
    pub kind: String,
    pub default: Option<String>,
    pub min: Option<String>,
    pub max: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineInfo {
    pub ok: bool,
    pub name: String,
    pub author: String,
    pub options: Vec<EngineOptionInfo>,
    pub error: Option<String>,
}

pub async fn test_engine(path: &str) -> Result<EngineInfo, String> {
    let resp = Request::post("/api/engines/test")
        .json(&serde_json::json!({ "path": path }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConsoleStatus {
    pub running: bool,
    pub name: String,
}

pub async fn console_status() -> Result<ConsoleStatus, String> {
    let resp = Request::get("/api/engine/console/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn console_start(path: Option<&str>) -> Result<ConsoleStatus, String> {
    let resp = Request::post("/api/engine/console/start")
        .json(&serde_json::json!({ "path": path }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn console_command(command: &str, wait_ms: u64) -> Result<Vec<String>, String> {
    let resp = Request::post("/api/engine/console/command")
        .json(&serde_json::json!({ "command": command, "wait_ms": wait_ms }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    #[derive(Deserialize)]
    struct Output {
        output: Vec<String>,
    }
    let out: Output = resp.json().await.map_err(|e| e.to_string())?;
    Ok(out.output)
}

pub async fn console_stop() -> Result<(), String> {
    Request::post("/api/engine/console/stop")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tablebase {
    pub wdl: String,
    pub best_move: Option<String>,
    pub pieces: usize,
    pub path: String,
}

pub async fn tablebase(fen: &str, variant: &str) -> Result<Tablebase, String> {
    let resp = Request::get(&format!(
        "/api/tablebase?fen={}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .send()
    .await
    .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineAnalysis {
    pub name: String,
    pub path: String,
    pub lines: Vec<EngineLine>,
    pub error: Option<String>,
}

pub async fn analyze_engines(
    fen: &str,
    depth: u32,
    lines: u32,
    variant: &str,
) -> Result<Vec<EngineAnalysis>, String> {
    let resp = Request::get(&format!(
        "/api/analyze/engines?fen={}&depth={depth}&lines={lines}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .send()
    .await
    .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineMove {
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub game_over: Option<String>,
}

pub async fn analyze_engine(fen: &str, depth: u32, engine: &str) -> Result<EngineMove, String> {
    let resp = Request::post("/api/analyze/engine")
        .json(&serde_json::json!({ "fen": fen, "depth": depth, "engine": engine }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CloudEval {
    #[serde(default)]
    pub available: bool,
    pub depth: Option<u32>,
    pub knodes: Option<u64>,
    pub cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
}

pub async fn cloud_eval(fen: &str) -> Result<CloudEval, String> {
    let resp = Request::get(&format!("/api/cloud-eval?fen={}", encode(fen.trim())))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let resp = checked(resp).await?;
    let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if value.get("available").and_then(|v| v.as_bool()) == Some(false) {
        return Ok(CloudEval::default());
    }
    let pv = value
        .get("pvs")
        .and_then(|v| v.as_array())
        .and_then(|list| list.first())
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    Ok(CloudEval {
        available: true,
        depth: value
            .get("depth")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32),
        knodes: value.get("knodes").and_then(|v| v.as_u64()),
        cp: pv.get("cp").and_then(|v| v.as_i64()).map(|v| v as i32),
        mate: pv.get("mate").and_then(|v| v.as_i64()).map(|v| v as i32),
        pv: pv
            .get("moves")
            .and_then(|v| v.as_str())
            .map(|moves| moves.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}
