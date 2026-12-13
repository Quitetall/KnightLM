//! The tool host an assistant session runs against.
//!
//! It is the join between the two halves of the tool surface: reading and
//! writing boards and studies goes to [`BoardWriteHost`] (revision-checked,
//! mutability-checked), and everything else goes to [`ReadHost`] (position,
//! engine, sources). The agent loop only ever sees one [`ToolHost`].
//!
//! The sources are the app's own: the opening explorer the Openings page
//! reads, the Library's games, and the Syzygy tables Settings points at.

use rbc_ai::agent::ToolHost;
use rbc_ai::approval::{ApprovalStore, Changeset};
use rbc_ai::board::{BoardContent, BoardWriteHost};
use rbc_ai::policy::Origin;
use rbc_ai::protocol::{ToolCall, ToolResult};
use rbc_ai::reads::{
    Engine, EngineLine, GameDetail, GameSample, Games, OpeningMove, Openings, ReadHost,
    Tablebase, TablebaseEntry,
};
use rbc_db::Db;
use shakmaty::{CastlingMode, Chess, Position, fen::Fen, san::SanPlus};

/// A host over the repository, with an engine when one is configured.
pub(crate) struct SessionHost<'a> {
    db: &'a Db,
    board: BoardWriteHost<'a>,
    reads: ReadHost<'a>,
    approvals: ApprovalStore<'a>,
    session_id: String,
    origin: Origin,
}

impl<'a> SessionHost<'a> {
    /// Build the host; `engine` is optional because a session may run without one.
    pub fn new(
        db: &'a Db,
        actor: &'a str,
        engine: Option<&'a dyn Engine>,
        session_id: impl Into<String>,
        origin: Origin,
    ) -> Self {
        let mut reads = ReadHost::new(db)
            .with_openings(AppOpenings { db })
            .with_games(AppGames { db });
        if let Some(engine) = engine {
            reads = reads.with_engine(engine);
        }
        // Offered only when Settings names the tables: without them every
        // probe would be a refusal.
        if let Some(path) = db
            .setting("syzygy_path")
            .ok()
            .flatten()
            .filter(|path| !path.trim().is_empty())
        {
            reads = reads.with_tablebase(AppTablebase { path });
        }
        Self {
            db,
            board: BoardWriteHost::new(db, actor),
            reads,
            approvals: ApprovalStore::new(db),
            session_id: session_id.into(),
            origin,
        }
    }
}

impl ToolHost for SessionHost<'_> {
    fn call(&mut self, call: &ToolCall) -> ToolResult {
        if call.name == "approval_status" {
            return self.approval_status(call);
        }
        if self.board.serves(&call.name) {
            self.board.call(call)
        } else {
            self.reads.call(call)
        }
    }

    fn serves(&self, tool: &str) -> bool {
        tool == "approval_status" || self.board.serves(tool) || self.reads.serves(tool)
    }

    /// Queue the write for a person instead of performing it.
    ///
    /// The changeset shows the board as it stands and as the write would leave
    /// it, worked out by the code the write runs, so the card says in words
    /// what would change. A write that is not a board edit, or one whose
    /// preview cannot be built, shows the call that was asked for instead.
    fn request_approval(
        &mut self,
        call: &ToolCall,
        summary: String,
    ) -> anyhow::Result<Option<String>> {
        let board_id = call
            .arguments
            .get("board_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let (title, revision, before, start_fen) = match self.db.board(&board_id) {
            Ok(Some(board)) => (
                board.title.clone(),
                board.revision,
                BoardContent::parse(&board.content_json).unwrap_or_default(),
                board.start_fen.clone(),
            ),
            _ => (String::new(), 0, BoardContent::default(), String::new()),
        };
        let after = before.after_call(&start_fen, call).ok();
        let previewed = after.is_some();
        let after = after.unwrap_or_else(|| before.clone());
        let mut changeset =
            Changeset::for_board(&board_id, title, revision, call.name.clone(), before, after)
                .with_arguments(call.arguments.clone());
        if !previewed || changeset.notes == ["no visible change"] {
            changeset.summary = summary;
            changeset.notes = vec![format!(
                "requested {} {}",
                call.name,
                serde_json::to_string(&call.arguments).unwrap_or_default()
            )];
        }
        let request = self
            .approvals
            .request(
                self.origin,
                Some(&self.session_id),
                call,
                &changeset,
                now_ms(),
            )
            .inspect_err(|error| {
                eprintln!(
                    "RustyBrickChess WARNING: could not queue an approval for {}: {error:#}",
                    call.name
                );
            })?;
        Ok(Some(request.id))
    }
}

/// The wall clock, in Unix milliseconds.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// A local UCI engine, kept alive for the length of one turn.
///
/// The assistant's `analyze` and `evaluate` tools need a real engine, and the
/// fingerprint in the answer is what makes a stored turn reproducible: it names
/// the binary that produced the numbers.
pub(crate) struct LocalEngine {
    engine: std::sync::Mutex<knightlm_engine::Engine>,
    label: String,
}

impl LocalEngine {
    /// Start an engine at `path`.
    pub fn spawn(path: &str, options: knightlm_engine::EngineOptions) -> anyhow::Result<Self> {
        let engine = knightlm_engine::Engine::spawn_with(path, 60, options)?;
        let label = engine.name().trim().to_string();
        Ok(Self {
            engine: std::sync::Mutex::new(engine),
            label,
        })
    }
}

impl Engine for LocalEngine {
    fn analyse(&self, fen: &str, depth: u32) -> Result<EngineLine, String> {
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| "the engine session was lost".to_string())?;
        let analysis = engine
            .analyse(fen, depth)
            .map_err(|error| format!("the engine failed: {error}"))?;
        Ok(EngineLine {
            best_move: (!analysis.best_move.trim().is_empty()).then_some(analysis.best_move),
            score_cp: analysis.score_cp,
            mate_in: analysis.mate,
            pv: analysis.pv,
            depth: analysis.depth,
        })
    }

    fn fingerprint(&self) -> String {
        self.label.clone()
    }
}

/// The configured engine, started for each analysis in one of the server's
/// engine slots and quit before the slot is given back, so an agent that
/// analyses now and then holds no engine in between.
pub(crate) struct SlotEngine {
    /// The settings in force, or why they could not be read.
    settings: Result<rbc_wire::Settings, String>,
    name: std::cell::RefCell<String>,
}

impl SlotEngine {
    pub fn new(settings: Result<rbc_wire::Settings, String>) -> Self {
        Self {
            settings,
            name: Default::default(),
        }
    }
}

impl Engine for SlotEngine {
    fn analyse(&self, fen: &str, depth: u32) -> Result<EngineLine, String> {
        let settings = self.settings.as_ref().map_err(Clone::clone)?;
        let (path, options) = crate::api::engine_for(settings, fen, "standard", None).map_err(
            |error| match error {
                crate::api::ApiError::BadRequest(message) => message,
                crate::api::ApiError::Unavailable(message) => message.to_owned(),
                other => format!("{other:?}"),
            },
        )?;
        // Called on a blocking thread, where waiting for a slot is allowed.
        let _slot = tokio::runtime::Handle::current()
            .block_on(crate::api::ENGINES.acquire())
            .map_err(|error| error.to_string())?;
        let engine = LocalEngine::spawn(&path, options)
            .map_err(|error| format!("the engine could not start: {error:#}"))?;
        *self.name.borrow_mut() = engine.fingerprint();
        engine.analyse(fen, depth)
    }

    fn fingerprint(&self) -> String {
        self.name.borrow().clone()
    }
}

/// The opening explorer the Openings page reads: the stored games, or the
/// Lichess explorer through the same cache.
struct AppOpenings<'a> {
    db: &'a Db,
}

impl Openings for AppOpenings<'_> {
    fn explore(&self, fen: &str, source: &str) -> Result<Vec<OpeningMove>, String> {
        let explorer = match source {
            "lichess" | "masters" => lichess_explorer(self.db, fen, source)?,
            _ => self.db.explore(fen).map_err(|error| error.to_string())?,
        };
        Ok(explorer
            .continuations
            .into_iter()
            .map(|row| OpeningMove {
                san: row.san,
                games: row.games.max(0) as u64,
                white_wins: row.white.max(0) as u64,
                draws: row.draw.max(0) as u64,
                black_wins: row.black.max(0) as u64,
            })
            .collect())
    }
}

/// The Lichess explorer's answer, from the cache the app fills, else fetched
/// with the person's Lichess token and cached.
fn lichess_explorer(db: &Db, fen: &str, source: &str) -> Result<rbc_db::Explorer, String> {
    let cached = db.cached_explorer(source, fen).ok().flatten();
    if let Some(explorer) = cached
        .as_deref()
        .and_then(crate::api::parse_lichess_explorer)
    {
        return Ok(explorer);
    }
    let token = db
        .settings()
        .ok()
        .and_then(|settings| crate::accounts::resolve_lichess_token(&settings));
    let body = crate::api::fetch_lichess_explorer(fen, source, token.as_deref())
        .map_err(|error| format!("the Lichess explorer did not answer: {error}"))?;
    let _ = db.cache_explorer(source, fen, &body);
    crate::api::parse_lichess_explorer(&body)
        .ok_or_else(|| "the Lichess explorer's answer could not be read".to_string())
}

/// How many games a search answers with.
const GAME_SAMPLES: usize = 10;

/// The Library's games: a FEN finds the games that reached it, anything else
/// is a player's name.
struct AppGames<'a> {
    db: &'a Db,
}

impl Games for AppGames<'_> {
    fn search(&self, query: &str) -> Result<Vec<GameSample>, String> {
        let query = query.trim();
        let games = if Fen::from_ascii(query.as_bytes()).is_ok() {
            self.db.search_position(query)
        } else {
            self.db
                .query(&rbc_db::GameQuery {
                    player: Some(query.to_owned()),
                    limit: Some(GAME_SAMPLES as u32),
                    ..Default::default()
                })
                .map(|found| found.games)
        }
        .map_err(|error| error.to_string())?;
        Ok(games
            .into_iter()
            .take(GAME_SAMPLES)
            .map(|game| GameSample {
                id: game.id.to_string(),
                year: game
                    .date
                    .as_deref()
                    .and_then(|date| date.get(..4))
                    .and_then(|year| year.parse().ok()),
                white: game.white,
                black: game.black,
                result: game.result,
                moves: game.moves,
            })
            .collect())
    }

    fn game(&self, id: &str) -> Result<Option<GameDetail>, String> {
        // Ids are the Library's row numbers; anything else names no game.
        let Ok(number) = id.trim().parse::<i64>() else {
            return Ok(None);
        };
        let Some(game) = self.db.get(number).map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let pgn = self
            .db
            .export_pgn(number)
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        let mut headers: std::collections::BTreeMap<String, String> =
            game.other.clone().unwrap_or_default();
        let named = [
            ("Event", game.event.clone()),
            ("Site", game.site.clone()),
            ("Date", game.date.clone()),
            ("Round", game.round.clone()),
            ("White", Some(game.white.clone())),
            ("Black", Some(game.black.clone())),
            ("Result", Some(game.result.clone())),
            ("WhiteElo", game.white_elo.map(|elo| elo.to_string())),
            ("BlackElo", game.black_elo.map(|elo| elo.to_string())),
            ("TimeControl", game.time_control.clone()),
            ("Variant", game.variant.clone()),
        ];
        for (tag, value) in named {
            if let Some(value) = value {
                headers.insert(tag.to_owned(), value);
            }
        }
        if game.fen != knightlm_core::state::START_FEN {
            headers.insert("SetUp".to_owned(), "1".to_owned());
            headers.insert("FEN".to_owned(), game.fen.clone());
        }
        Ok(Some(GameDetail {
            id: game.id.to_string(),
            headers,
            moves: game.sans(),
            pgn,
        }))
    }
}

/// The Syzygy tables at the path Settings names.
struct AppTablebase {
    path: String,
}

impl Tablebase for AppTablebase {
    fn probe(&self, fen: &str) -> Result<TablebaseEntry, String> {
        use shakmaty_syzygy::{SyzygyError, Wdl};
        let position: Chess = Fen::from_ascii(fen.as_bytes())
            .ok()
            .and_then(|fen| fen.into_position(CastlingMode::Standard).ok())
            .ok_or("tablebases cover standard chess positions only")?;
        if position.board().occupied().count() > 7 {
            return Err("tablebases cover positions of at most 7 pieces".into());
        }
        let mut tables = shakmaty_syzygy::Tablebase::<Chess>::new();
        tables
            .add_directory(&self.path)
            .map_err(|_| "the syzygy path could not be read".to_string())?;
        let refused = |error: SyzygyError| match error {
            // With no tables loaded every position has too many pieces.
            SyzygyError::MissingTable { .. } | SyzygyError::TooManyPieces => {
                "no tablebase file on the syzygy path covers this position".to_string()
            }
            SyzygyError::Castling => {
                "tablebases do not cover positions where castling is still possible".to_string()
            }
            other => other.to_string(),
        };
        let outcome = match tables.probe_wdl_after_zeroing(&position).map_err(refused)? {
            Wdl::Win => "win",
            Wdl::CursedWin => "cursed-win",
            Wdl::Draw => "draw",
            Wdl::BlessedLoss => "blessed-loss",
            Wdl::Loss => "loss",
        };
        let dtz = tables.probe_dtz(&position).map_err(refused)?;
        let best = tables.best_move(&position).map_err(refused)?;
        Ok(TablebaseEntry {
            outcome: outcome.to_owned(),
            dtz: Some(dtz.ignore_rounding().0.unsigned_abs()),
            dtm: None,
            best_move: best.map(|(mv, _)| SanPlus::from_move(position.clone(), mv).to_string()),
        })
    }
}

impl<'a> SessionHost<'a> {
    /// Report one approval's state, for a client polling after
    /// `approval_required`.
    fn approval_status(&self, call: &ToolCall) -> ToolResult {
        let Some(id) = call.arguments.get("approval_id").and_then(|v| v.as_str()) else {
            return rbc_ai::result::refused(
                call,
                rbc_ai::protocol::result_code::INVALID_ARGUMENTS,
                "approval_status needs an approval_id",
            );
        };
        match self.approvals.current(id, now_ms()) {
            Ok(Some((request, result))) => {
                let status = request.status.as_str();
                let mut data = serde_json::json!({
                    "approval_id": request.id,
                    "status": status,
                    "tool": request.tool,
                    "changeset_summary": request.changeset_summary,
                    "revision": result.as_ref().and_then(|result| result.revision),
                });
                // Approving replays the write, which can still be refused: a
                // board that moved, a move no longer legal, a locked board.
                if let Some(result) = result {
                    data["applied"] = serde_json::json!(result.ok);
                    data["summary"] = serde_json::json!(result.summary);
                    if !result.ok {
                        data["refusal"] =
                            serde_json::json!({"code": result.code, "summary": result.summary});
                    }
                }
                rbc_ai::result::ok(call, format!("approval {status}"), data)
            }
            Ok(None) => rbc_ai::result::refused(
                call,
                rbc_ai::protocol::result_code::NOT_FOUND,
                format!("no approval {id}"),
            ),
            Err(error) => rbc_ai::result::refused(
                call,
                rbc_ai::protocol::result_code::INTERNAL,
                error.to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_tool_is_answered_and_one_without_a_source_is_not_offered() {
        let db = Db::open_memory().expect("db");
        let mut host = SessionHost::new(&db, "test", None, "test", Origin::InApp);
        let mut hidden = Vec::new();
        for spec in rbc_ai::tools::ToolRegistry::builtin().iter() {
            let call = ToolCall::new("c1", spec.name.clone(), serde_json::json!({}));
            let result = host.call(&call);
            assert!(
                !result.summary.starts_with("no tool called"),
                "{}",
                result.summary
            );
            if !host.serves(&spec.name) {
                hidden.push(spec.name.clone());
            }
        }
        // Without a syzygy path every probe would be refused, so it is not offered.
        assert_eq!(hidden, ["tablebase"]);
        db.set_setting("syzygy_path", "/no/such/tables")
            .expect("setting");
        let host = SessionHost::new(&db, "test", None, "test", Origin::InApp);
        assert!(host.serves("tablebase"));
    }

    #[test]
    fn an_approval_card_says_in_words_what_each_board_edit_would_change() {
        use rbc_ai::agent::ToolHost as _;
        let db = Db::open_memory().expect("db");
        let workspace = db.create_workspace("W", "analysis").expect("workspace");
        let board = db
            .create_board(
                "workspace",
                &workspace.id,
                "analysis",
                "B",
                knightlm_core::state::START_FEN,
                "",
            )
            .expect("board");
        let mut host = SessionHost::new(&db, "test", None, "test", Origin::Mcp);
        let mut asked = |tool: &str, mut arguments: serde_json::Value, revision: i64| {
            arguments["board_id"] = serde_json::json!(board.id);
            arguments["expected_revision"] = serde_json::json!(revision);
            let call = ToolCall::new("c1", tool, arguments);
            let id = host
                .request_approval(&call, "needs approval".into())
                .expect("queued")
                .expect("an id");
            let request = ApprovalStore::new(&db)
                .get(&id)
                .expect("read")
                .expect("row");
            let notes = rbc_ai::approval::changeset_of(&request)
                .expect("changeset")
                .notes;
            (request.changeset_summary, notes)
        };
        for (tool, arguments, summary) in [
            (
                "play_move",
                serde_json::json!({"move": "e4"}),
                "play_move: moves 0 -> 1 (e4)",
            ),
            (
                "draw_arrow",
                serde_json::json!({"from": "e2", "to": "e4"}),
                "draw_arrow: adds arrow e2-e4",
            ),
            (
                "draw_circle",
                serde_json::json!({"square": "d5"}),
                "draw_circle: adds circle d5",
            ),
            (
                "annotate",
                serde_json::json!({"ply": 0, "nag": "!", "comment": "best by test"}),
                "annotate: annotates ply 1: ! best by test",
            ),
            (
                "write_note",
                serde_json::json!({"markdown": "a plan"}),
                "write_note: rewrites the notes (6 chars): a plan",
            ),
        ] {
            assert_eq!(asked(tool, arguments, 1).0, summary, "{tool}");
        }
        // Nothing was written while asking.
        assert_eq!(db.board(&board.id).unwrap().unwrap().revision, 1);

        let mut writes = BoardWriteHost::new(&db, "test");
        for (revision, arguments) in [
            (1, serde_json::json!({"from": "e2", "to": "e4"})),
            (2, serde_json::json!({"square": "d5"})),
        ] {
            let tool = if arguments.get("square").is_some() {
                "draw_circle"
            } else {
                "draw_arrow"
            };
            let mut arguments = arguments;
            arguments["board_id"] = serde_json::json!(board.id);
            arguments["expected_revision"] = serde_json::json!(revision);
            assert!(writes.call(&ToolCall::new("w", tool, arguments)).ok);
        }
        let (summary, notes) = asked("clear_shapes", serde_json::json!({}), 3);
        assert_eq!(summary, "clear_shapes: removes arrow e2-e4");
        assert_eq!(notes, ["removes arrow e2-e4", "removes circle d5"]);
        let (summary, _) = asked(
            "draw_arrow",
            serde_json::json!({"from": "e2", "to": "e4", "color": "red"}),
            3,
        );
        assert_eq!(summary, "draw_arrow: recolours arrow e2-e4");
    }
}
