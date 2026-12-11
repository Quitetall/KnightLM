//! Engine analysis of one position: `POST /api/analyze`.

use serde::{Deserialize, Serialize};

/// Which engines answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engines {
    /// The default engine, or the variant engine for a variant.
    #[default]
    Default,
    /// Every configured engine, or the variant engine alone for a variant.
    All,
    /// One configured engine, by its name or its path.
    Named(String),
}

/// A position, and what to ask the engines about it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeBody {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    /// The saved depth when absent.
    #[serde(default)]
    pub depth: Option<u32>,
    /// One line when absent.
    #[serde(default)]
    pub lines: Option<u32>,
    #[serde(default)]
    pub engines: Engines,
}

/// Why a game is over, in standard chess and Chess960. The words are the
/// ones the status line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameOver {
    #[serde(rename = "checkmate")]
    Checkmate,
    #[serde(rename = "stalemate")]
    Stalemate,
    #[serde(rename = "insufficient material")]
    InsufficientMaterial,
    #[serde(rename = "no legal moves")]
    NoLegalMoves,
}

impl GameOver {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checkmate => "checkmate",
            Self::Stalemate => "stalemate",
            Self::InsufficientMaterial => "insufficient material",
            Self::NoLegalMoves => "no legal moves",
        }
    }
}

impl std::fmt::Display for GameOver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeReply {
    /// Why the game is over. With no move left no engine is asked; with too
    /// little material to mate, they are.
    pub game_over: Option<GameOver>,
    /// One entry per engine asked, in the order of the settings.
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
    pub fn lines(self) -> Result<Vec<EngineLine>, String> {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineAnalysis {
    pub name: String,
    pub path: String,
    pub lines: Vec<EngineLine>,
    pub error: Option<String>,
}

/// One line an engine found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineLine {
    pub engine: String,
    pub version: String,
    pub depth: u32,
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipv: Option<u16>,
}

/// `GET /api/cloud-eval`: the position Lichess's cloud evaluation is asked
/// about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudQuery {
    pub fen: String,
}

/// `GET /api/tablebase`: the Syzygy verdict for a position of at most seven
/// pieces.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TablebaseReply {
    pub wdl: String,
    pub best_move: Option<String>,
    pub pieces: usize,
    /// The folder the tables were read from.
    pub path: String,
}

#[cfg(test)]
mod tests {
    use super::{AnalyzeBody, AnalyzeReply, Engines, GameOver};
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
            fen: "8/8/8/8/8/8/8/K6k w - - 0 1".into(),
            variant: Some("standard".into()),
            depth: Some(5),
            lines: Some(3),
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
            serde_json::to_value(body(Engines::Named("/bin/sf".into()))).unwrap()["engines"],
            json!({"named": "/bin/sf"})
        );
    }

    /// The reasons keep the words the reply has always carried.
    #[test]
    fn a_finished_game_says_why_in_the_words_it_always_used() {
        for (over, words) in [
            (GameOver::Checkmate, "checkmate"),
            (GameOver::Stalemate, "stalemate"),
            (GameOver::InsufficientMaterial, "insufficient material"),
            (GameOver::NoLegalMoves, "no legal moves"),
        ] {
            assert_eq!(serde_json::to_value(over).unwrap(), words);
            assert_eq!(over.to_string(), words);
        }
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

/// `POST /api/engines/test`: the engine program to try.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineTest {
    pub path: String,
}

/// `POST /api/engine/console/start`: absent or empty starts the first configured
/// engine.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConsoleStart {
    #[serde(default)]
    pub path: Option<String>,
}

/// The engine console after it started.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleStarted {
    pub running: bool,
    pub name: String,
}

/// `POST /api/engine/console/command`: one UCI line, and how long to collect
/// the engine's answer (500 ms when absent).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleCommand {
    pub command: String,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

/// The lines the engine printed after a console command.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleOutput {
    pub output: Vec<String>,
}

/// One UCI option an engine declares.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineOptionInfo {
    pub name: String,
    pub kind: String,
    pub default: Option<String>,
    pub min: Option<String>,
    pub max: Option<String>,
}

/// What `POST /api/engines/test` found: the engine's UCI identity and options,
/// or why it did not start.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub ok: bool,
    pub name: String,
    pub author: String,
    pub options: Vec<EngineOptionInfo>,
    pub error: Option<String>,
}
