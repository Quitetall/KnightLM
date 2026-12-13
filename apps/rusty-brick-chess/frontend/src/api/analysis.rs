//! Engine analysis, explorer, reports, chat and the engine console.

use super::*;

pub use rbc_wire::{
    AnalyzeBody, AnalyzeReply, Arrow, Circle, ClientAction, DockReply, EngineAnalysis, EngineLine,
    Engines, Explorer, GameOver, TablebaseReply,
};
pub use rbc_wire::{AnalyzedMove, EngineInfo, GameReport, LabelCounts, MoveLabel};
use rbc_wire::{
    CloudQuery, ConsoleCommand, ConsoleOutput, ConsoleStart, ConsoleStarted, DockChat, EngineTest,
    OpeningQuery, ReportQuery, ReportReply,
};

pub async fn ask_engines(body: &AnalyzeBody) -> Result<AnalyzeReply, String> {
    post("/api/analyze", body).json().await
}

/// The best line of the default engine (the variant engine for a variant).
pub async fn analyze(fen: &str, depth: u32, variant: &str) -> Result<EngineLine, String> {
    let body = AnalyzeBody {
        fen: fen.into(),
        variant: Some(variant.into()),
        depth: Some(depth),
        lines: Some(1),
        engines: Engines::Default,
    };
    ask_engines(&body)
        .await?
        .lines()?
        .into_iter()
        .next()
        .ok_or_else(|| crate::i18n::t(&super::page_lang(), "api.no_line").into())
}

pub async fn explore(fen: &str, source: Option<&str>) -> Result<Explorer, String> {
    let query = OpeningQuery {
        fen: fen.into(),
        variant: None,
        source: source.map(str::to_owned),
    };
    get_with("/api/openings", &query).json().await
}

pub async fn game_report(id: i64, depth: u32) -> Result<GameReport, String> {
    let query = ReportQuery { depth: Some(depth) };
    // A Review left before its report arrives stops the server's engine pass.
    let r: ReportReply =
        get_with_abort_on_drop(&format!("/api/games/{id}/report"), &query).await?;
    Ok(r.report)
}

pub async fn chat(fen: &str, message: &str) -> Result<DockReply, String> {
    let body = DockChat {
        message: message.into(),
        fen: Some(fen.into()),
        depth: None,
    };
    post("/api/chat", &body).json().await
}

pub async fn test_engine(path: &str) -> Result<EngineInfo, String> {
    post("/api/engines/test", &EngineTest { path: path.into() })
        .json()
        .await
}

pub async fn console_start(path: Option<&str>) -> Result<ConsoleStarted, String> {
    let body = ConsoleStart {
        path: path.map(str::to_owned),
    };
    post("/api/engine/console/start", &body).json().await
}

pub async fn console_command(command: &str, wait_ms: u64) -> Result<Vec<String>, String> {
    let body = ConsoleCommand {
        command: command.into(),
        wait_ms: Some(wait_ms),
    };
    let out: ConsoleOutput = post("/api/engine/console/command", &body).json().await?;
    Ok(out.output)
}

pub async fn console_stop() -> Result<(), String> {
    post_empty("/api/engine/console/stop").done().await
}

pub async fn tablebase(fen: &str, variant: &str) -> Result<TablebaseReply, String> {
    let query = OpeningQuery {
        fen: fen.into(),
        variant: Some(variant.into()),
        source: None,
    };
    get_with("/api/tablebase", &query).json().await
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
    let query = CloudQuery {
        fen: fen.trim().into(),
    };
    let value: Value = get_with("/api/cloud-eval", &query).json().await?;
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
