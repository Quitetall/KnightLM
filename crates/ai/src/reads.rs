//! Read-only chess tools bound to services.
//!
//! Position questions (`get_position`, `get_history`, `legal_moves`) are
//! answered from the board's own move list, so the model cannot be told a
//! position the board does not have. Everything else — the engine, the opening
//! explorer, the game database, Syzygy — sits behind a small trait with no
//! transport of its own: the server passes its adapters in, and a test passes a
//! fake. A service that was not configured answers [`result_code::UNAVAILABLE`]
//! rather than pretending to have found nothing, and one nobody can configure
//! here is not offered at all.

// See `board.rs`: a refusal is the tool's whole answer.
#![allow(clippy::result_large_err)]

use serde_json::Value;
use shakmaty::{CastlingMode, Chess, Color, Move, Position, san::SanPlus, uci::UciMove};

use crate::agent::ToolHost;
use crate::board::{Replayed, fen_of, with};
use crate::protocol::{ToolCall, ToolResult, result_code};
use crate::result::{failed, ok, refused, unavailable};
use rbc_db::Db;

/// One line from an engine.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineLine {
    /// Best move in SAN, when the engine reported one.
    pub best_move: Option<String>,
    /// Score from the side to move, in centipawns.
    pub score_cp: Option<i32>,
    /// Forced mate distance, when the engine reports mate.
    pub mate_in: Option<i32>,
    /// Principal variation in SAN.
    pub pv: Vec<String>,
    pub depth: u32,
}

/// A chess engine the read tools may call.
pub trait Engine {
    /// Analyse a position to `depth`.
    fn analyse(&self, fen: &str, depth: u32) -> Result<EngineLine, String>;

    /// A short evaluation, for `evaluate`.
    fn evaluate(&self, fen: &str) -> Result<EngineLine, String> {
        self.analyse(fen, 12)
    }

    /// The engine build this server is running, recorded in the turn.
    fn fingerprint(&self) -> String;
}

/// One candidate move from an opening source.
#[derive(Debug, Clone, PartialEq)]
pub struct OpeningMove {
    pub san: String,
    pub games: u64,
    pub white_wins: u64,
    pub draws: u64,
    pub black_wins: u64,
}

/// An opening book, local or remote.
pub trait Openings {
    /// Moves played in this position, most popular first.
    fn explore(&self, fen: &str, source: &str) -> Result<Vec<OpeningMove>, String>;
}

/// One game returned by the database.
#[derive(Debug, Clone, PartialEq)]
pub struct GameSample {
    pub id: String,
    pub white: String,
    pub black: String,
    pub result: String,
    pub year: Option<i32>,
    pub moves: String,
}

/// One game in full, as `get_game` answers.
#[derive(Debug, Clone, PartialEq)]
pub struct GameDetail {
    pub id: String,
    /// PGN tag name to value, for the tags the game has.
    pub headers: std::collections::BTreeMap<String, String>,
    /// The main line in SAN.
    pub moves: Vec<String>,
    /// The whole game with its variations and comments.
    pub pgn: String,
}

/// The game database.
pub trait Games {
    /// Aggregate answer for a query, with a few sample games.
    fn search(&self, query: &str) -> Result<Vec<GameSample>, String>;

    /// The game with this id, or None when there is none.
    fn game(&self, id: &str) -> Result<Option<GameDetail>, String>;
}

/// A Syzygy answer.
#[derive(Debug, Clone, PartialEq)]
pub struct TablebaseEntry {
    /// `win`, `draw`, `loss` or `unknown`, from the side to move.
    pub outcome: String,
    pub dtz: Option<u32>,
    pub dtm: Option<u32>,
    pub best_move: Option<String>,
}

/// A tablebase.
pub trait Tablebase {
    /// Probe one position.
    fn probe(&self, fen: &str) -> Result<TablebaseEntry, String>;
}

impl<T: Openings + ?Sized> Openings for &T {
    fn explore(&self, fen: &str, source: &str) -> Result<Vec<OpeningMove>, String> {
        (**self).explore(fen, source)
    }
}

impl<T: Games + ?Sized> Games for &T {
    fn search(&self, query: &str) -> Result<Vec<GameSample>, String> {
        (**self).search(query)
    }

    fn game(&self, id: &str) -> Result<Option<GameDetail>, String> {
        (**self).game(id)
    }
}

impl<T: Tablebase + ?Sized> Tablebase for &T {
    fn probe(&self, fen: &str) -> Result<TablebaseEntry, String> {
        (**self).probe(fen)
    }
}

/// The read tools, over the repository and whatever services are configured.
pub struct ReadHost<'a> {
    db: &'a Db,
    engine: Option<&'a dyn Engine>,
    openings: Option<Box<dyn Openings + 'a>>,
    games: Option<Box<dyn Games + 'a>>,
    tablebase: Option<Box<dyn Tablebase + 'a>>,
}

impl<'a> ReadHost<'a> {
    /// Position tools only.
    pub fn new(db: &'a Db) -> Self {
        Self {
            db,
            engine: None,
            openings: None,
            games: None,
            tablebase: None,
        }
    }

    /// Attach an engine.
    pub fn with_engine(mut self, engine: &'a dyn Engine) -> Self {
        self.engine = Some(engine);
        self
    }

    /// Attach an opening book.
    pub fn with_openings(mut self, openings: impl Openings + 'a) -> Self {
        self.openings = Some(Box::new(openings));
        self
    }

    /// Attach a game database.
    pub fn with_games(mut self, games: impl Games + 'a) -> Self {
        self.games = Some(Box::new(games));
        self
    }

    /// Attach a tablebase.
    pub fn with_tablebase(mut self, tablebase: impl Tablebase + 'a) -> Self {
        self.tablebase = Some(Box::new(tablebase));
        self
    }
}

impl ToolHost for ReadHost<'_> {
    fn call(&mut self, call: &ToolCall) -> ToolResult {
        match call.name.as_str() {
            "get_position" => self.get_position(call),
            "get_history" => self.get_history(call),
            "legal_moves" => self.legal_moves(call),
            "analyze" => self.analyze(call),
            "evaluate" => self.evaluate(call),
            "opening_explorer" => self.opening_explorer(call),
            "search_database" => self.search_database(call),
            "get_game" => self.get_game(call),
            "tablebase" => self.tablebase(call),
            "list_workspaces" => self.list_workspaces(call),
            other => refused(
                call,
                result_code::NOT_FOUND,
                format!("no tool called {other}"),
            ),
        }
    }

    fn serves(&self, tool: &str) -> bool {
        match tool {
            "opening_explorer" => self.openings.is_some(),
            "search_database" | "get_game" => self.games.is_some(),
            "tablebase" => self.tablebase.is_some(),
            // The engine stays offered: it is a setting a person can fix, and
            // the answer without one says so.
            _ => true,
        }
    }
}

impl ReadHost<'_> {
    fn get_position(&mut self, call: &ToolCall) -> ToolResult {
        let Replayed {
            board,
            content,
            position,
            ..
        } = match self.replay(call, |_, _, _| {}) {
            Ok(replayed) => replayed,
            Err(result) => return result,
        };
        let mut result = position_answer(call, &position);
        result.data = result.data.map(|data| {
            with(
                data,
                serde_json::json!({
                    "board_id": board.id,
                    "title": board.title,
                    "start_fen": board.start_fen,
                    "plies": content.moves.len(),
                    "revision": board.revision,
                    "mutability": board.mutability,
                }),
            )
        });
        result
    }

    fn get_history(&mut self, call: &ToolCall) -> ToolResult {
        let mut plies = Vec::new();
        let replayed = self.replay(call, |before, mv, after| {
            plies.push(serde_json::json!({
                "ply": plies.len() + 1,
                "san": SanPlus::from_move(before.clone(), mv).to_string(),
                "fen": fen_of(after),
            }));
        });
        let Replayed {
            board, position, ..
        } = match replayed {
            Ok(replayed) => replayed,
            Err(result) => return result,
        };
        ok(
            call,
            format!("{} ply/plies", plies.len()),
            serde_json::json!({
                "board_id": board.id,
                "start_fen": board.start_fen,
                "plies": plies,
                "fen": fen_of(&position),
                "revision": board.revision,
            }),
        )
    }

    fn legal_moves(&mut self, call: &ToolCall) -> ToolResult {
        match self.replay(call, |_, _, _| {}) {
            Ok(Replayed { position, mode, .. }) => legal_moves_answer(call, &position, mode),
            Err(result) => result,
        }
    }

    fn analyze(&mut self, call: &ToolCall) -> ToolResult {
        let Some(engine) = self.engine else {
            return unavailable(call, "the engine");
        };
        let (_board, position) = match self.position(call) {
            Ok(pair) => pair,
            Err(result) => return result,
        };
        engine_answer(call, engine, &position, 12)
    }

    fn evaluate(&mut self, call: &ToolCall) -> ToolResult {
        let Some(engine) = self.engine else {
            return unavailable(call, "the engine");
        };
        let (_board, position) = match self.position(call) {
            Ok(pair) => pair,
            Err(result) => return result,
        };
        let fen = fen_of(&position);
        match engine.evaluate(&fen) {
            Ok(line) => ok(
                call,
                engine_summary(&line),
                engine_data(&fen, &line, engine),
            ),
            Err(message) => refused(call, result_code::INTERNAL, message),
        }
    }

    fn opening_explorer(&mut self, call: &ToolCall) -> ToolResult {
        let Some(openings) = self.openings.as_deref() else {
            return unavailable(call, "the opening explorer");
        };
        let (board, position) = match self.position(call) {
            Ok(pair) => pair,
            Err(result) => return result,
        };
        let source = call
            .arguments
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("local")
            .to_string();
        let fen = call
            .arguments
            .get("fen")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| fen_of(&position));
        match openings.explore(&fen, &source) {
            Ok(moves) => {
                let rows: Vec<Value> = moves
                    .iter()
                    .map(|mv| {
                        serde_json::json!({
                            "san": mv.san,
                            "games": mv.games,
                            "white": mv.white_wins,
                            "draws": mv.draws,
                            "black": mv.black_wins,
                        })
                    })
                    .collect();
                ok(
                    call,
                    format!("{} move(s) from the {source} source", rows.len()),
                    serde_json::json!({
                        "board_id": board.id,
                        "source": source,
                        "fen": fen,
                        "moves": rows,
                    }),
                )
            }
            Err(message) => refused(call, result_code::INTERNAL, message),
        }
    }

    fn search_database(&mut self, call: &ToolCall) -> ToolResult {
        let Some(games) = self.games.as_deref() else {
            return unavailable(call, "the game database");
        };
        let Some(query) = call.arguments.get("query").and_then(Value::as_str) else {
            return refused(call, result_code::INVALID_ARGUMENTS, "query is required");
        };
        match games.search(query) {
            Ok(samples) => {
                let rows: Vec<Value> = samples
                    .iter()
                    .map(|sample| {
                        serde_json::json!({
                            "game_id": sample.id,
                            "white": sample.white,
                            "black": sample.black,
                            "result": sample.result,
                            "year": sample.year,
                        })
                    })
                    .collect();
                ok(
                    call,
                    format!("{} sample(s) for {query:?}", rows.len()),
                    serde_json::json!({"query": query, "count": rows.len(), "samples": rows}),
                )
            }
            Err(message) => refused(call, result_code::INTERNAL, message),
        }
    }

    fn get_game(&mut self, call: &ToolCall) -> ToolResult {
        let Some(games) = self.games.as_deref() else {
            return unavailable(call, "the game database");
        };
        let Some(id) = call.arguments.get("game_id").and_then(Value::as_str) else {
            return refused(call, result_code::INVALID_ARGUMENTS, "game_id is required");
        };
        match games.game(id) {
            Ok(Some(game)) => ok(
                call,
                format!(
                    "game {}: {} - {}, {} ply/plies",
                    game.id,
                    game.headers.get("White").map_or("?", String::as_str),
                    game.headers.get("Black").map_or("?", String::as_str),
                    game.moves.len()
                ),
                serde_json::json!({
                    "game_id": game.id,
                    "headers": game.headers,
                    "moves": game.moves,
                    "pgn": game.pgn,
                }),
            ),
            Ok(None) => refused(call, result_code::NOT_FOUND, format!("no game {id}")),
            Err(message) => refused(call, result_code::INTERNAL, message),
        }
    }

    fn tablebase(&mut self, call: &ToolCall) -> ToolResult {
        let Some(tablebase) = self.tablebase.as_deref() else {
            return unavailable(call, "the tablebase");
        };
        let (board, position) = match self.position(call) {
            Ok(pair) => pair,
            Err(result) => return result,
        };
        let fen = fen_of(&position);
        match tablebase.probe(&fen) {
            Ok(entry) => ok(
                call,
                format!(
                    "{}: {}",
                    entry.outcome,
                    entry.best_move.clone().unwrap_or_default()
                )
                .trim()
                .to_string(),
                serde_json::json!({
                    "board_id": board.id,
                    "fen": fen,
                    "outcome": entry.outcome,
                    "dtz": entry.dtz,
                    "dtm": entry.dtm,
                    "best_move": entry.best_move,
                }),
            ),
            Err(message) => refused(call, result_code::INTERNAL, message),
        }
    }

    fn list_workspaces(&mut self, call: &ToolCall) -> ToolResult {
        match self.db.workspaces(false) {
            Ok(workspaces) => {
                let mut rows = Vec::with_capacity(workspaces.len());
                for workspace in workspaces {
                    let boards = match self.db.boards("workspace", &workspace.id) {
                        Ok(boards) => boards.len(),
                        Err(error) => return failed(call, "count the boards", error),
                    };
                    rows.push(serde_json::json!({
                        "workspace_id": workspace.id,
                        "title": workspace.title,
                        "kind": workspace.kind,
                        "boards": boards,
                    }));
                }
                ok(
                    call,
                    format!("{} workspace(s)", rows.len()),
                    Value::Array(rows),
                )
            }
            Err(error) => failed(call, "list workspaces", error),
        }
    }

    // --- helpers -----------------------------------------------------------

    fn replay(
        &self,
        call: &ToolCall,
        each: impl FnMut(&Chess, Move, &Chess),
    ) -> Result<Replayed, ToolResult> {
        let Some(board_id) = call.arguments.get("board_id").and_then(Value::as_str) else {
            return Err(refused(
                call,
                result_code::INVALID_ARGUMENTS,
                "board_id is required",
            ));
        };
        Replayed::load(self.db, call, board_id, each)
    }

    fn position(&self, call: &ToolCall) -> Result<(rbc_db::Board, Chess), ToolResult> {
        self.replay(call, |_, _, _| {})
            .map(|replayed| (replayed.board, replayed.position))
    }
}

/// `get_position` for a position, whoever holds it.
pub(crate) fn position_answer(call: &ToolCall, position: &Chess) -> ToolResult {
    let fen = fen_of(position);
    let fields: Vec<&str> = fen.split(' ').collect();
    let turn = if position.turn() == Color::White {
        "white"
    } else {
        "black"
    };
    let pieces = position.board().occupied().count();
    ok(
        call,
        format!("{turn} to move, {pieces} piece(s)"),
        serde_json::json!({
            "fen": fen,
            "turn": turn,
            "move_number": fields.get(5).and_then(|n| n.parse::<u32>().ok()).unwrap_or(1),
            "halfmove_clock": fields.get(4).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0),
            "piece_count": pieces,
        }),
    )
}

/// `legal_moves` for a position: every legal move, sorted, as SAN and UCI.
pub(crate) fn legal_moves_answer(
    call: &ToolCall,
    position: &Chess,
    mode: CastlingMode,
) -> ToolResult {
    let mut moves: Vec<(String, String)> = position
        .legal_moves()
        .into_iter()
        .map(|mv| {
            (
                SanPlus::from_move(position.clone(), mv).to_string(),
                UciMove::from_move(mv, mode).to_string(),
            )
        })
        .collect();
    moves.sort();
    let rows: Vec<Value> = moves
        .into_iter()
        .map(|(san, uci)| serde_json::json!({"san": san, "uci": uci}))
        .collect();
    ok(
        call,
        format!("{} legal move(s)", rows.len()),
        serde_json::json!({"moves": rows}),
    )
}

/// `analyze` for a position: the engine's line, or why there is none. A
/// `depth` argument wins over the caller's default.
pub(crate) fn engine_answer(
    call: &ToolCall,
    engine: &dyn Engine,
    position: &Chess,
    depth: u32,
) -> ToolResult {
    let depth = call
        .arguments
        .get("depth")
        .and_then(Value::as_u64)
        .unwrap_or(u64::from(depth))
        .clamp(1, 30) as u32;
    let fen = fen_of(position);
    match engine.analyse(&fen, depth) {
        Ok(line) => ok(
            call,
            engine_summary(&line),
            engine_data(&fen, &line, engine),
        ),
        Err(message) => refused(call, result_code::INTERNAL, message),
    }
}

fn engine_summary(line: &EngineLine) -> String {
    let score = match (line.mate_in, line.score_cp) {
        (Some(mate), _) => format!("mate in {mate}"),
        (None, Some(cp)) => format!("{cp:+} cp"),
        _ => "no score".to_string(),
    };
    match &line.best_move {
        Some(best) => format!("{best} at depth {} ({score})", line.depth),
        None => format!("depth {} ({score})", line.depth),
    }
}

fn engine_data(fen: &str, line: &EngineLine, engine: &dyn Engine) -> Value {
    serde_json::json!({
        "fen": fen,
        "best_move": line.best_move,
        "score_cp": line.score_cp,
        "mate_in": line.mate_in,
        "pv": line.pv,
        "depth": line.depth,
        "engine": engine.fingerprint(),
    })
}
