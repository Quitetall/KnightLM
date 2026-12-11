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

/// Which engines answer: the default one (the variant engine for a variant),
/// every configured one, or one by its name or path.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engines<'a> {
    Default,
    All,
    Named(&'a str),
}

/// A position, and what to ask the engines about it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AnalyzeBody<'a> {
    pub fen: &'a str,
    pub variant: &'a str,
    pub depth: u32,
    pub lines: u32,
    pub engines: Engines<'a>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EngineAnalysis {
    pub name: String,
    pub lines: Vec<Analysis>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AnalyzeReply {
    /// Why the game is over; with no move left, no engine was asked.
    pub game_over: Option<String>,
    pub engines: Vec<EngineAnalysis>,
}

impl AnalyzeReply {
    /// Each engine's answer, or why no engine was asked.
    pub fn answers(self) -> Result<Vec<EngineAnalysis>, String> {
        match self.game_over {
            Some(over) if self.engines.is_empty() => Err(format!(
                "The game is over ({over}): there is nothing to analyse."
            )),
            _ => Ok(self.engines),
        }
    }

    /// The one engine's lines, or why there are none.
    pub fn lines(self) -> Result<Vec<Analysis>, String> {
        let engine = self
            .answers()?
            .into_iter()
            .next()
            .ok_or("No engine answered.")?;
        match engine.error {
            Some(error) => Err(error),
            None => Ok(engine.lines),
        }
    }
}

pub async fn ask_engines(body: &AnalyzeBody<'_>) -> Result<AnalyzeReply, String> {
    post("/api/analyze", body).json().await
}

/// The best line of the default engine (the variant engine for a variant).
pub async fn analyze(fen: &str, depth: u32, variant: &str) -> Result<Analysis, String> {
    let body = AnalyzeBody {
        fen,
        variant,
        depth,
        lines: 1,
        engines: Engines::Default,
    };
    ask_engines(&body)
        .await?
        .lines()?
        .into_iter()
        .next()
        .ok_or_else(|| "The engine returned no line.".into())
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

#[cfg(test)]
mod tests {
    use super::{AnalyzeBody, AnalyzeReply, Engines};
    use serde_json::json;

    fn reply(value: serde_json::Value) -> AnalyzeReply {
        serde_json::from_value(value).expect("the server's reply")
    }

    fn line(best_move: &str) -> serde_json::Value {
        json!({"engine": "SF", "version": "SF", "depth": 5, "best_move": best_move,
               "score_cp": 20, "mate": null, "pv": [best_move], "nodes": 100, "nps": null})
    }

    #[test]
    fn the_body_names_its_engines_as_the_server_reads_them() {
        let body = |engines| AnalyzeBody {
            fen: "8/8/8/8/8/8/8/K6k w - - 0 1",
            variant: "standard",
            depth: 5,
            lines: 3,
            engines,
        };
        assert_eq!(
            serde_json::to_value(body(Engines::Default)).unwrap(),
            json!({"fen": "8/8/8/8/8/8/8/K6k w - - 0 1", "variant": "standard",
                   "depth": 5, "lines": 3, "engines": "default"})
        );
        assert_eq!(
            serde_json::to_value(body(Engines::All)).unwrap()["engines"],
            "all"
        );
        assert_eq!(
            serde_json::to_value(body(Engines::Named("/bin/sf"))).unwrap()["engines"],
            json!({"named": "/bin/sf"})
        );
    }

    /// A game with no move left reads as it always has in the status line.
    #[test]
    fn a_finished_game_is_the_error_and_too_little_material_is_not() {
        let mated = reply(json!({"game_over": "checkmate", "engines": []}));
        assert_eq!(
            mated.lines().unwrap_err(),
            "The game is over (checkmate): there is nothing to analyse."
        );
        let mated = reply(json!({"game_over": "checkmate", "engines": []}));
        assert!(mated.answers().is_err());
        let bare_kings = reply(json!({"game_over": "insufficient material", "engines": [
            {"name": "SF", "path": "/bin/sf", "lines": [line("a1b1")], "error": null}
        ]}));
        assert_eq!(bare_kings.lines().unwrap()[0].best_move, "a1b1");
    }

    #[test]
    fn an_engines_failure_is_the_error() {
        let failed = reply(json!({"game_over": null, "engines": [
            {"name": "SF", "path": "/bin/sf", "lines": [], "error": "spawn /bin/sf"}
        ]}));
        assert_eq!(failed.lines().unwrap_err(), "spawn /bin/sf");
        let answered = reply(json!({"game_over": null, "engines": [
            {"name": "A", "path": "/a", "lines": [], "error": "spawn /a"},
            {"name": "B", "path": "/b", "lines": [line("e2e4")], "error": null}
        ]}));
        let answers = answered.answers().unwrap();
        assert_eq!(answers[0].error.as_deref(), Some("spawn /a"));
        assert_eq!(answers[1].lines[0].best_move, "e2e4");
    }
}
