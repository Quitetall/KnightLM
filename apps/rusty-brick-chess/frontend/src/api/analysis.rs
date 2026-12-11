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
    post(
        "/api/analyze",
        &json!({ "fen": fen, "depth": depth, "variant": variant }),
    )
    .json()
    .await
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
    get(&url).json().await
}

/// How many moves the review gave each label.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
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
    let r: ReportResponse = get(&format!("/api/games/{id}/report?depth={depth}"))
        .json()
        .await?;
    Ok(r.report)
}

pub async fn engine_lines(
    fen: &str,
    depth: u32,
    lines: u32,
    variant: &str,
) -> Result<Vec<Analysis>, String> {
    get(&format!(
        "/api/analyze/lines?fen={}&depth={depth}&lines={lines}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .json()
    .await
}

pub async fn chat(fen: &str, message: &str) -> Result<ChatReply, String> {
    post("/api/chat", &json!({ "message": message, "fen": fen }))
        .json()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatReply {
    pub reply: String,
    #[serde(default)]
    pub actions: Vec<Value>,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineInfo {
    pub ok: bool,
    pub name: String,
    pub author: String,
    /// Only counted.
    pub options: Vec<serde::de::IgnoredAny>,
    pub error: Option<String>,
}

pub async fn test_engine(path: &str) -> Result<EngineInfo, String> {
    post("/api/engines/test", &json!({ "path": path }))
        .json()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConsoleStatus {
    pub name: String,
}

pub async fn console_start(path: Option<&str>) -> Result<ConsoleStatus, String> {
    post("/api/engine/console/start", &json!({ "path": path }))
        .json()
        .await
}

pub async fn console_command(command: &str, wait_ms: u64) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Output {
        output: Vec<String>,
    }
    let out: Output = post(
        "/api/engine/console/command",
        &json!({ "command": command, "wait_ms": wait_ms }),
    )
    .json()
    .await?;
    Ok(out.output)
}

pub async fn console_stop() -> Result<(), String> {
    post_empty("/api/engine/console/stop").done().await
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tablebase {
    pub wdl: String,
    pub best_move: Option<String>,
    pub pieces: usize,
    pub path: String,
}

pub async fn tablebase(fen: &str, variant: &str) -> Result<Tablebase, String> {
    get(&format!(
        "/api/tablebase?fen={}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .json()
    .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineAnalysis {
    pub name: String,
    pub lines: Vec<Analysis>,
    pub error: Option<String>,
}

pub async fn analyze_engines(
    fen: &str,
    depth: u32,
    lines: u32,
    variant: &str,
) -> Result<Vec<EngineAnalysis>, String> {
    get(&format!(
        "/api/analyze/engines?fen={}&depth={depth}&lines={lines}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .json()
    .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineMove {
    pub best_move: String,
    pub game_over: Option<String>,
}

pub async fn analyze_engine(fen: &str, depth: u32, engine: &str) -> Result<EngineMove, String> {
    post(
        "/api/analyze/engine",
        &json!({ "fen": fen, "depth": depth, "engine": engine }),
    )
    .json()
    .await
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
    let value: Value = get(&format!("/api/cloud-eval?fen={}", encode(fen.trim())))
        .json()
        .await?;
    if value.get("available").and_then(|v| v.as_bool()) == Some(false) {
        return Ok(CloudEval::default());
    }
    let pv = value
        .get("pvs")
        .and_then(|v| v.as_array())
        .and_then(|list| list.first())
        .cloned()
        .unwrap_or(Value::Null);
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
