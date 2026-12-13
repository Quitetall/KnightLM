//! Every signal the app shares, created once in `AppState::new()`, grouped by
//! the part of the app that owns it.
//!
//! Signals are `Copy`, so each area and the whole state are too: pass `AppState`
//! by value to a view or a handler, which names the areas it uses
//! (`let ShellState { status, .. } = ctx.shell;`). A new piece of shared state
//! is one field and one initialiser in its area.

use leptos::prelude::*;

use crate::api;
use crate::api::*;
use crate::board::Keybinds;
use crate::model::*;
use brick_chess::Shape;

#[derive(Clone, Copy)]
pub struct AppState {
    pub shell: ShellState,
    pub settings: SettingsState,
    pub analysis: AnalysisState,
    pub editor: EditorState,
    pub clock: ClockState,
    pub dock: DockState,
    pub library: LibraryState,
    pub accounts: AccountsState,
    pub practice: PracticeState,
    pub puzzles: PuzzlesState,
    pub openings: OpeningState,
    pub assistant: AssistantState,
}

impl AppState {
    pub fn new() -> Self {
        let shell = ShellState::new();
        Self {
            shell,
            settings: SettingsState::new(crate::look::current()),
            analysis: AnalysisState::new(shell),
            editor: EditorState::new(),
            clock: ClockState::new(),
            dock: DockState::new(),
            library: LibraryState::new(),
            accounts: AccountsState::new(),
            practice: PracticeState::new(),
            puzzles: PuzzlesState::new(),
            openings: OpeningState::new(),
            assistant: AssistantState::new(),
        }
    }
}

/// The window around the pages: the tab strip and its workspaces, the command
/// bar, the status line, notices, the board strip and the saved session.
#[derive(Clone, Copy)]
pub struct ShellState {
    pub tab: RwSignal<Tab>,
    /// The match the Play page shows: You opens one there.
    pub play_match_id: RwSignal<Option<String>>,
    /// The study the Study page shows: You opens one there.
    pub study_id: RwSignal<Option<String>>,
    pub workspaces: RwSignal<Vec<Workspace>>,
    /// The command bar (`/`, Ctrl+K) is open.
    pub palette_open: RwSignal<bool>,
    /// The keyboard shortcut sheet (`?`) is open.
    pub keys_open: RwSignal<bool>,
    /// The tab whose context menu is open, and where (client x, y).
    pub tab_menu: RwSignal<Option<(u32, i32, i32)>>,
    /// The tab waiting on the unsaved-moves prompt.
    pub confirm_close: RwSignal<Option<u32>>,
    /// The tab being dragged in the strip.
    pub drag_ws: RwSignal<Option<u32>>,
    pub active_ws: RwSignal<u32>,
    pub ws_seq: RwSignal<u32>,
    pub renaming_ws: RwSignal<Option<u32>>,
    pub rename_text: RwSignal<String>,
    pub session_restored: RwSignal<bool>,
    pub status: RwSignal<String>,
    /// The last board error, shown in the strip.
    pub boards_msg: RwSignal<String>,
    /// Whether a board request is in flight.
    pub boards_busy: RwSignal<bool>,
    /// The workspace key a board would be moved to.
    pub board_move_target: RwSignal<String>,
    /// Closed server workspaces that hold boards, as the board tree lists them.
    pub closed_workspaces: RwSignal<Vec<rbc_wire::Workspace>>,
    /// How many older sessions were set aside, while the notice is shown.
    pub reset_notice: RwSignal<Option<i64>>,
    /// The server copy of the session: only the newest change is sent.
    pub session_save: crate::latest::Latest,
}

impl ShellState {
    fn new() -> Self {
        Self {
            tab: RwSignal::new(Tab::Home),
            play_match_id: RwSignal::new(None::<String>),
            study_id: RwSignal::new(None),
            palette_open: RwSignal::new(false),
            keys_open: RwSignal::new(false),
            tab_menu: RwSignal::new(None),
            confirm_close: RwSignal::new(None),
            drag_ws: RwSignal::new(None),
            workspaces: RwSignal::new(Vec::<Workspace>::new()),
            active_ws: RwSignal::new(0u32),
            ws_seq: RwSignal::new(1u32),
            renaming_ws: RwSignal::new(None::<u32>),
            rename_text: RwSignal::new(String::new()),
            session_restored: RwSignal::new(false),
            status: RwSignal::new(String::new()),
            boards_msg: RwSignal::new(String::new()),
            boards_busy: RwSignal::new(false),
            board_move_target: RwSignal::new(String::new()),
            closed_workspaces: RwSignal::new(Vec::new()),
            reset_notice: RwSignal::new(None),
            session_save: crate::latest::Latest::new(),
        }
    }
}

/// The saved settings, one signal each so a view redraws only for the setting
/// it shows, and the Settings page's working state.
#[derive(Clone, Copy)]
pub struct SettingsState {
    pub settings_engine: RwSignal<String>,
    pub settings_model: RwSignal<String>,
    pub settings_depth: RwSignal<u32>,
    pub settings_theme: RwSignal<String>,
    /// The app's look (`styles/tokens.css`); `crate::look` applies it to the page.
    pub ui_look: RwSignal<String>,
    pub settings_pieces: RwSignal<String>,
    pub settings_light: RwSignal<String>,
    pub settings_dark: RwSignal<String>,
    pub settings_coords: RwSignal<bool>,
    pub language: RwSignal<String>,
    pub settings_threads: RwSignal<u32>,
    pub settings_hash: RwSignal<u32>,
    pub settings_syzygy: RwSignal<String>,
    pub settings_variant_engine: RwSignal<String>,
    pub animate_last_move: RwSignal<bool>,
    pub sound_enabled: RwSignal<bool>,
    pub sound_theme: RwSignal<String>,
    pub sound_volume: RwSignal<u32>,
    pub piece_animation_ms: RwSignal<u32>,
    pub puzzle_rating: RwSignal<i32>,
    pub profile_name: RwSignal<String>,
    pub profile_player: RwSignal<String>,
    pub keybinds: RwSignal<Keybinds>,
    pub engines: RwSignal<Vec<EngineEntry>>,
    pub settings_status: RwSignal<String>,
    pub pending_settings: RwSignal<Option<api::Settings>>,
    pub saving_settings: RwSignal<bool>,
    /// Settings came from the server. Until they do, the signals hold
    /// defaults, and saving them would overwrite the saved settings.
    pub settings_loaded: RwSignal<bool>,
    pub custom_sets: RwSignal<Vec<api::PieceSet>>,
    pub piece_set_name: RwSignal<String>,
    pub piece_set_msg: RwSignal<String>,
    pub piece_upload_busy: RwSignal<bool>,
    pub vision: RwSignal<Option<VisionStatus>>,
    pub vision_busy: RwSignal<bool>,
    pub vision_msg: RwSignal<String>,
    pub sound_msg: RwSignal<String>,
    pub new_engine_name: RwSignal<String>,
    pub new_engine_path: RwSignal<String>,
    pub engine_dialog: RwSignal<Option<usize>>,
    pub engine_test: RwSignal<Option<EngineInfo>>,
    pub engine_test_busy: RwSignal<bool>,
    /// The open engine dialog's test: an answer applies only while the dialog
    /// that asked is still open on that engine.
    pub engine_test_load: crate::latest::Latest,
}

impl SettingsState {
    /// `look` is the page's look until the saved one loads.
    fn new(look: String) -> Self {
        Self {
            settings_engine: RwSignal::new(String::new()),
            settings_model: RwSignal::new(String::new()),
            settings_depth: RwSignal::new(15u32),
            settings_theme: RwSignal::new("look".to_string()),
            ui_look: RwSignal::new(look),
            settings_pieces: RwSignal::new("cburnett".to_string()),
            settings_light: RwSignal::new("#eeeed2".to_string()),
            settings_dark: RwSignal::new("#769656".to_string()),
            settings_coords: RwSignal::new(true),
            language: RwSignal::new("en".to_string()),
            settings_threads: RwSignal::new(0u32),
            settings_hash: RwSignal::new(0u32),
            settings_syzygy: RwSignal::new(String::new()),
            settings_variant_engine: RwSignal::new(String::new()),
            animate_last_move: RwSignal::new(false),
            sound_enabled: RwSignal::new(true),
            sound_theme: RwSignal::new("sfx".to_string()),
            sound_volume: RwSignal::new(70u32),
            piece_animation_ms: RwSignal::new(0u32),
            puzzle_rating: RwSignal::new(1500i32),
            profile_name: RwSignal::new("Player".to_string()),
            profile_player: RwSignal::new(String::new()),
            keybinds: RwSignal::new(Keybinds::default()),
            engines: RwSignal::new(Vec::<api::EngineEntry>::new()),
            settings_status: RwSignal::new(String::new()),
            pending_settings: RwSignal::new(None::<api::Settings>),
            saving_settings: RwSignal::new(false),
            settings_loaded: RwSignal::new(false),
            custom_sets: RwSignal::new(Vec::<api::PieceSet>::new()),
            piece_set_name: RwSignal::new(String::new()),
            piece_set_msg: RwSignal::new(String::new()),
            piece_upload_busy: RwSignal::new(false),
            vision: RwSignal::new(None::<api::VisionStatus>),
            vision_busy: RwSignal::new(false),
            vision_msg: RwSignal::new(String::new()),
            sound_msg: RwSignal::new(String::new()),
            new_engine_name: RwSignal::new(String::new()),
            new_engine_path: RwSignal::new(String::new()),
            engine_dialog: RwSignal::new(None::<usize>),
            engine_test: RwSignal::new(None::<api::EngineInfo>),
            engine_test_busy: RwSignal::new(false),
            engine_test_load: crate::latest::Latest::new(),
        }
    }

    /// Show the settings the server holds. Every field is named, so a setting
    /// added to `api::Settings` does not compile until it is shown here.
    pub fn load(self, saved: api::Settings) {
        let api::Settings {
            engine_path,
            model_url,
            depth,
            theme,
            ui_look,
            pieces,
            board_light,
            board_dark,
            show_coords,
            language,
            threads,
            hash_mb,
            syzygy_path,
            variant_engine_path,
            animate_last_move,
            sound_enabled,
            sound_theme,
            sound_volume,
            piece_animation_ms,
            puzzle_rating,
            profile_name,
            profile_player,
            keybinds,
            engines,
        } = saved;
        self.settings_engine.set(engine_path.unwrap_or_default());
        self.settings_model.set(model_url.unwrap_or_default());
        self.settings_depth.set(depth);
        self.settings_theme.set(theme);
        self.ui_look.set(ui_look);
        self.settings_pieces.set(pieces);
        self.settings_light.set(board_light);
        self.settings_dark.set(board_dark);
        self.settings_coords.set(show_coords);
        self.language.set(language);
        self.settings_threads.set(threads);
        self.settings_hash.set(hash_mb);
        self.settings_syzygy.set(syzygy_path.unwrap_or_default());
        self.settings_variant_engine
            .set(variant_engine_path.unwrap_or_default());
        self.animate_last_move.set(animate_last_move);
        self.sound_enabled.set(sound_enabled);
        self.sound_theme.set(sound_theme);
        self.sound_volume.set(sound_volume);
        self.piece_animation_ms.set(piece_animation_ms);
        self.puzzle_rating.set(puzzle_rating);
        self.profile_name.set(profile_name);
        self.profile_player.set(profile_player.unwrap_or_default());
        if let Ok(binds) = serde_json::from_str::<Keybinds>(&keybinds) {
            self.keybinds.set(binds);
        }
        self.engines.set(engines);
        self.settings_loaded.set(true);
    }

    /// The settings as shown, to save: an empty text box unsets its setting.
    pub fn snapshot(self) -> api::Settings {
        let text = |v: RwSignal<String>| {
            let v = v.get_untracked();
            (!v.trim().is_empty()).then_some(v)
        };
        api::Settings {
            engine_path: text(self.settings_engine),
            model_url: text(self.settings_model),
            depth: self.settings_depth.get_untracked(),
            theme: self.settings_theme.get_untracked(),
            ui_look: self.ui_look.get_untracked(),
            pieces: self.settings_pieces.get_untracked(),
            board_light: self.settings_light.get_untracked(),
            board_dark: self.settings_dark.get_untracked(),
            show_coords: self.settings_coords.get_untracked(),
            language: self.language.get_untracked(),
            threads: self.settings_threads.get_untracked(),
            hash_mb: self.settings_hash.get_untracked(),
            syzygy_path: text(self.settings_syzygy),
            variant_engine_path: text(self.settings_variant_engine),
            animate_last_move: self.animate_last_move.get_untracked(),
            sound_enabled: self.sound_enabled.get_untracked(),
            sound_theme: self.sound_theme.get_untracked(),
            sound_volume: self.sound_volume.get_untracked(),
            piece_animation_ms: self.piece_animation_ms.get_untracked(),
            puzzle_rating: self.puzzle_rating.get_untracked(),
            profile_name: self.profile_name.get_untracked(),
            profile_player: text(self.profile_player),
            keybinds: serde_json::to_string(&self.keybinds.get_untracked()).unwrap_or_default(),
            engines: self.engines.get_untracked(),
        }
    }

    /// Whether a chat model is set: the saved Model URL, else the MODEL_URL
    /// the server started with (/api/settings returns the one in effect). The
    /// Assistant and Review's Ask answer only through it, or through LAMU.
    pub fn chat_model_configured(&self) -> bool {
        !self.settings_model.get().trim().is_empty()
    }
}

/// The Analysis board: the open game or line, its move tree, annotations and
/// tags, what the engine says about it, and a game against the engine.
#[derive(Clone, Copy)]
pub struct AnalysisState {
    pub selected_pgn: RwSignal<String>,
    pub game_detail: RwSignal<Option<Game>>,
    pub tree_current: RwSignal<String>,
    pub ann_ply: RwSignal<i64>,
    pub evals: RwSignal<Vec<EvalRow>>,
    pub eval_hover: RwSignal<Option<usize>>,
    pub shapes: RwSignal<Vec<Shape>>,
    pub cloud: RwSignal<Option<CloudEval>>,
    pub annotating: RwSignal<bool>,
    pub show_tags: RwSignal<bool>,
    pub tag_event: RwSignal<String>,
    pub tag_site: RwSignal<String>,
    pub tag_date: RwSignal<String>,
    pub tag_round: RwSignal<String>,
    pub tag_white: RwSignal<String>,
    pub tag_black: RwSignal<String>,
    pub tag_result: RwSignal<String>,
    pub tag_white_elo: RwSignal<String>,
    pub tag_black_elo: RwSignal<String>,
    pub tag_time_control: RwSignal<String>,
    pub vs_engine: RwSignal<bool>,
    pub play_as: RwSignal<String>,
    pub play_uci: RwSignal<Option<String>>,
    pub thinking: RwSignal<bool>,
    pub load_fen_sig: RwSignal<Option<(String, String)>>,
    pub tb_result: RwSignal<Option<TablebaseReply>>,
    pub tb_status: RwSignal<String>,
    pub variant_only: RwSignal<bool>,
    pub board_variant: RwSignal<String>,
    pub engine_results: RwSignal<Vec<EngineAnalysis>>,
    pub analysis_rep: RwSignal<i64>,
    /// The game whose moves the Edit moves box holds; the box shows only
    /// while that game is selected.
    pub edit_moves_for: RwSignal<Option<i64>>,
    pub moves_text: RwSignal<String>,
    pub fen: RwSignal<String>,
    pub analysis: RwSignal<Option<EngineLine>>,
    pub analyzing: RwSignal<bool>,
    pub selected_game_id: RwSignal<Option<i64>>,
    pub report: RwSignal<Option<GameReport>>,
    pub reporting: RwSignal<bool>,
    pub selected_moves: RwSignal<Vec<String>>,
    pub selected_title: RwSignal<String>,
    pub tree_ply: RwSignal<usize>,
    pub goto_sig: RwSignal<Option<usize>>,
    pub annotations: RwSignal<Vec<api::Annotation>>,
    pub ann_text: RwSignal<String>,
    pub ann_nag: RwSignal<i64>,
    pub lines: RwSignal<Vec<EngineLine>>,
    /// Loads of the open game's annotations, details and evals: only the
    /// newest game's answers are applied.
    pub game_load: crate::latest::Latest,
    /// The engine's reply move in a game against it: a newer position or a
    /// stopped game makes an older reply stale.
    pub engine_reply: crate::latest::Latest,
    /// The position the engine panes answer for: an answer for another one is
    /// stale.
    pub analysis_position: Memo<AnalysisPosition>,
    /// The workspaces that show the detailed analysis layout.
    pub detailed_workspaces: RwSignal<std::collections::BTreeSet<u32>>,
}

impl AnalysisState {
    /// `analysis_position` follows the board in front, which `shell` holds.
    fn new(shell: ShellState) -> Self {
        let ShellState {
            workspaces,
            active_ws,
            ..
        } = shell;
        let fen = RwSignal::new(String::new());
        let board_variant = RwSignal::new("standard".to_string());
        let tree_ply = RwSignal::new(0usize);
        let tree_current = RwSignal::new(String::new());
        let analysis_position = Memo::new(move |_| {
            let workspace = active_ws.get();
            AnalysisPosition {
                workspace,
                board: workspaces.with(|items| {
                    items
                        .iter()
                        .find(|item| item.key == workspace)
                        .and_then(Workspace::active_board_ref)
                        .map(|board| board.id.clone())
                }),
                fen: fen.get(),
                variant: board_variant.get(),
                ply: tree_ply.get(),
                node: tree_current.get(),
            }
        });
        Self {
            selected_pgn: RwSignal::new(String::new()),
            game_detail: RwSignal::new(None::<api::Game>),
            tree_current,
            ann_ply: RwSignal::new(0i64),
            evals: RwSignal::new(Vec::<api::EvalRow>::new()),
            eval_hover: RwSignal::new(None::<usize>),
            shapes: RwSignal::new(Vec::<brick_chess::Shape>::new()),
            cloud: RwSignal::new(None::<api::CloudEval>),
            annotating: RwSignal::new(false),
            show_tags: RwSignal::new(false),
            tag_event: RwSignal::new(String::new()),
            tag_site: RwSignal::new(String::new()),
            tag_date: RwSignal::new(String::new()),
            tag_round: RwSignal::new(String::new()),
            tag_white: RwSignal::new(String::new()),
            tag_black: RwSignal::new(String::new()),
            tag_result: RwSignal::new(String::new()),
            tag_white_elo: RwSignal::new(String::new()),
            tag_black_elo: RwSignal::new(String::new()),
            tag_time_control: RwSignal::new(String::new()),
            vs_engine: RwSignal::new(false),
            play_as: RwSignal::new("white".to_string()),
            play_uci: RwSignal::new(None::<String>),
            thinking: RwSignal::new(false),
            load_fen_sig: RwSignal::new(None::<(String, String)>),
            tb_result: RwSignal::new(None::<api::TablebaseReply>),
            tb_status: RwSignal::new(String::new()),
            variant_only: RwSignal::new(false),
            board_variant,
            engine_results: RwSignal::new(Vec::<api::EngineAnalysis>::new()),
            analysis_rep: RwSignal::new(0i64),
            edit_moves_for: RwSignal::new(None),
            moves_text: RwSignal::new(String::new()),
            fen,
            analysis: RwSignal::new(None::<api::EngineLine>),
            analyzing: RwSignal::new(false),
            selected_game_id: RwSignal::new(None::<i64>),
            report: RwSignal::new(None::<api::GameReport>),
            reporting: RwSignal::new(false),
            selected_moves: RwSignal::new(Vec::<String>::new()),
            selected_title: RwSignal::new(String::new()),
            tree_ply,
            goto_sig: RwSignal::new(None::<usize>),
            annotations: RwSignal::new(Vec::<api::Annotation>::new()),
            ann_text: RwSignal::new(String::new()),
            ann_nag: RwSignal::new(0i64),
            lines: RwSignal::new(Vec::<api::EngineLine>::new()),
            game_load: crate::latest::Latest::new(),
            engine_reply: crate::latest::Latest::new(),
            analysis_position,
            detailed_workspaces: RwSignal::new(std::collections::BTreeSet::new()),
        }
    }
}

/// The Analysis board's position editor.
#[derive(Clone, Copy)]
pub struct EditorState {
    pub editor_open: RwSignal<bool>,
    pub editor_pieces: RwSignal<[Option<char>; 64]>,
    pub editor_palette: RwSignal<Option<char>>,
    pub editor_turn: RwSignal<String>,
    pub editor_castling: RwSignal<String>,
    pub editor_ep: RwSignal<String>,
    pub editor_variant: RwSignal<String>,
}

impl EditorState {
    fn new() -> Self {
        Self {
            editor_open: RwSignal::new(false),
            editor_pieces: RwSignal::new([None::<char>; 64]),
            editor_palette: RwSignal::new(Some('P')),
            editor_turn: RwSignal::new("w".to_string()),
            editor_castling: RwSignal::new("KQkq".to_string()),
            editor_ep: RwSignal::new("-".to_string()),
            editor_variant: RwSignal::new("standard".to_string()),
        }
    }
}

/// The game clock on the Analysis board, and whether the moves played against
/// it are stored in the open game.
#[derive(Clone, Copy)]
pub struct ClockState {
    pub clock: RwSignal<Option<(i64, i64)>>,
    pub clock_inc: RwSignal<i64>,
    pub clock_epoch: RwSignal<u32>,
    pub clock_game: RwSignal<Option<i64>>,
    pub clock_active: RwSignal<bool>,
    pub clock_base_input: RwSignal<u32>,
    pub clock_inc_input: RwSignal<u32>,
    pub record_moves: RwSignal<bool>,
}

impl ClockState {
    fn new() -> Self {
        Self {
            clock: RwSignal::new(None::<(i64, i64)>),
            clock_inc: RwSignal::new(0i64),
            clock_epoch: RwSignal::new(0u32),
            clock_game: RwSignal::new(None::<i64>),
            clock_active: RwSignal::new(false),
            clock_base_input: RwSignal::new(180u32),
            clock_inc_input: RwSignal::new(0u32),
            record_moves: RwSignal::new(false),
        }
    }
}

/// The Analysis dock: the chat about the position and the engine console.
#[derive(Clone, Copy)]
pub struct DockState {
    pub chat_text: RwSignal<String>,
    /// What the dock shows; `None` while it is closed.
    pub dock: RwSignal<Option<Dock>>,
    pub chat_messages: RwSignal<Vec<(String, String)>>,
    pub chat_tools: RwSignal<Vec<String>>,
    pub ai_shapes: RwSignal<Vec<Shape>>,
    pub console_running: RwSignal<bool>,
    pub console_name: RwSignal<String>,
    pub console_log: RwSignal<Vec<String>>,
    pub console_cmd: RwSignal<String>,
    pub console_path: RwSignal<String>,
    pub console_busy: RwSignal<bool>,
    /// The Analysis chat: only the reply to the newest message is shown.
    pub chat_reply: crate::latest::Latest,
}

impl DockState {
    fn new() -> Self {
        Self {
            chat_text: RwSignal::new(String::new()),
            dock: RwSignal::new(None::<Dock>),
            chat_messages: RwSignal::new(Vec::<(String, String)>::new()),
            chat_tools: RwSignal::new(Vec::<String>::new()),
            ai_shapes: RwSignal::new(Vec::<brick_chess::Shape>::new()),
            console_running: RwSignal::new(false),
            console_name: RwSignal::new(String::new()),
            console_log: RwSignal::new(Vec::<String>::new()),
            console_cmd: RwSignal::new(String::new()),
            console_path: RwSignal::new(String::new()),
            console_busy: RwSignal::new(false),
            chat_reply: crate::latest::Latest::new(),
        }
    }
}

/// The game Library: its list, filters, collections, imports and databases,
/// and Home's recent games.
#[derive(Clone, Copy)]
pub struct LibraryState {
    pub home_recent: RwSignal<Vec<Game>>,
    pub games: RwSignal<Vec<Game>>,
    pub total: RwSignal<i64>,
    /// The filters `games` was listed with, for its next page.
    pub listed: StoredValue<api::Filters>,
    pub query: RwSignal<String>,
    pub import_text: RwSignal<String>,
    /// A paste or online import is running: another would store the games twice.
    pub import_busy: RwSignal<bool>,
    pub recent_files: RwSignal<Vec<(String, usize)>>,
    pub collections: RwSignal<Vec<Collection>>,
    pub active_collection: RwSignal<Option<i64>>,
    pub new_collection: RwSignal<String>,
    pub add_collection: RwSignal<i64>,
    pub players: RwSignal<Vec<PlayerRow>>,
    pub events: RwSignal<Vec<EventRow>>,
    pub event_filter: RwSignal<Option<String>>,
    pub db_list: RwSignal<Vec<DatabaseInfo>>,
    pub stats: RwSignal<Stats>,
    pub online_provider: RwSignal<String>,
    pub online_user: RwSignal<String>,
    pub online_max: RwSignal<u32>,
    pub partial_search: RwSignal<bool>,
    pub position_variant: RwSignal<String>,
    pub manage_collection: RwSignal<i64>,
    pub collection_name: RwSignal<String>,
    pub new_database: RwSignal<String>,
    pub position_fen: RwSignal<String>,
    pub filter_date_from: RwSignal<String>,
    pub filter_date_to: RwSignal<String>,
    pub filter_result: RwSignal<String>,
    pub filter_elo_min: RwSignal<String>,
    pub filter_elo_max: RwSignal<String>,
    pub filter_variant: RwSignal<String>,
    pub sort_by: RwSignal<String>,
    /// Library list loads and position searches: only the newest answer is shown.
    pub library_load: crate::latest::Latest,
    /// Show more pages: a reload or a newer page makes an older one stale.
    pub library_page: crate::latest::Latest,
    pub home_refresh: RwSignal<u64>,
}

impl LibraryState {
    fn new() -> Self {
        Self {
            home_recent: RwSignal::new(Vec::<api::Game>::new()),
            games: RwSignal::new(Vec::<api::Game>::new()),
            total: RwSignal::new(0i64),
            listed: StoredValue::new(api::Filters::default()),
            query: RwSignal::new(String::new()),
            import_text: RwSignal::new(String::new()),
            import_busy: RwSignal::new(false),
            recent_files: RwSignal::new(read_recent_files()),
            collections: RwSignal::new(Vec::<api::Collection>::new()),
            active_collection: RwSignal::new(None::<i64>),
            new_collection: RwSignal::new(String::new()),
            add_collection: RwSignal::new(0i64),
            players: RwSignal::new(Vec::<api::PlayerRow>::new()),
            events: RwSignal::new(Vec::<api::EventRow>::new()),
            event_filter: RwSignal::new(None::<String>),
            db_list: RwSignal::new(Vec::<api::DatabaseInfo>::new()),
            stats: RwSignal::new(api::Stats::default()),
            online_provider: RwSignal::new("lichess".to_string()),
            online_user: RwSignal::new(String::new()),
            online_max: RwSignal::new(30u32),
            partial_search: RwSignal::new(false),
            position_variant: RwSignal::new("standard".to_string()),
            manage_collection: RwSignal::new(0i64),
            collection_name: RwSignal::new(String::new()),
            new_database: RwSignal::new(String::new()),
            position_fen: RwSignal::new(String::new()),
            filter_date_from: RwSignal::new(String::new()),
            filter_date_to: RwSignal::new(String::new()),
            filter_result: RwSignal::new(String::new()),
            filter_elo_min: RwSignal::new(String::new()),
            filter_elo_max: RwSignal::new(String::new()),
            filter_variant: RwSignal::new("any".to_string()),
            sort_by: RwSignal::new("newest".to_string()),
            library_load: crate::latest::Latest::new(),
            library_page: crate::latest::Latest::new(),
            home_refresh: RwSignal::new(0_u64),
        }
    }
}

/// Linked lichess and chess.com accounts and their imports.
#[derive(Clone, Copy)]
pub struct AccountsState {
    pub accounts: RwSignal<Vec<AccountView>>,
    pub lichess_user_input: RwSignal<String>,
    pub lichess_token_input: RwSignal<String>,
    pub chesscom_user_input: RwSignal<String>,
    pub account_busy: RwSignal<bool>,
    pub account_msg: RwSignal<String>,
    pub account_import_max: RwSignal<u32>,
}

impl AccountsState {
    fn new() -> Self {
        Self {
            accounts: RwSignal::new(Vec::<api::AccountView>::new()),
            lichess_user_input: RwSignal::new(String::new()),
            lichess_token_input: RwSignal::new(String::new()),
            chesscom_user_input: RwSignal::new(String::new()),
            account_busy: RwSignal::new(false),
            account_msg: RwSignal::new(String::new()),
            account_import_max: RwSignal::new(20u32),
        }
    }
}

/// Practice: guess the move, spar from a position, and engine matches.
#[derive(Clone, Copy)]
pub struct PracticeState {
    pub practice_mode: RwSignal<PracticeMode>,
    pub practice_game: RwSignal<Option<Game>>,
    pub practice_sans: RwSignal<Vec<String>>,
    pub practice_step: RwSignal<usize>,
    pub practice_hits: RwSignal<u32>,
    pub practice_misses: RwSignal<u32>,
    pub practice_feedback: RwSignal<String>,
    pub practice_pgn: RwSignal<String>,
    pub practice_goto: RwSignal<Option<usize>>,
    pub practice_pick: RwSignal<i64>,
    pub practice_query: RwSignal<String>,
    pub match_white: RwSignal<usize>,
    pub match_black: RwSignal<usize>,
    pub match_depth: RwSignal<u32>,
    pub match_start_fen: RwSignal<String>,
    pub match_pgn: RwSignal<String>,
    pub match_play: RwSignal<Option<String>>,
    pub match_running: RwSignal<bool>,
    pub match_epoch: RwSignal<u32>,
    pub match_status: RwSignal<String>,
    pub match_moves: RwSignal<Vec<String>>,
    pub match_result: RwSignal<String>,
    pub practice_games: RwSignal<Vec<Game>>,
    pub spar_pgn: RwSignal<String>,
    pub spar_fen: RwSignal<String>,
    pub spar_color: RwSignal<String>,
    pub spar_play: RwSignal<Option<String>>,
    pub spar_epoch: RwSignal<u32>,
    pub spar_player: RwSignal<String>,
    pub spar_finished: RwSignal<bool>,
    pub spar_thinking: RwSignal<bool>,
    pub spar_status: RwSignal<String>,
    /// The game Guess the move loads: only the one asked for last is shown.
    pub practice_load: crate::latest::Latest,
}

impl PracticeState {
    fn new() -> Self {
        Self {
            practice_mode: RwSignal::new(PracticeMode::Guess),
            practice_game: RwSignal::new(None::<api::Game>),
            practice_sans: RwSignal::new(Vec::<String>::new()),
            practice_step: RwSignal::new(0usize),
            practice_hits: RwSignal::new(0u32),
            practice_misses: RwSignal::new(0u32),
            practice_feedback: RwSignal::new(String::new()),
            practice_pgn: RwSignal::new(String::new()),
            practice_goto: RwSignal::new(None::<usize>),
            practice_pick: RwSignal::new(0i64),
            practice_query: RwSignal::new(String::new()),
            match_white: RwSignal::new(0usize),
            match_black: RwSignal::new(1usize),
            match_depth: RwSignal::new(10u32),
            match_start_fen: RwSignal::new(String::new()),
            match_pgn: RwSignal::new(String::new()),
            match_play: RwSignal::new(None::<String>),
            match_running: RwSignal::new(false),
            match_epoch: RwSignal::new(0u32),
            match_status: RwSignal::new(String::new()),
            match_moves: RwSignal::new(Vec::<String>::new()),
            match_result: RwSignal::new(String::new()),
            practice_games: RwSignal::new(Vec::<api::Game>::new()),
            spar_pgn: RwSignal::new(String::new()),
            spar_fen: RwSignal::new(String::new()),
            spar_color: RwSignal::new("white".to_string()),
            spar_play: RwSignal::new(None::<String>),
            spar_epoch: RwSignal::new(0u32),
            spar_player: RwSignal::new("white".to_string()),
            spar_finished: RwSignal::new(false),
            spar_thinking: RwSignal::new(false),
            spar_status: RwSignal::new(String::new()),
            practice_load: crate::latest::Latest::new(),
        }
    }
}

/// The Puzzles page: the puzzle on the board, its themes and your attempts.
#[derive(Clone, Copy)]
pub struct PuzzlesState {
    pub puzzle_theme: RwSignal<String>,
    pub puzzle_themes: RwSignal<Vec<ThemeCount>>,
    pub puzzle_pgn: RwSignal<String>,
    pub puzzle_orientation: RwSignal<String>,
    pub puzzle_solution: RwSignal<Vec<String>>,
    pub puzzle_san: RwSignal<Vec<String>>,
    pub puzzle_step: RwSignal<usize>,
    pub puzzle_state: RwSignal<PuzzleState>,
    pub puzzle_recorded: RwSignal<bool>,
    pub puzzle_delta: RwSignal<Option<(i32, i32)>>,
    pub attempts: RwSignal<Vec<PuzzleAttempt>>,
    pub puzzle: RwSignal<Option<Puzzle>>,
    pub show_solution: RwSignal<bool>,
    pub puzzle_csv: RwSignal<String>,
}

impl PuzzlesState {
    fn new() -> Self {
        Self {
            puzzle_theme: RwSignal::new(String::new()),
            puzzle_themes: RwSignal::new(Vec::<api::ThemeCount>::new()),
            puzzle_pgn: RwSignal::new(String::new()),
            puzzle_orientation: RwSignal::new("white".to_string()),
            puzzle_solution: RwSignal::new(Vec::<String>::new()),
            puzzle_san: RwSignal::new(Vec::<String>::new()),
            puzzle_step: RwSignal::new(0usize),
            puzzle_state: RwSignal::new(PuzzleState::Waiting),
            puzzle_recorded: RwSignal::new(false),
            puzzle_delta: RwSignal::new(None::<(i32, i32)>),
            attempts: RwSignal::new(Vec::<api::PuzzleAttempt>::new()),
            puzzle: RwSignal::new(None::<api::Puzzle>),
            show_solution: RwSignal::new(false),
            puzzle_csv: RwSignal::new(String::new()),
        }
    }
}

/// The Openings page: the explorer and the repertoire trainer.
#[derive(Clone, Copy)]
pub struct OpeningState {
    pub opening_source: RwSignal<String>,
    pub opening_mode: RwSignal<OpeningMode>,
    pub reps: RwSignal<Vec<Repertoire>>,
    pub rep_name: RwSignal<String>,
    pub rep_color: RwSignal<String>,
    pub rep_selected: RwSignal<i64>,
    pub rep_pgn_input: RwSignal<String>,
    pub rep_id: RwSignal<i64>,
    pub rep_card: RwSignal<Option<RepertoireCard>>,
    pub rep_board: RwSignal<String>,
    pub rep_feedback: RwSignal<String>,
    pub opening: RwSignal<Option<Explorer>>,
    pub opening_fen: RwSignal<String>,
}

impl OpeningState {
    fn new() -> Self {
        Self {
            opening_source: RwSignal::new("local".to_string()),
            opening_mode: RwSignal::new(OpeningMode::Explorer),
            reps: RwSignal::new(Vec::<api::Repertoire>::new()),
            rep_name: RwSignal::new(String::new()),
            rep_color: RwSignal::new("white".to_string()),
            rep_selected: RwSignal::new(0i64),
            rep_pgn_input: RwSignal::new(String::new()),
            rep_id: RwSignal::new(0i64),
            rep_card: RwSignal::new(None::<api::RepertoireCard>),
            rep_board: RwSignal::new(String::new()),
            rep_feedback: RwSignal::new(String::new()),
            opening: RwSignal::new(None::<api::Explorer>),
            opening_fen: RwSignal::new(START_FEN.to_string()),
        }
    }
}

/// The Assistant's conversation, the board it writes to, which the board
/// strip marks, and the writes waiting for a person.
#[derive(Clone, Copy)]
pub struct AssistantState {
    /// The assistant composer draft, shared so another view can prefill it.
    pub assistant_draft: RwSignal<String>,
    /// The assistant session whose target the board strip marks.
    pub ai_session_id: RwSignal<Option<String>>,
    /// The board the assistant is writing to, when it is not the visible one.
    pub ai_target_board: RwSignal<Option<String>>,
    /// Bumped after the assistant or an approval writes a stored board, so
    /// whatever shows boards reads them again.
    pub boards_changed: RwSignal<u64>,
    /// Writes waiting for a person, from the Assistant and from MCP clients,
    /// oldest first. `len()` is the count a badge shows.
    pub pending_approvals: RwSignal<Vec<rbc_wire::ApprovalRequest>>,
    approvals_load: crate::latest::Latest,
}

/// How often the approval queue is read while the app is open. A request
/// expires after 15 minutes, so a person sees it long before then.
const APPROVALS_POLL_MS: u32 = 15_000;

impl AssistantState {
    fn new() -> Self {
        Self {
            assistant_draft: RwSignal::new(String::new()),
            ai_session_id: RwSignal::new(read_active_ai_session()),
            ai_target_board: RwSignal::new(None::<String>),
            boards_changed: RwSignal::new(0),
            pending_approvals: RwSignal::new(Vec::new()),
            approvals_load: crate::latest::Latest::new(),
        }
    }

    /// Read the approval queue again. Only the newest read applies, and an
    /// unchanged queue is not set again, so an open list keeps its focus.
    pub async fn reload_approvals(self) -> Result<(), String> {
        let ticket = self.approvals_load.ticket();
        let list = crate::ai_api::list_approvals().await?;
        if ticket.current()
            && self
                .pending_approvals
                .with_untracked(|shown| *shown != list)
        {
            self.pending_approvals.set(list);
        }
        Ok(())
    }

    /// Keep the approval queue current for as long as the app is open: an MCP
    /// client's request arrives without anything on screen asking for it.
    pub fn watch_approvals(self) {
        crate::latest::spawn_detached(async move {
            loop {
                let _ = self.reload_approvals().await;
                gloo_timers::future::TimeoutFuture::new(APPROVALS_POLL_MS).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::SettingsState;
    use crate::board::Keybinds;
    use leptos::prelude::*;
    use serde_json::json;

    #[test]
    fn the_settings_shown_are_the_settings_saved() {
        Owner::new().with(|| {
            let keybinds = Keybinds {
                previous: "j".into(),
                next: "k".into(),
                start: "g".into(),
                end: "G".into(),
                flip: "f".into(),
            };
            // A different value in every field, so one loaded into another's
            // signal comes back in the wrong place.
            let saved: crate::api::Settings = serde_json::from_value(json!({
                "engine_path": "/bin/sf", "model_url": "http://model", "depth": 21,
                "theme": "custom", "ui_look": "hall", "pieces": "alpha",
                "board_light": "#111111", "board_dark": "#222222", "show_coords": false,
                "language": "es", "threads": 3, "hash_mb": 64, "syzygy_path": "/tb",
                "variant_engine_path": "/bin/fsf", "animate_last_move": true,
                "sound_enabled": false, "sound_theme": "wood", "sound_volume": 40,
                "piece_animation_ms": 120, "puzzle_rating": 1720, "profile_name": "Ann",
                "profile_player": "ann",
                "keybinds": serde_json::to_string(&keybinds).expect("keybinds"),
                "engines": [{"name": "sf", "path": "/bin/sf", "options": {"Threads": "2"}}],
            }))
            .expect("the server's settings");
            let settings = SettingsState::new("deep".into());
            settings.load(saved.clone());
            assert!(settings.settings_loaded.get_untracked());
            let shown = settings.snapshot();
            assert_eq!(
                serde_json::to_value(&shown).expect("shown"),
                serde_json::to_value(&saved).expect("saved")
            );
            assert_eq!(shown.puzzle_rating, 1720);

            settings.profile_player.set("  ".into());
            assert_eq!(
                settings.snapshot().profile_player,
                None,
                "a blank box unsets"
            );
        });
    }
}
