//! Pure data types and helpers shared by the app (no reactive state).

use crate::{api, store};
use brick_chess_analysis::Eval;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// The standard starting position.
pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The variants a board plays: the value the server knows and the label shown,
/// in the order the variant pickers list them.
pub const VARIANTS: [(&str, &str); 9] = [
    ("standard", "Standard"),
    ("chess960", "Chess960"),
    ("atomic", "Atomic"),
    ("antichess", "Antichess"),
    ("kingofthehill", "King of the Hill"),
    ("3check", "Three-check"),
    ("crazyhouse", "Crazyhouse"),
    ("racingkings", "Racing Kings"),
    ("horde", "Horde"),
];

/// A variant's name in the person's language; a value no picker lists is
/// shown as it is.
pub fn variant_label<'a>(lang: &str, value: &'a str) -> &'a str {
    let key = match value {
        "standard" => "variant.standard",
        "chess960" => "variant.chess960",
        "atomic" => "variant.atomic",
        "antichess" => "variant.antichess",
        "kingofthehill" => "variant.kingofthehill",
        "3check" => "variant.3check",
        "crazyhouse" => "variant.crazyhouse",
        "racingkings" => "variant.racingkings",
        "horde" => "variant.horde",
        _ => return value,
    };
    crate::i18n::t(lang, key)
}

/// Whether White is to move at `fen`; a FEN without a side field counts as
/// White's move.
pub fn white_to_move(fen: &str) -> bool {
    fen.split_whitespace().nth(1) != Some("b")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Train,
    Workbench,
    Engines,
    Tournaments,
    Database,
    Analysis,
    /// A game stepped through with the engine's verdict on every move.
    Review,
    Assistant,
    Play,
    Study,
    Compare,
    Practice,
    Openings,
    Puzzles,
    Stats,
    Settings,
    /// The New tab page of a blank workspace tab.
    Blank,
}

impl Tab {
    pub fn destination(self) -> Self {
        match self {
            Self::Openings | Self::Puzzles | Self::Practice | Self::Study => Self::Train,
            Self::Database
            | Self::Analysis
            | Self::Review
            | Self::Assistant
            | Self::Compare
            | Self::Stats
            | Self::Engines
            | Self::Tournaments => Self::Workbench,
            destination => destination,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "nav.home",
            Self::Train => "nav.train",
            Self::Workbench => "nav.workbench",
            Self::Engines => "settings.engines",
            Self::Tournaments => "play.tournaments",
            Self::Database => "nav.library",
            Self::Analysis => "nav.analysis",
            Self::Review => "nav.review",
            Self::Assistant => "nav.assistant",
            Self::Play => "nav.play",
            Self::Study => "nav.study",
            Self::Compare => "nav.compare",
            Self::Practice => "nav.practice",
            Self::Openings => "nav.openings",
            Self::Puzzles => "nav.puzzles",
            Self::Stats => "nav.stats",
            Self::Settings => "nav.settings",
            Self::Blank => "ws.new_tab",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AnalysisPosition {
    pub workspace: u32,
    pub board: Option<String>,
    pub fen: String,
    pub variant: String,
    pub ply: usize,
    pub node: String,
}

/// What the Practice page trains.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PracticeMode {
    Guess,
    Spar,
    Engine,
}

/// What the Openings page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpeningMode {
    Explorer,
    Repertoire,
}

impl OpeningMode {
    /// The name the stylesheet knows it by.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explorer => "explorer",
            Self::Repertoire => "repertoire",
        }
    }
}

/// What the Analysis dock shows while it is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dock {
    /// The AI coach's chat about the position.
    Chat,
    /// A UCI console on one of your engines.
    Console,
}

/// How the puzzle on the board is going.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PuzzleState {
    Waiting,
    Correct,
    Wrong,
    Solved,
}

impl PuzzleState {
    /// The name the stylesheet knows it by.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "",
            Self::Correct => "correct",
            Self::Wrong => "wrong",
            Self::Solved => "solved",
        }
    }
}

/// What a workspace tab shows. Saved in the session, and sent to the server,
/// as `as_str`; a name this version does not know is an analysis tab.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(from = "String", into = "&'static str")]
pub enum WorkspaceKind {
    #[default]
    Analysis,
    /// A blank tab showing the New tab page.
    New,
    Database,
    Openings,
    Puzzles,
    Review,
    Assistant,
}

impl WorkspaceKind {
    const ALL: [Self; 7] = [
        Self::Analysis,
        Self::New,
        Self::Database,
        Self::Openings,
        Self::Puzzles,
        Self::Review,
        Self::Assistant,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::New => "new",
            Self::Database => "database",
            Self::Openings => "openings",
            Self::Puzzles => "puzzles",
            Self::Review => "review",
            Self::Assistant => "assistant",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// The page a tab of this kind shows.
    pub fn tab(self) -> Tab {
        match self {
            Self::Analysis => Tab::Analysis,
            Self::New => Tab::Blank,
            Self::Database => Tab::Database,
            Self::Openings => Tab::Openings,
            Self::Puzzles => Tab::Puzzles,
            Self::Review => Tab::Review,
            Self::Assistant => Tab::Assistant,
        }
    }

    /// The kind of tab that holds `page`, for the pages that have one tab each.
    pub fn of_page(page: Tab) -> Option<Self> {
        [Self::Database, Self::Openings, Self::Puzzles]
            .into_iter()
            .find(|kind| kind.tab() == page)
    }
}

impl From<String> for WorkspaceKind {
    fn from(name: String) -> Self {
        Self::parse(&name).unwrap_or_default()
    }
}

impl From<WorkspaceKind> for &'static str {
    fn from(kind: WorkspaceKind) -> Self {
        kind.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoardRef {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub start_fen: String,
    #[serde(default)]
    pub content_json: String,
    #[serde(default = "default_revision")]
    pub revision: i64,
    #[serde(default = "default_mutable")]
    pub mutability: String,
    #[serde(default = "default_draft")]
    pub lifecycle: String,
    #[serde(default = "default_variant")]
    pub variant: String,
}

impl BoardRef {
    /// The board's moves, as stored in its content.
    pub fn moves(&self) -> Vec<String> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&self.content_json) else {
            return Vec::new();
        };
        value
            .get("moves")
            .and_then(|moves| moves.as_array())
            .map(|moves| {
                moves
                    .iter()
                    .filter_map(|mv| mv.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the board refuses writes and has to be copied first.
    pub fn locked(&self) -> bool {
        self.mutability == "locked" || self.lifecycle == "published"
    }

    /// The position the board starts from.
    pub fn start(&self) -> &str {
        if self.start_fen.is_empty() {
            START_FEN
        } else {
            &self.start_fen
        }
    }

    /// The board's line as a PGN the analysis board reads.
    pub fn pgn(&self) -> String {
        line_pgn(self.start(), &self.moves(), &self.variant)
    }
}

/// `content_json` with its moves replaced by `moves`; whatever else it holds
/// (shapes, annotations, notes, keys a newer build wrote) is kept.
pub fn with_moves(content_json: &str, moves: &[String]) -> String {
    let mut content = serde_json::from_str::<serde_json::Value>(content_json)
        .ok()
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    content["moves"] = serde_json::json!(moves);
    content.to_string()
}

/// Whether two move lists are one line, however each marks check and mate:
/// the board writes "Qh5+" where a stored line may say "Qh5".
pub fn same_moves(a: &[String], b: &[String]) -> bool {
    let bare = |san: &String| san.trim_end_matches(['+', '#']).to_owned();
    a.len() == b.len() && a.iter().map(bare).eq(b.iter().map(bare))
}

/// Whether two FENs are one position: the same pieces and side to move. The
/// other fields are spelled differently by different writers (a stored FEN may
/// omit the counters or name an en passant square the board drops).
pub fn same_start(a: &str, b: &str) -> bool {
    a.split_whitespace()
        .take(2)
        .eq(b.split_whitespace().take(2))
}

/// A title for a line kept as a board: its first moves ("1. e4 e5 2. Nf3"),
/// or None for a line with no moves.
pub fn line_title(start_fen: &str, moves: &[String]) -> Option<String> {
    const SHOWN: usize = 6;
    if moves.is_empty() {
        return None;
    }
    let mut title = String::new();
    for (ply, san) in moves.iter().take(SHOWN).enumerate() {
        let (number, white) = crate::review::numbered(ply, start_fen);
        if !title.is_empty() {
            title.push(' ');
        }
        if white {
            title.push_str(&format!("{number}. "));
        } else if ply == 0 {
            title.push_str(&format!("{number}… "));
        }
        title.push_str(san);
    }
    if moves.len() > SHOWN {
        title.push('…');
    }
    Some(title)
}

/// The value of tag `name` in a PGN's header, if it has one.
pub fn pgn_tag<'a>(pgn: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("[{name} \"");
    pgn.lines()
        .map(str::trim)
        .take_while(|line| line.starts_with('['))
        .find_map(|line| line.strip_prefix(open.as_str())?.strip_suffix("\"]"))
}

impl Workspace {
    /// A tab with nothing in it yet.
    pub fn new(key: u32, kind: WorkspaceKind, title: String) -> Self {
        Self {
            key,
            kind,
            game_id: None,
            game_database: None,
            title,
            pgn: String::new(),
            ply: 0,
            variant: default_variant(),
            preview_only: false,
            moves: Vec::new(),
            start_fen: String::new(),
            boards: Vec::new(),
            active_board: 0,
            board_line: false,
            server_id: None,
            session_id: None,
        }
    }

    /// Whether the tab holds moves nothing stores: an analysis line that is
    /// neither a Library game nor the open board's own line.
    pub fn unsaved_line(&self) -> bool {
        self.kind == WorkspaceKind::Analysis
            && self.game_id.is_none()
            && !self.board_line
            && !self.moves.is_empty()
    }

    /// The position the tab's line starts from. An older session kept it
    /// only in a PGN tag, if at all.
    pub fn line_start(&self) -> &str {
        if !self.start_fen.is_empty() {
            &self.start_fen
        } else {
            pgn_tag(&self.pgn, "FEN").unwrap_or(START_FEN)
        }
    }

    /// The PGN that puts the tab's line back on the board. A line from a
    /// set-up position or another variant is rebuilt from its kept start,
    /// which the board's own PGN of it leaves out. A session from before the
    /// start was kept restores its PGN as it is.
    pub fn shown_pgn(&self) -> String {
        let start = &self.start_fen;
        let plain = same_start(start, START_FEN) && self.variant == "standard";
        if self.game_id.is_some() || start.is_empty() || plain {
            self.pgn.clone()
        } else {
            line_pgn(start, &self.moves, &self.variant)
        }
    }

    /// The board this workspace is looking at, if it has any.
    pub fn active_board_ref(&self) -> Option<&BoardRef> {
        self.boards.get(self.active_board)
    }

    /// The board whose line is on screen, if the tab is on one.
    pub fn open_board(&self) -> Option<&BoardRef> {
        self.active_board_ref().filter(|_| self.board_line)
    }

    /// The server id, created on first use.
    pub fn backend(&self) -> Option<&str> {
        self.server_id.as_deref()
    }

    /// The Library game the tab shows, if any.
    pub fn game_id(&self) -> Option<i64> {
        self.game_id
    }

    /// Shows game `id` of the database file `database` (its path, as
    /// [`open_database`] gives it; `None` while the app does not know which
    /// file is open).
    pub fn show_game(&mut self, id: i64, database: Option<String>) {
        self.game_id = Some(id);
        self.game_database = database;
        self.board_line = false;
    }

    /// Lets go of the game: its id names another game, or none, in another file.
    pub fn forget_game(&mut self) {
        self.game_id = None;
        self.game_database = None;
    }

    /// Takes `open` to be the database file the server has open: a game of
    /// another file is let go, and a game whose file was not known (a session
    /// saved before tabs recorded it, a game opened before the app heard which
    /// file is open) is taken to be in `open`. Says whether it changed anything.
    pub fn settle_game(&mut self, open: &str) -> bool {
        match (self.game_id, self.game_database.as_deref()) {
            (None, _) => false,
            (Some(_), Some(file)) if file == open => false,
            (Some(_), Some(_)) => {
                self.forget_game();
                true
            }
            (Some(_), None) => {
                self.game_database = Some(open.to_owned());
                true
            }
        }
    }
}

/// The `kind` of tab that shows game `id`, if there is one: opening the game
/// that way again goes back to it. A tab of another kind is no match, because
/// the tab's kind decides which view it opens in.
pub fn game_tab(list: &[Workspace], kind: WorkspaceKind, id: i64) -> Option<u32> {
    list.iter()
        .find(|ws| ws.kind == kind && ws.game_id == Some(id))
        .map(|ws| ws.key)
}

/// The database file the server has open, as it lists it, if it lists it.
pub fn open_database(list: &[api::DatabaseInfo]) -> Option<String> {
    list.iter()
        .find(|database| database.current)
        .map(|database| database.path.clone())
}

fn default_revision() -> i64 {
    1
}

fn default_mutable() -> String {
    "mutable".into()
}

fn default_variant() -> String {
    "standard".into()
}

fn default_draft() -> String {
    "draft".into()
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Workspace {
    pub key: u32,
    #[serde(default)]
    pub kind: WorkspaceKind,
    /// A game id is a rowid of one database file, and names another game in
    /// any other: it is only ever set together with `game_database`.
    game_id: Option<i64>,
    // Saved sessions outlive the code that wrote them: every field but the
    // key has a default, so a session from an older version restores.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pgn: String,
    #[serde(default)]
    pub ply: usize,
    #[serde(default = "default_variant")]
    pub variant: String,
    #[serde(default)]
    pub preview_only: bool,
    #[serde(default)]
    pub moves: Vec<String>,
    /// Where the tab's line starts. The board's PGN of a line carries no FEN
    /// tag, so the start is kept beside it. Empty in older sessions.
    #[serde(default)]
    pub start_fen: String,
    #[serde(default)]
    pub boards: Vec<BoardRef>,
    #[serde(default)]
    pub active_board: usize,
    /// The line on screen is the active board's own, so a move is written to
    /// it. A session from before boards held lines has none.
    #[serde(default)]
    pub board_line: bool,
    #[serde(default)]
    pub server_id: Option<String>,
    /// The assistant conversation a pinned tab shows, if this tab is pinned.
    #[serde(default)]
    pub session_id: Option<String>,
    /// The database file `game_id` is in, if it was known.
    #[serde(default)]
    game_database: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub workspaces: Vec<Workspace>,
    pub active: u32,
    pub seq: u32,
    pub tab: String,
}

impl Session {
    /// Before a saved session is shown in a server that has `open` open: a
    /// tab whose game is in another file shows its moves without the game.
    pub fn settle_games(&mut self, open: &str) {
        api::games_are_in(open);
        for ws in &mut self.workspaces {
            ws.settle_game(open);
        }
    }
}

const SESSION_KEY: &str = "rbc.session.v1";
const RECENT_FILES_KEY: &str = "rbc.recentFiles";
const CLIENT_KEY: &str = "rbc.client";
const ACTIVE_AI_SESSION_KEY: &str = "rbc.ai.session";

const CLIENT_COOKIE: &str = "rbc_client";

/// The id in a cookie, which survives clearing localStorage.
fn cookie_client_id() -> Option<String> {
    // Read through the property rather than `Document::cookie`, which this
    // web-sys feature set does not expose.
    let document = web_sys::window()?.document()?;
    let cookies = js_sys::Reflect::get(&document, &wasm_bindgen::JsValue::from_str("cookie"))
        .ok()?
        .as_string()?;
    cookies.split(';').find_map(|pair| {
        let mut parts = pair.trim().splitn(2, '=');
        let name = parts.next()?;
        if name != CLIENT_COOKIE {
            return None;
        }
        parts.next().filter(|id| id.len() >= 8).map(str::to_string)
    })
}

fn remember_cookie(id: &str) {
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        let value = format!("{CLIENT_COOKIE}={id}; Max-Age=31536000; Path=/; SameSite=Lax");
        let _ = js_sys::Reflect::set(
            &document,
            &wasm_bindgen::JsValue::from_str("cookie"),
            &wasm_bindgen::JsValue::from_str(&value),
        );
    }
}

/// Stable per-browser id so server-side sessions never leak between clients.
///
/// It is kept in localStorage *and* in a cookie. Clearing site data wipes one
/// of them; holding both means "clear localStorage and reload" still finds the
/// session the server is holding, which is the whole point of storing it.
pub fn client_id() -> String {
    if let Some(id) = store::get(CLIENT_KEY).filter(|id| id.len() >= 8) {
        remember_cookie(&id);
        return id;
    }
    if let Some(id) = cookie_client_id() {
        // Restore the id the browser forgot, so the server session is reused
        // rather than abandoned under a new name.
        store::set(CLIENT_KEY, &id);
        return id;
    }
    let id = format!(
        "c{}-{}",
        js_sys::Date::now() as u64,
        (js_sys::Math::random() * 1_000_000_000.0) as u64
    );
    store::set(CLIENT_KEY, &id);
    remember_cookie(&id);
    id
}

pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Home => "home",
        Tab::Train => "train",
        Tab::Workbench => "workbench",
        Tab::Engines => "engines",
        Tab::Tournaments => "tournaments",
        Tab::Database => "database",
        Tab::Analysis => "analysis",
        Tab::Review => "review",
        Tab::Assistant => "assistant",
        Tab::Play => "play",
        Tab::Study => "study",
        Tab::Compare => "compare",
        Tab::Practice => "practice",
        Tab::Openings => "openings",
        Tab::Puzzles => "puzzles",
        Tab::Stats => "stats",
        Tab::Settings => "settings",
        Tab::Blank => "newtab",
    }
}

pub fn tab_from_name(name: &str) -> Option<Tab> {
    Some(match name {
        "home" => Tab::Home,
        "train" => Tab::Train,
        "workbench" => Tab::Workbench,
        "engines" => Tab::Engines,
        "tournaments" => Tab::Tournaments,
        "database" => Tab::Database,
        "analysis" => Tab::Analysis,
        "review" => Tab::Review,
        "assistant" => Tab::Assistant,
        "play" => Tab::Play,
        // The old Play AI page is part of Play now.
        "play-ai" => Tab::Play,
        "study" => Tab::Study,
        "compare" => Tab::Compare,
        "practice" => Tab::Practice,
        "openings" => Tab::Openings,
        "puzzles" => Tab::Puzzles,
        "stats" => Tab::Stats,
        "settings" => Tab::Settings,
        "newtab" => Tab::Blank,
        _ => return None,
    })
}

pub fn read_session() -> Option<Session> {
    store::get_json(SESSION_KEY)
}

pub fn read_recent_files() -> Vec<(String, usize)> {
    store::get_json(RECENT_FILES_KEY).unwrap_or_default()
}

pub fn write_recent_files(files: &[(String, usize)]) {
    store::set_json(RECENT_FILES_KEY, files);
}

/// Keeps a serialised `Session` in this browser.
pub fn write_session(raw: &str) {
    store::set(SESSION_KEY, raw);
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeItem {
    pub path: String,
    pub ply: usize,
    pub san: String,
    pub depth: usize,
    /// The index of the move before this one on its line.
    pub prev: Option<usize>,
    pub clock: Option<String>,
}

/// The moves from the start to `items[index]`, along its own line.
pub fn tree_line(items: &[TreeItem], index: usize) -> Vec<String> {
    let mut line = Vec::new();
    let mut at = Some(index);
    while let Some(i) = at {
        line.push(items[i].san.clone());
        at = items[i].prev;
    }
    line.reverse();
    line
}

/// Saves text as a file the browser downloads (a Blob, so large files are fine).
pub fn download(name: &str, text: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(text));
    let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    if let Ok(anchor) = document.create_element("a")
        && let Ok(anchor) = anchor.dyn_into::<web_sys::HtmlAnchorElement>()
    {
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();
    }
    // Later, not now: a desktop webview may still be reading it.
    gloo_timers::callback::Timeout::new(60_000, move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    })
    .forget();
}

/// How `read_file_as` reads a file.
#[derive(Clone, Copy)]
pub enum ReadAs {
    Text,
    DataUrl,
}

/// Reads a picked or dropped file and calls `done` with its contents, or with
/// `None` when the browser could not read it (a folder, a file that is gone).
pub fn read_file_as(
    file: &web_sys::File,
    how: ReadAs,
    done: impl FnOnce(Option<String>) + 'static,
) {
    let Ok(reader) = web_sys::FileReader::new() else {
        done(None);
        return;
    };
    let finished = reader.clone();
    // `loadend` comes after a failed read too; `load` only after a good one.
    let on_end = Closure::once_into_js(move || {
        done(finished.result().ok().and_then(|value| value.as_string()));
    });
    reader.set_onloadend(Some(on_end.unchecked_ref()));
    let _ = match how {
        ReadAs::Text => reader.read_as_text(file),
        ReadAs::DataUrl => reader.read_as_data_url(file),
    };
}

pub fn clock_of(node: &api::PgnNode) -> Option<String> {
    for comment in [node.pre_comment.as_ref(), node.post_comment.as_ref()]
        .into_iter()
        .flatten()
    {
        if let Some(start) = comment.find("[%clk ") {
            let rest = &comment[start + 6..];
            if let Some(end) = rest.find(']') {
                return Some(rest[..end].to_owned());
            }
        }
    }
    None
}

pub fn flatten_nodes(
    nodes: &[api::PgnNode],
    prefix: &str,
    ply0: usize,
    depth: usize,
    mut prev: Option<usize>,
    out: &mut Vec<TreeItem>,
) {
    for (i, node) in nodes.iter().enumerate() {
        let path = format!("{prefix}{i}");
        let index = out.len();
        out.push(TreeItem {
            path: path.clone(),
            ply: ply0 + i,
            san: node.san.clone(),
            depth,
            prev,
            clock: clock_of(node),
        });
        // A variation replaces this move, so it branches from the position
        // *before* it, not from the line that already contains it.
        for (j, variation) in node.variations.iter().enumerate() {
            flatten_nodes(
                variation,
                &format!("{path}~{j}."),
                ply0 + i,
                depth + 1,
                prev,
                out,
            );
        }
        prev = Some(index);
    }
}

pub fn tree_items(nodes: &[api::PgnNode]) -> Vec<TreeItem> {
    let mut out = Vec::new();
    flatten_nodes(nodes, "", 0, 0, None, &mut out);
    out
}

pub fn plain_items(sans: &[String]) -> Vec<TreeItem> {
    sans.iter()
        .enumerate()
        .map(|(i, san)| TreeItem {
            path: i.to_string(),
            ply: i,
            san: san.clone(),
            depth: 0,
            prev: i.checked_sub(1),
            clock: None,
        })
        .collect()
}

pub fn line_pgn(fen: &str, sans: &[String], variant: &str) -> String {
    let mut out = String::new();
    let mut has_tags = false;
    if !variant.is_empty() && variant != "standard" {
        out.push_str(&format!("[Variant \"{variant}\"]\n"));
        has_tags = true;
    }
    if fen != START_FEN && !fen.is_empty() {
        out.push_str(&format!("[SetUp \"1\"]\n[FEN \"{fen}\"]\n"));
        has_tags = true;
    }
    if has_tags {
        out.push('\n');
    }
    for (ply, san) in sans.iter().enumerate() {
        let (number, white) = crate::review::numbered(ply, fen);
        if white {
            out.push_str(&format!("{number}. "));
        } else if ply == 0 {
            out.push_str(&format!("{number}... "));
        }
        out.push_str(san);
        out.push(' ');
    }
    out.push('*');
    out
}

/// "White vs Black · 1-0", and the variant when it is not standard chess.
pub fn game_title(white: &str, black: &str, result: &str, variant: Option<&str>) -> String {
    let title = format!("{white} vs {black} · {result}");
    match variant.filter(|variant| *variant != "standard") {
        Some(variant) => format!("{title} · {variant}"),
        None => title,
    }
}

/// A game's main line as a PGN for a board.
pub fn game_pgn(game: &api::Game) -> String {
    line_pgn(&game.fen, &game.sans(), game.variant_name())
}

pub fn find_annotation<'a>(
    anns: &'a [api::Annotation],
    path: &str,
    ply: i64,
) -> Option<&'a api::Annotation> {
    anns.iter()
        .find(|a| a.path.as_deref() == Some(path))
        .or_else(|| {
            anns.iter()
                .find(|a| a.path.as_deref().map(str::is_empty).unwrap_or(true) && a.ply == ply)
        })
}

pub fn annotation_shapes(ann: Option<&api::Annotation>) -> Vec<brick_chess::Shape> {
    ann.and_then(|a| a.shapes.as_deref())
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default()
}

pub fn eval_value(row: &api::EvalRow) -> f64 {
    if let Some(mate) = row.mate {
        if mate > 0 { 1200.0 } else { -1200.0 }
    } else {
        row.cp.unwrap_or(0) as f64
    }
}

pub fn pieces_from_fen(fen: &str) -> [Option<char>; 64] {
    let mut out = [None; 64];
    let board = fen.split_whitespace().next().unwrap_or_default();
    let mut rank: i32 = 7;
    let mut file = 0usize;
    for ch in board.chars() {
        match ch {
            '/' => {
                rank -= 1;
                file = 0;
            }
            '1'..='8' => file += ch.to_digit(10).unwrap_or(0) as usize,
            _ => {
                if (0..8).contains(&rank) && file < 8 {
                    out[rank as usize * 8 + file] = Some(ch);
                    file += 1;
                }
            }
        }
    }
    out
}

/// The placement field of a FEN, the reverse of `pieces_from_fen`.
pub fn placement_from_pieces(pieces: &[Option<char>; 64]) -> String {
    let mut placement = String::new();
    for rank in (0..8).rev() {
        let mut empty = 0;
        for file in 0..8 {
            match pieces[rank * 8 + file] {
                Some(ch) => {
                    if empty > 0 {
                        placement.push_str(&empty.to_string());
                        empty = 0;
                    }
                    placement.push(ch);
                }
                None => empty += 1,
            }
        }
        if empty > 0 {
            placement.push_str(&empty.to_string());
        }
        if rank > 0 {
            placement.push('/');
        }
    }
    placement
}

pub fn fen_from_editor(
    pieces: &[Option<char>; 64],
    turn: &str,
    castling: &str,
    ep: &str,
) -> String {
    let placement = placement_from_pieces(pieces);
    let castling = if castling.is_empty() { "-" } else { castling };
    let ep = if ep.trim().is_empty() { "-" } else { ep.trim() };
    format!("{placement} {turn} {castling} {ep} 0 1")
}

pub fn piece_glyph(ch: char) -> &'static str {
    match ch {
        'K' => "♔",
        'Q' => "♕",
        'R' => "♖",
        'B' => "♗",
        'N' => "♘",
        'P' => "♙",
        'k' => "♚",
        'q' => "♛",
        'r' => "♜",
        'b' => "♝",
        'n' => "♞",
        'p' => "♟",
        _ => "·",
    }
}

pub fn parse_time_control(value: &str) -> Option<(i64, i64)> {
    let value = value.trim();
    if value.is_empty() || value.contains('/') {
        return None;
    }
    let (base, inc) = value.split_once('+').unwrap_or((value, "0"));
    let base = base.parse::<i64>().ok()?;
    // Both come from an imported PGN tag: a day at most, so clocks never overflow.
    let inc = inc
        .parse::<i64>()
        .ok()
        .filter(|inc| (0..=86_400).contains(inc))
        .unwrap_or(0);
    (base > 0 && base <= 86_400).then_some((base, inc))
}

pub fn clock_pgn(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

pub fn format_clock(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// An engine score as shown: "M3", "+0.35", or "—" when there is none.
pub fn score_text(cp: Option<i32>, mate: Option<i32>) -> String {
    match (mate, cp) {
        (Some(mate), _) => format!("M{mate}"),
        (None, Some(cp)) => format!("{:+.2}", f64::from(cp) / 100.0),
        (None, None) => "—".to_owned(),
    }
}

pub fn eval_text(row: &api::EvalRow) -> String {
    score_text(Some(row.cp.unwrap_or(0)), row.mate)
}

/// Win chance (0 to 100) for a centipawn score, on the Lichess curve.
pub fn win_pct(cp: i32) -> f64 {
    Eval::Cp(cp).win_percent()
}

/// White's share of the eval bar (0 to 100) and its label, from an engine score
/// given for the side to move. `mate` > 0: the side to move mates; 0: it is mated.
pub fn eval_bar(cp: Option<i32>, mate: Option<i32>, white_to_move: bool) -> Option<(f64, String)> {
    if let Some(m) = mate {
        let white_wins = (m > 0) == white_to_move;
        let label = if m == 0 {
            "#".to_owned()
        } else {
            format!("M{}", m.abs())
        };
        return Some((if white_wins { 100.0 } else { 0.0 }, label));
    }
    let white_cp = if white_to_move { cp? } else { -cp? };
    Some((
        win_pct(white_cp),
        format!("{:+.1}", f64::from(white_cp) / 100.0),
    ))
}

/// A stored eval as a graph point: the ply, and White's winning chances
/// measured down from the top. `white_first`: White made the game's first move.
pub fn eval_point(row: &api::EvalRow, white_first: bool) -> (f64, f64) {
    // Row `ply` is the position after `ply` moves, scored for the side to
    // move, who is the one to make move `ply`.
    let white_moves = crate::review::is_white(row.ply as usize, white_first);
    let value = eval_value(row);
    let white = if white_moves { value } else { -value };
    // Winning chances, so a 6-pawn swing in a lost position looks as small as
    // it is (the Lichess curve).
    (row.ply as f64, 100.0 - win_pct(white as i32))
}

/// The assistant session the tab was last showing, if any.
pub fn read_active_ai_session() -> Option<String> {
    store::get(ACTIVE_AI_SESSION_KEY)
}

/// Remember which assistant session is open, so a reload returns to it.
pub fn write_active_ai_session(id: Option<&str>) {
    match id {
        Some(id) => store::set(ACTIVE_AI_SESSION_KEY, id),
        None => store::remove(ACTIVE_AI_SESSION_KEY),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_kind_is_saved_by_name_and_an_unknown_one_is_an_analysis() {
        for kind in WorkspaceKind::ALL {
            let saved = serde_json::to_string(&kind).expect("a name");
            assert_eq!(saved, format!("\"{}\"", kind.as_str()));
            assert_eq!(
                serde_json::from_str::<WorkspaceKind>(&saved).expect("a kind"),
                kind
            );
        }
        assert_eq!(
            serde_json::from_str::<WorkspaceKind>("\"play\"").expect("a kind"),
            WorkspaceKind::Analysis
        );
        assert_eq!(WorkspaceKind::parse(""), None);
    }

    #[test]
    fn a_line_is_numbered_from_its_start_position() {
        let sans = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            line_pgn(START_FEN, &sans(&["e4", "e5", "Nf3"]), "standard"),
            "1. e4 e5 2. Nf3 *"
        );
        let black = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 23";
        let pgn = line_pgn(black, &sans(&["e5", "Nf3", "Nc6"]), "standard");
        assert!(pgn.starts_with("[SetUp \"1\"]\n[FEN \""), "{pgn}");
        assert!(pgn.ends_with("\n23... e5 24. Nf3 Nc6 *"), "{pgn}");
    }

    #[test]
    fn a_game_is_titled_with_its_variant_unless_it_is_standard() {
        let title = |variant| game_title("A", "B", "1-0", variant);
        assert_eq!(title(None), "A vs B · 1-0");
        assert_eq!(title(Some("standard")), "A vs B · 1-0");
        assert_eq!(title(Some("atomic")), "A vs B · 1-0 · atomic");
    }

    #[test]
    fn a_time_control_from_a_pgn_is_at_most_a_day() {
        assert_eq!(parse_time_control("300+2"), Some((300, 2)));
        assert_eq!(parse_time_control("600"), Some((600, 0)));
        assert_eq!(
            parse_time_control("300+9000000000000000000"),
            Some((300, 0))
        );
        assert_eq!(parse_time_control("300+-5"), Some((300, 0)));
        assert_eq!(parse_time_control("90000+0"), None);
    }

    #[test]
    fn a_placement_survives_being_taken_apart() {
        for placement in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR",
            "r3k2r/1p4p1/8/3Pp3/7b/P6q/8/4K3",
        ] {
            assert_eq!(
                placement_from_pieces(&pieces_from_fen(placement)),
                placement
            );
        }
    }

    #[test]
    fn scores_read_as_pawns_or_mate() {
        assert_eq!(score_text(Some(35), None), "+0.35");
        assert_eq!(score_text(Some(-120), None), "-1.20");
        assert_eq!(score_text(Some(10), Some(3)), "M3");
        assert_eq!(score_text(None, None), "—");
    }

    #[test]
    fn an_eval_is_plotted_for_white_whoever_moved_first() {
        let row = |ply| api::EvalRow {
            ply,
            depth: 15,
            cp: Some(100),
            mate: None,
        };
        // +1 for the side to move; y is measured down, so under 50 is White ahead.
        assert!(eval_point(&row(0), true).1 < 50.0);
        assert!(eval_point(&row(1), true).1 > 50.0);
        assert!(eval_point(&row(0), false).1 > 50.0);
        assert!(eval_point(&row(1), false).1 < 50.0);
    }

    #[test]
    fn saved_data_from_an_older_version_still_loads() {
        let ws: super::Workspace =
            serde_json::from_str(r#"{"key": 3, "game_id": null}"#).expect("old tab");
        assert_eq!(
            (ws.key, ws.variant.as_str(), ws.moves.len()),
            (3, "standard", 0)
        );
        let keys: crate::board::Keybinds =
            serde_json::from_str(r#"{"flip": "x"}"#).expect("old keys");
        assert_eq!(keys.flip, "x");
        assert_eq!(keys.next, crate::board::Keybinds::default().next);
    }

    #[test]
    fn a_restored_tab_keeps_only_a_game_of_the_open_database() {
        // The cdp_workspace_restore fixture's shape: tabs saved before they
        // recorded their file.
        let mut session: Session = serde_json::from_str(
            r#"{"workspaces": [
                {"key": 41, "kind": "analysis", "game_id": 7, "pgn": "1. e4 *", "moves": ["e4"]},
                {"key": 42, "kind": "review", "game_id": 8, "game_database": "/db/club.db"},
                {"key": 43, "kind": "analysis", "game_id": 9, "game_database": "/db/old.db",
                 "pgn": "1. d4 *", "moves": ["d4"]},
                {"key": 44, "kind": "database", "game_id": null}
            ], "active": 42, "seq": 45, "tab": "analysis"}"#,
        )
        .expect("a saved session");
        session.settle_games("/db/club.db");
        let games: Vec<_> = session.workspaces.iter().map(Workspace::game_id).collect();
        assert_eq!(games, [Some(7), Some(8), None, None]);
        let other = &session.workspaces[2];
        assert_eq!(
            (other.moves.as_slice(), other.pgn.as_str()),
            (&["d4".to_owned()][..], "1. d4 *"),
            "the tab keeps its moves"
        );

        // The unrecorded game is now known to be in club.db: after a restart
        // into another file it goes too.
        let saved = serde_json::to_string(&session).expect("saved");
        let mut session: Session = serde_json::from_str(&saved).expect("restored");
        session.settle_games("/db/other.db");
        assert!(session.workspaces.iter().all(|ws| ws.game_id().is_none()));
    }

    #[test]
    fn a_game_opened_before_the_open_file_was_known_takes_the_first_one_heard_of() {
        let mut ws = Workspace::new(1, WorkspaceKind::Analysis, String::new());
        ws.show_game(5, None);
        assert!(ws.settle_game("/db/a.db"), "the file is recorded");
        assert!(!ws.settle_game("/db/a.db"), "nothing left to record");
        assert_eq!(ws.game_id(), Some(5));
        assert!(ws.settle_game("/db/b.db"), "another file is open now");
        assert_eq!(ws.game_id(), None);
        assert!(!ws.settle_game("/db/a.db"), "no game, nothing to settle");
    }

    #[test]
    fn a_game_under_review_opens_in_an_analysis_tab_of_its_own() {
        let tab = |key, kind, game| {
            let mut ws = Workspace::new(key, kind, String::new());
            ws.show_game(game, None);
            ws
        };
        let list = [
            tab(1, WorkspaceKind::Review, 7),
            tab(2, WorkspaceKind::Analysis, 8),
        ];
        assert_eq!(game_tab(&list, WorkspaceKind::Analysis, 7), None);
        assert_eq!(game_tab(&list, WorkspaceKind::Review, 7), Some(1));
        assert_eq!(game_tab(&list, WorkspaceKind::Analysis, 8), Some(2));
        assert_eq!(game_tab(&list, WorkspaceKind::Review, 8), None);
    }

    #[test]
    fn the_curve_is_even_at_zero_and_symmetric() {
        assert!((win_pct(0) - 50.0).abs() < 1e-9);
        assert!((win_pct(300) - 75.1).abs() < 0.1, "{}", win_pct(300));
        assert!((win_pct(300) + win_pct(-300) - 100.0).abs() < 1e-9);
        // Clamped: a huge score is not past 100.
        assert!(win_pct(100_000) < 100.0 && win_pct(100_000) > 97.0);
    }

    #[test]
    fn scores_turn_to_white_point_of_view() {
        let (w, label) = eval_bar(Some(300), None, true).unwrap();
        assert!(w > 70.0 && label == "+3.0");
        // +3 for Black to move is bad for White.
        let (w, label) = eval_bar(Some(300), None, false).unwrap();
        assert!(w < 30.0 && label == "-3.0");
    }

    #[test]
    fn mates_fill_or_empty_the_bar() {
        assert_eq!(eval_bar(None, Some(2), true), Some((100.0, "M2".into())));
        assert_eq!(eval_bar(None, Some(2), false), Some((0.0, "M2".into())));
        assert_eq!(eval_bar(None, Some(-3), true), Some((0.0, "M3".into())));
        // Mated: the side to move has lost.
        assert_eq!(eval_bar(Some(0), Some(0), false), Some((100.0, "#".into())));
        assert_eq!(eval_bar(None, None, true), None);
    }

    #[test]
    fn a_line_written_to_a_board_keeps_the_rest_of_its_content() {
        let content = r#"{"moves":["d4"],"notes_md":"Prep","ply_shapes":{"0":[]},"future":1}"#;
        let written: serde_json::Value =
            serde_json::from_str(&with_moves(content, &["e4".into(), "e5".into()])).unwrap();
        assert_eq!(written["moves"], serde_json::json!(["e4", "e5"]));
        assert_eq!(written["notes_md"], "Prep");
        assert_eq!(written["future"], 1);
        let fresh: serde_json::Value =
            serde_json::from_str(&with_moves("", &["e4".into()])).unwrap();
        assert_eq!(fresh, serde_json::json!({"moves": ["e4"]}));
    }

    #[test]
    fn every_listed_variant_has_a_name_in_both_languages() {
        for (value, english) in VARIANTS {
            assert_eq!(variant_label("en", value), english);
            assert!(!variant_label("es", value).is_empty());
        }
        assert_eq!(variant_label("es", "fischerandom"), "fischerandom");
    }

    #[test]
    fn a_line_is_the_same_however_it_marks_check() {
        let line = |moves: &[&str]| moves.iter().map(|m| m.to_string()).collect::<Vec<_>>();
        assert!(same_moves(&line(&["e4", "Qh5+"]), &line(&["e4", "Qh5"])));
        assert!(!same_moves(&line(&["e4"]), &line(&["e4", "e5"])));
        assert!(!same_moves(&line(&["e4", "Qh5"]), &line(&["e4", "Qh4"])));
    }

    #[test]
    fn a_kept_line_is_titled_by_its_first_moves() {
        let moves: Vec<String> = ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            line_title(START_FEN, &moves).as_deref(),
            Some("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6…")
        );
        let black = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        assert_eq!(line_title(black, &["e5".into()]).as_deref(), Some("1… e5"));
        assert_eq!(line_title(START_FEN, &[]), None);
    }

    #[test]
    fn a_pgn_tag_is_read_from_the_header_only() {
        let fen = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";
        let pgn = line_pgn(fen, &["Rf8".into()], "chess960");
        assert_eq!(pgn_tag(&pgn, "FEN"), Some(fen));
        assert_eq!(pgn_tag(&pgn, "Variant"), Some("chess960"));
        assert_eq!(pgn_tag("1. e4 [FEN \"x\"] *", "FEN"), None);
    }

    #[test]
    fn a_tab_knows_where_its_line_starts() {
        let fen = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";
        let mut ws = Workspace::new(1, WorkspaceKind::Analysis, "Analysis".into());
        assert_eq!(ws.line_start(), START_FEN);
        // An older session kept it only in its PGN.
        ws.pgn = line_pgn(fen, &[], "standard");
        assert_eq!(ws.line_start(), fen);
        // The board's PGN of a line has no FEN tag: the kept start wins.
        ws.pgn = "[Event \"BrickChess\"]\n\n1. Rf8 *".into();
        ws.start_fen = fen.into();
        assert_eq!(ws.line_start(), fen);
    }

    #[test]
    fn a_line_from_a_set_up_position_is_shown_from_that_position() {
        let fen = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";
        let mut ws = Workspace::new(1, WorkspaceKind::Analysis, "Analysis".into());
        ws.pgn = "[Event \"BrickChess\"]\n\n1. Rf8 *".into();
        ws.moves = vec!["Rf8".into()];
        ws.start_fen = fen.into();
        let shown = ws.shown_pgn();
        assert_eq!(pgn_tag(&shown, "FEN"), Some(fen));
        assert!(shown.contains("Rf8"));
        // From the standard start, the board's own PGN is put back unchanged.
        ws.start_fen = START_FEN.into();
        assert_eq!(ws.shown_pgn(), ws.pgn);
        // An older session's PGN is its whole line.
        ws.start_fen = String::new();
        ws.moves = Vec::new();
        ws.pgn = line_pgn(fen, &["Rf8".into()], "standard");
        assert_eq!(ws.shown_pgn(), ws.pgn);
    }

    #[test]
    fn one_position_is_one_start_however_its_fen_is_spelled() {
        assert!(same_start(
            START_FEN,
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
        ));
        assert!(!same_start(START_FEN, "8/8/8/8/8/2k5/5R2/7K w - - 0 1"));
        assert!(!same_start(
            START_FEN,
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1"
        ));
    }

    #[test]
    fn a_tree_line_follows_its_branch_back_to_the_start() {
        let nodes = api::parse_movetext(
            r#"[
                {"san":"e4"},
                {"san":"e5","variations":[[{"san":"c5"},{"san":"Nf3","variations":[[{"san":"Nc3"}]]}]]},
                {"san":"Nf3"}
            ]"#,
        );
        let items = tree_items(&nodes);
        let line = |path: &str| {
            let index = items.iter().position(|item| item.path == path).expect(path);
            tree_line(&items, index)
        };
        assert_eq!(line("0"), ["e4"]);
        assert_eq!(line("2"), ["e4", "e5", "Nf3"]);
        // A variation replaces its move: it starts from the position before it.
        assert_eq!(line("1~0.0"), ["e4", "c5"]);
        assert_eq!(line("1~0.1"), ["e4", "c5", "Nf3"]);
        assert_eq!(line("1~0.1~0.0"), ["e4", "c5", "Nc3"]);
        assert_eq!(
            tree_line(&plain_items(&["d4".into(), "d5".into()]), 1),
            ["d4", "d5"]
        );
    }
}
