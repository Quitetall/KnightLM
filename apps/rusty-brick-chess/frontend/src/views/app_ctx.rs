use leptos::ev::{Event, MouseEvent};
use leptos::prelude::*;

use crate::api::*;
use crate::model::{AnalysisPosition, Tab, TreeItem};
use crate::views::AppState;

/// Wrap a captured closure in an `UnsyncCallback` so it can live in the (Copy)
/// context. Local callbacks are `Rc`-backed, which is what signal captures need.
pub fn view_callback<In, Out>(f: impl Fn(In) -> Out + 'static) -> UnsyncCallback<In, Out> {
    UnsyncCallback::new(f)
}

/// Shared state for the extracted views. Signals are `Copy`; behaviour is
/// wrapped in `Callback`s so the whole context stays cheap to pass around.
#[derive(Clone, Copy)]
pub struct AppCtx {
    /// The shared signals; `ctx.tab` etc. reach them through `Deref`.
    pub state: AppState,
    pub analysis_position: Memo<AnalysisPosition>,
    pub opening_fen: RwSignal<String>,
    pub activate_workspace: UnsyncCallback<u32, ()>,
    /// Open an assistant conversation in a tab of its own.
    pub pin_session: UnsyncCallback<String, ()>,
    /// Open one of the workspace's stored boards by index.
    pub select_board: UnsyncCallback<usize, ()>,
    /// Create a board in the active workspace's server side.
    pub new_board: UnsyncCallback<(), ()>,
    /// Copy the open board, keeping provenance.
    pub copy_active_board: UnsyncCallback<(), ()>,
    /// Lock or unlock the open board.
    pub toggle_active_board_lock: UnsyncCallback<(), ()>,
    /// Move the open board to the workspace key in `board_move_target`.
    pub move_active_board: UnsyncCallback<(), ()>,
    pub commit_rename: UnsyncCallback<(), ()>,
    pub move_workspace: UnsyncCallback<(u32, i32), ()>,
    pub open_page_tab: UnsyncCallback<crate::model::WorkspaceKind, ()>,
    pub add_collection_clicked: UnsyncCallback<MouseEvent, ()>,
    pub add_engine: UnsyncCallback<MouseEvent, ()>,
    pub add_game_to_collection: UnsyncCallback<MouseEvent, ()>,
    pub add_game_to_repertoire: UnsyncCallback<MouseEvent, ()>,
    pub add_line_to_repertoire: UnsyncCallback<MouseEvent, ()>,
    pub annotate_game: UnsyncCallback<MouseEvent, ()>,
    pub apply_editor: UnsyncCallback<MouseEvent, ()>,
    pub apply_moves: UnsyncCallback<MouseEvent, ()>,
    pub choose_side: UnsyncCallback<Event, ()>,
    pub classify: UnsyncCallback<MouseEvent, ()>,
    pub console_send: UnsyncCallback<(), ()>,
    pub console_start: UnsyncCallback<MouseEvent, ()>,
    pub console_stop: UnsyncCallback<MouseEvent, ()>,
    pub create_db: UnsyncCallback<MouseEvent, ()>,
    pub delete_collection: UnsyncCallback<MouseEvent, ()>,
    pub delete_current: UnsyncCallback<MouseEvent, ()>,
    pub delete_tree_from_here: UnsyncCallback<MouseEvent, ()>,
    pub download_vision: UnsyncCallback<MouseEvent, ()>,
    pub export_report: UnsyncCallback<MouseEvent, ()>,
    pub fetch_cloud: UnsyncCallback<MouseEvent, ()>,
    pub fetch_engine_lines: UnsyncCallback<MouseEvent, ()>,
    pub fetch_lines: UnsyncCallback<MouseEvent, ()>,
    pub import: UnsyncCallback<MouseEvent, ()>,
    pub import_account: UnsyncCallback<&'static str, ()>,
    pub import_online: UnsyncCallback<MouseEvent, ()>,
    pub link_account: UnsyncCallback<&'static str, ()>,
    pub new_workspace: UnsyncCallback<(), ()>,
    pub on_board_move: UnsyncCallback<(String, String, String), ()>,
    pub on_engine_play: UnsyncCallback<(String, String, String), ()>,
    pub on_file_pick: UnsyncCallback<Event, ()>,
    pub on_match_play: UnsyncCallback<(String, String, String), ()>,
    pub on_practice_move: UnsyncCallback<(String, String, String), ()>,
    pub on_spar_move: UnsyncCallback<(String, String, String), ()>,
    pub open_editor: UnsyncCallback<MouseEvent, ()>,
    pub open_game: UnsyncCallback<GameSummary, ()>,
    pub open_game_at: UnsyncCallback<(GameSummary, usize), ()>,
    /// Open a Library game in a review tab: its id and the tab's name.
    pub open_review: UnsyncCallback<(i64, String), ()>,
    pub detailed_workspaces: RwSignal<std::collections::BTreeSet<u32>>,
    pub pause_match: UnsyncCallback<MouseEvent, ()>,
    pub persist_settings: UnsyncCallback<(), ()>,
    pub probe_tablebase: UnsyncCallback<MouseEvent, ()>,
    pub promote_selected: UnsyncCallback<MouseEvent, ()>,
    pub reload: UnsyncCallback<(), ()>,
    pub rename_collection: UnsyncCallback<MouseEvent, ()>,
    pub reset_match: UnsyncCallback<MouseEvent, ()>,
    pub run_analysis: UnsyncCallback<MouseEvent, ()>,
    pub run_engine_test: UnsyncCallback<MouseEvent, ()>,
    pub save_annotation: UnsyncCallback<MouseEvent, ()>,
    pub save_tags: UnsyncCallback<MouseEvent, ()>,
    pub scan_image: UnsyncCallback<Event, ()>,
    pub search_position: UnsyncCallback<MouseEvent, ()>,
    pub select_node: UnsyncCallback<TreeItem, ()>,
    pub send_chat: UnsyncCallback<(), ()>,
    pub set_engine_option: UnsyncCallback<(usize, &'static str, String), ()>,
    pub start_guess: UnsyncCallback<i64, ()>,
    pub start_match: UnsyncCallback<MouseEvent, ()>,
    pub start_spar: UnsyncCallback<MouseEvent, ()>,
    pub switch_db: UnsyncCallback<Event, ()>,
    pub switch_tab: UnsyncCallback<Tab, ()>,
    pub toggle_vs_engine: UnsyncCallback<Event, ()>,
    pub tree_nodes: UnsyncCallback<(), AnyView>,
    pub truncate_moves: UnsyncCallback<MouseEvent, ()>,
    pub unlink_account: UnsyncCallback<&'static str, ()>,
    pub upload_piece_set: UnsyncCallback<Event, ()>,
    pub upload_sound: UnsyncCallback<Event, ()>,
}

impl std::ops::Deref for AppCtx {
    type Target = AppState;

    fn deref(&self) -> &AppState {
        &self.state
    }
}
