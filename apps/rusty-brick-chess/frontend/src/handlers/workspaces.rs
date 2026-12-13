//! Workspace and board-strip handlers: tabs, stored boards, sessions, navigation.

use crate::latest::spawn_detached;
use leptos::prelude::*;

use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::EditorState;
use crate::views::LibraryState;
use crate::views::SettingsState;
use crate::views::ShellState;
use crate::{api, i18n};

// --- workspaces: one persisted board per analysed game -----------------
// --- stored boards of a workspace ------------------------------------
//
// A workspace's boards live on the server; the local `boards` list is a
// cached view of them. Everything here goes through the repository so the
// same revision checks apply as for the assistant.

// Map a server board onto the shape the strip renders.
fn to_board_ref(info: &api::Board) -> BoardRef {
    BoardRef {
        id: info.id.clone(),
        title: info.title.clone(),
        kind: info.kind.clone(),
        start_fen: info.start_fen.clone(),
        content_json: info.content_json.clone(),
        revision: info.revision,
        mutability: info.mutability.clone(),
        lifecycle: info.lifecycle.clone(),
        variant: info.variant.clone(),
    }
}

/// A UI string in the person's language.
fn say(s: AppState, key: &str) -> String {
    i18n::t(&s.settings.language.get_untracked(), key).to_string()
}

fn say_with(s: AppState, key: &str, args: &[(&str, String)]) -> String {
    i18n::tf(&s.settings.language.get_untracked(), key, args)
}

/// A copy of one tab's workspace, without cloning the whole tab list.
fn find_workspace(workspaces: RwSignal<Vec<Workspace>>, key: u32) -> Option<Workspace> {
    workspaces.with_untracked(|list| list.iter().find(|w| w.key == key).cloned())
}

/// Changes one tab's workspace in place. Nothing hears of it when the tab is
/// gone, as for a late server answer about a closed tab. `f` runs while the
/// list is borrowed for writing, so it must not read `workspaces`.
fn update_workspace(
    workspaces: RwSignal<Vec<Workspace>>,
    key: u32,
    f: impl FnOnce(&mut Workspace),
) {
    workspaces.maybe_update(|list| match list.iter_mut().find(|w| w.key == key) {
        Some(ws) => {
            f(ws);
            true
        }
        None => false,
    });
}

/// The key for a new tab.
fn next_ws_key(s: AppState) -> u32 {
    let key = s.shell.ws_seq.get_untracked();
    s.shell.ws_seq.set(key + 1);
    key
}

/// Clears what the analysis view shows for the previous line or game, and
/// drops that game's extras still in flight, so they never land on this one.
fn reset_analysis_view(s: AppState) {
    s.analysis.report.set(None);
    s.analysis.evals.set(Vec::new());
    s.analysis.lines.set(Vec::new());
    s.analysis.analysis.set(None);
    s.analysis.annotations.set(Vec::new());
    s.analysis.shapes.set(Vec::new());
    s.analysis.tree_current.set(String::new());
    s.analysis.ann_ply.set(0);
    s.analysis.vs_engine.set(false);
    s.analysis.play_uci.set(None);
    s.analysis.thinking.set(false);
    s.analysis.tb_result.set(None);
    s.analysis.tb_status.set(String::new());
    s.library.add_collection.set(0);
    s.analysis.game_detail.set(None);
    s.analysis.game_load.cancel();
}

pub(crate) fn save_workspace(s: AppState) -> impl Fn() + Copy + 'static {
    let AnalysisState {
        selected_moves,
        selected_pgn,
        tree_ply,
        ..
    } = s.analysis;
    let ShellState {
        active_ws,
        workspaces,
        ..
    } = s.shell;
    move || {
        let key = active_ws.get_untracked();
        if key == 0 {
            return;
        }
        let ply = tree_ply.get_untracked();
        let pgn = selected_pgn.get_untracked();
        let moves = selected_moves.get_untracked();
        update_workspace(workspaces, key, |ws| {
            if ws.kind == WorkspaceKind::Analysis {
                ws.ply = ply;
                ws.pgn = pgn;
                ws.moves = moves;
            }
        });
    }
}

pub(crate) fn remember_workspace(
    s: AppState,
) -> impl Fn(i64, String, String, Vec<String>, String, bool) + Copy + 'static {
    let ShellState {
        active_ws,
        workspaces,
        ..
    } = s.shell;
    let LibraryState { db_list, .. } = s.library;
    move |game_id: i64,
          title: String,
          pgn: String,
          moves: Vec<String>,
          variant: String,
          preview_only: bool| {
        let database = db_list.with_untracked(|list| open_database(list));
        let existing =
            workspaces.with_untracked(|list| game_tab(list, WorkspaceKind::Analysis, game_id));
        let key = match existing {
            Some(key) => key,
            None => {
                let key = next_ws_key(s);
                let active = active_ws.get_untracked();
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace::new(key, WorkspaceKind::Analysis, title.clone()),
                    )
                });
                key
            }
        };
        update_workspace(workspaces, key, |ws| {
            ws.show_game(game_id, database);
            ws.title = title;
            ws.start_fen = pgn_tag(&pgn, "FEN").unwrap_or(START_FEN).to_owned();
            ws.pgn = pgn;
            ws.moves = moves;
            ws.variant = variant;
            ws.preview_only = preview_only;
            ws.ply = 0;
        });
        active_ws.set(key);
    }
}

thread_local! {
    /// The newest board-list reload per tab, and the count that numbers them:
    /// an older answer for a tab never replaces a newer one.
    static RELOADS: std::cell::RefCell<(u64, std::collections::HashMap<u32, u64>)> =
        Default::default();
}

/// Boards written by the assistant or an approval since the tabs were last
/// read again. `all` once a write named no board.
#[derive(Default)]
struct Written {
    due: bool,
    all: bool,
    boards: std::collections::HashSet<String>,
}

thread_local! {
    static WRITTEN: std::cell::RefCell<Written> = Default::default();
}

/// A write was applied to a stored board (`None`: to some board). The writes
/// of a quarter second are announced together, after the last of them, so a
/// line played out move by move is read again a few times, not once a move.
pub(crate) fn board_written(boards_changed: RwSignal<u64>, board: Option<String>) {
    let first = WRITTEN.with(|written| {
        let mut written = written.borrow_mut();
        match board {
            Some(id) => {
                written.boards.insert(id);
            }
            None => written.all = true,
        }
        !std::mem::replace(&mut written.due, true)
    });
    if first {
        spawn_detached(async move {
            gloo_timers::future::TimeoutFuture::new(250).await;
            WRITTEN.with(|written| written.borrow_mut().due = false);
            boards_changed.update(|count| *count += 1);
        });
    }
}

/// The bound tabs to read again after `written`: those holding a written
/// board, or every one when a write named no board or one no tab holds yet.
fn tabs_to_reload(list: &[Workspace], written: &Written) -> Vec<(u32, String)> {
    let all = written.all
        || written
            .boards
            .iter()
            .any(|id| !list.iter().any(|ws| ws.boards.iter().any(|b| b.id == *id)));
    list.iter()
        .filter(|ws| all || ws.boards.iter().any(|b| written.boards.contains(&b.id)))
        .filter_map(|ws| Some((ws.key, ws.server_id.clone()?)))
        .collect()
}

/// Reads again the boards of the tabs the announced writes touched.
pub(crate) fn reload_written_boards(s: AppState) -> impl Fn() + Copy + 'static {
    let reload_boards = reload_boards(s);
    let workspaces = s.shell.workspaces;
    move || {
        let written = WRITTEN.with(|written| {
            let mut written = written.borrow_mut();
            let due = written.due;
            std::mem::replace(
                &mut *written,
                Written {
                    due,
                    ..Default::default()
                },
            )
        });
        for (key, server) in workspaces.with_untracked(|list| tabs_to_reload(list, &written)) {
            reload_boards(key, server);
        }
    }
}

// Re-read a workspace's boards from the server into the local cache.
pub(crate) fn reload_boards(s: AppState) -> impl Fn(u32, String) + Copy + 'static {
    let ShellState {
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    move |key: u32, server_id: String| {
        let n = RELOADS.with(|reloads| {
            let mut reloads = reloads.borrow_mut();
            reloads.0 += 1;
            let n = reloads.0;
            reloads.1.insert(key, n);
            n
        });
        boards_busy.set(true);
        spawn_detached(async move {
            let answer = api::list_boards(&server_id).await;
            let (current, idle) = RELOADS.with(|reloads| {
                let mut reloads = reloads.borrow_mut();
                let current = reloads.1.get(&key) == Some(&n);
                if current {
                    reloads.1.remove(&key);
                }
                (current, reloads.1.is_empty())
            });
            // The newer reload for this tab owns the list, the message and busy.
            if !current {
                return;
            }
            match answer {
                Ok(list) => {
                    let refs: Vec<BoardRef> = list.iter().map(to_board_ref).collect();
                    let mut newer = None;
                    update_workspace(workspaces, key, |ws| newer = take_boards(ws, refs));
                    // Someone else (the assistant, an MCP client) wrote the board
                    // whose line is on screen: show what is stored now. Not while
                    // a move is being written, whose answer is newer still.
                    if let Some(board) = newer
                        && s.shell.active_ws.get_untracked() == key
                        && SAVING.with(|saving| saving.get().is_none())
                    {
                        redraw_line(s, &board);
                    }
                    boards_msg.set(String::new());
                }
                Err(error) => boards_msg.set(error),
            }
            if idle {
                boards_busy.set(false);
            }
        });
    }
}

/// Puts the server's board list into a tab, keeping its open board by id. A
/// cached board newer than the listed one (a write answered after the list
/// was read) is kept. Returns the open board when the server's copy of it is
/// newer than the one the tab held and its line is on screen.
fn take_boards(ws: &mut Workspace, mut fresh: Vec<BoardRef>) -> Option<BoardRef> {
    let open = ws.active_board_ref().cloned();
    for board in &mut fresh {
        if let Some(cached) = ws.boards.iter().find(|cached| cached.id == board.id)
            && cached.revision > board.revision
        {
            *board = cached.clone();
        }
    }
    ws.boards = fresh;
    let Some(open) = open else {
        ws.active_board = 0;
        return None;
    };
    match ws.boards.iter().position(|board| board.id == open.id) {
        Some(index) => {
            ws.active_board = index;
            let now = &ws.boards[index];
            (ws.board_line && now.revision > open.revision).then(|| now.clone())
        }
        None => {
            // The board left this workspace (moved, or another window moved
            // it): the line on screen stays, as this tab's own.
            ws.active_board = 0;
            ws.board_line = false;
            None
        }
    }
}

// The server workspace behind a local one, created on first use.
thread_local! {
    /// Tabs whose server workspace is being created right now.
    static CREATING: std::cell::RefCell<std::collections::HashSet<u32>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// A tab's claim on creating its server workspace, given back when the create
/// ends, also when the task waiting for it is dropped.
struct CreateClaim(u32);

impl Drop for CreateClaim {
    fn drop(&mut self) {
        CREATING.with(|keys| {
            keys.borrow_mut().remove(&self.0);
        });
    }
}

/// Tab `key`'s server workspace id, created on first use. None when the tab is
/// gone or another create for it is in flight (that one fills in `server_id`),
/// so one tab never gets two server workspaces.
fn server_workspace(
    workspaces: RwSignal<Vec<Workspace>>,
    key: u32,
) -> Option<impl std::future::Future<Output = Result<String, String>> + 'static> {
    let ws = find_workspace(workspaces, key)?;
    let existing = ws.backend().map(str::to_owned);
    let claim = match existing {
        Some(_) => None,
        None if CREATING.with(|keys| keys.borrow_mut().insert(key)) => Some(CreateClaim(key)),
        None => return None,
    };
    Some(async move {
        if let Some(id) = existing {
            return Ok(id);
        }
        let created = api::create_workspace(&ws.title, ws.kind.as_str()).await;
        drop(claim);
        let id = created?.id;
        if find_workspace(workspaces, key).is_none() {
            // The tab closed while its workspace was being made: it is closed
            // on the server too, so no list names a workspace without a tab.
            // The tab is gone, so there is no one to tell: the error is empty.
            api::archive_workspace(&id).await?;
            return Err(String::new());
        }
        let mut renamed = None;
        update_workspace(workspaces, key, |now| {
            now.server_id = Some(id.clone());
            if now.title != ws.title {
                renamed = Some(now.title.clone());
            }
        });
        // Renamed while the create was out: the server gets the newer title.
        if let Some(title) = renamed {
            api::rename_workspace(&id, &title).await?;
        }
        Ok(id)
    })
}

pub(crate) fn ensure_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let ShellState {
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move |key: u32| {
        let Some(pending) = server_workspace(workspaces, key) else {
            return;
        };
        boards_busy.set(true);
        spawn_detached(async move {
            match pending.await {
                Ok(id) => reload_boards(key, id),
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

thread_local! {
    /// The tab whose board a move is being written to, while it is: one write
    /// at a time, so a second move never races the first for a revision.
    static SAVING: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// Tabs whose line moved again while a write was out.
    static AGAIN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows `board`'s line on the analysis board, as the active tab's line.
fn show_line(s: AppState, board: &BoardRef) {
    let AnalysisState {
        board_variant,
        goto_sig,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let moves = board.moves();
    let pgn = board.pgn();
    update_workspace(
        s.shell.workspaces,
        s.shell.active_ws.get_untracked(),
        |ws| {
            ws.pgn = pgn.clone();
            ws.moves = moves.clone();
            ws.start_fen = board.start().to_owned();
            ws.variant = board.variant.clone();
            ws.ply = 0;
        },
    );
    reset_analysis_view(s);
    selected_pgn.set(pgn);
    selected_title.set(board.title.clone());
    selected_game_id.set(None);
    selected_moves.set(moves);
    board_variant.set(board.variant.clone());
    s.editor.editor_variant.set(board.variant.clone());
    variant_only.set(board.kind == "puzzle");
    tree_ply.set(0);
    goto_sig.set(Some(0));
}

/// Shows a newer revision of the open board. A person at the end of the line
/// sees the end of the new one (the move the assistant just played); anyone
/// else stays at the move they were looking at.
fn redraw_line(s: AppState, board: &BoardRef) {
    let AnalysisState {
        goto_sig,
        selected_moves,
        tree_ply,
        ..
    } = s.analysis;
    let ply = tree_ply.get_untracked();
    let at_end = ply >= selected_moves.with_untracked(Vec::len);
    show_line(s, board);
    let len = board.moves().len();
    let ply = if at_end { len } else { ply.min(len) };
    tree_ply.set(ply);
    goto_sig.set(Some(ply));
}

/// Makes board `id` tab `key`'s open board, its line the tab's line. A
/// Library game the tab showed is let go: the tab now shows the board.
fn open_board(s: AppState, key: u32, id: &str) {
    let mut opened = None;
    update_workspace(s.shell.workspaces, key, |ws| {
        if let Some(index) = ws.boards.iter().position(|board| board.id == id) {
            ws.forget_game();
            ws.active_board = index;
            ws.board_line = true;
            opened = Some(ws.boards[index].clone());
        }
    });
    if let Some(board) = opened
        && s.shell.active_ws.get_untracked() == key
    {
        show_line(s, &board);
        s.shell.boards_msg.set(String::new());
    }
}

/// Adds a board the server just answered to a tab's cached list.
fn cache_board(s: AppState, key: u32, board: &api::Board) {
    let board = to_board_ref(board);
    update_workspace(s.shell.workspaces, key, |ws| {
        match ws.boards.iter_mut().find(|cached| cached.id == board.id) {
            Some(cached) => *cached = board,
            None => ws.boards.push(board),
        }
    });
}

/// Stores tab `key`'s own line as a new board of its workspace, titled by its
/// first moves. None while the workspace is still being created.
fn keep_line(
    s: AppState,
    key: u32,
) -> Option<impl std::future::Future<Output = Result<api::Board, String>> + 'static> {
    let ws = find_workspace(s.shell.workspaces, key)?;
    let pending = server_workspace(s.shell.workspaces, key)?;
    let (start, title, content) = kept_line(&ws);
    let title = title.unwrap_or_else(|| say(s, "boards.unsaved_title"));
    Some(async move {
        let server = pending.await?;
        let kind = WorkspaceKind::Analysis.as_str();
        api::create_board("workspace", &server, kind, &title, &start, &content).await
    })
}

/// What keeping a tab's own line stores: where it starts, its title (None
/// for a line with no moves) and its content.
fn kept_line(ws: &Workspace) -> (String, Option<String>, String) {
    let start = ws.line_start().to_owned();
    let title = line_title(&start, &ws.moves);
    (start, title, with_moves("", &ws.moves))
}

/// The tab stops writing to its board: the line on screen stays, as the
/// tab's own, and the strip says why.
fn leave_board(s: AppState, key: u32, message: String) {
    if s.shell.active_ws.get_untracked() == key {
        save_workspace(s)();
    }
    update_workspace(s.shell.workspaces, key, |ws| ws.board_line = false);
    s.shell.boards_msg.set(message);
}

/// Keeps the active tab's line in the tab, and writes it to the tab's open
/// board if it has moved on from what the board stores. Run whenever the
/// line changes; `moved` says the board has just shown another position.
pub(crate) fn save_board_line(s: AppState) -> impl Fn(bool) + Copy + 'static {
    let save_workspace = save_workspace(s);
    move |moved: bool| {
        save_workspace();
        let key = s.shell.active_ws.get_untracked();
        if moved {
            note_start(s, key);
        }
        save_line(s, key);
    }
}

/// While the board shows the first position of its line, that position is
/// where the line starts. It is how a position loaded on the board itself is
/// heard of: the board's PGN of a line names no start. Only a position the
/// board has just reported counts, not one set from here and not drawn yet.
fn note_start(s: AppState, key: u32) {
    let AnalysisState {
        board_variant,
        fen,
        selected_moves,
        tree_ply,
        ..
    } = s.analysis;
    if s.shell.tab.get_untracked() != Tab::Analysis {
        return;
    }
    let at_start = tree_ply.get_untracked() == 0 || selected_moves.with_untracked(Vec::is_empty);
    let position = fen.get_untracked();
    if !at_start || position.is_empty() {
        return;
    }
    let variant = board_variant.get_untracked();
    update_workspace(s.shell.workspaces, key, |ws| {
        if ws.kind == WorkspaceKind::Analysis {
            ws.start_fen = position;
            ws.variant = variant;
        }
    });
}

/// What a new line on screen does to its tab's open board.
#[derive(Debug, PartialEq)]
enum LineWrite {
    /// Nothing: the tab is on no board, or the board holds this line.
    Keep,
    /// The board refuses writes.
    Locked(BoardRef),
    /// The line no longer starts where the board does (another position was
    /// loaded): it is not the board's line any more.
    Elsewhere(BoardRef),
    /// The line is written to the board.
    Write(BoardRef),
}

fn line_write(ws: &Workspace, moves: &[String]) -> LineWrite {
    if !ws.board_line || ws.kind != WorkspaceKind::Analysis || ws.game_id().is_some() {
        return LineWrite::Keep;
    }
    let Some(board) = ws.active_board_ref().cloned() else {
        return LineWrite::Keep;
    };
    if !same_start(ws.line_start(), board.start()) {
        LineWrite::Elsewhere(board)
    } else if same_moves(moves, &board.moves()) {
        LineWrite::Keep
    } else if board.locked() {
        LineWrite::Locked(board)
    } else {
        LineWrite::Write(board)
    }
}

fn save_line(s: AppState, key: u32) {
    if SAVING.with(|saving| saving.get().is_some()) {
        AGAIN.with(|again| {
            let mut again = again.borrow_mut();
            if !again.contains(&key) {
                again.push(key);
            }
        });
        return;
    }
    let Some(ws) = find_workspace(s.shell.workspaces, key) else {
        return;
    };
    let moves = if s.shell.active_ws.get_untracked() == key {
        s.analysis.selected_moves.get_untracked()
    } else {
        ws.moves.clone()
    };
    let board = match line_write(&ws, &moves) {
        LineWrite::Keep => return,
        LineWrite::Locked(board) => {
            let message = say_with(s, "boards.locked_kept", &[("title", board.title)]);
            leave_board(s, key, message);
            return;
        }
        LineWrite::Elsewhere(board) => {
            let message = say_with(s, "boards.left_position", &[("title", board.title)]);
            leave_board(s, key, message);
            return;
        }
        LineWrite::Write(board) => board,
    };
    SAVING.with(|saving| saving.set(Some(key)));
    let content = with_moves(&board.content_json, &moves);
    let reload_boards = crate::handlers::reload_boards(s);
    spawn_detached(async move {
        let answer = api::update_board(&board.id, board.revision, &content).await;
        SAVING.with(|saving| saving.set(None));
        match answer {
            Ok(saved) => cache_board(s, key, &saved),
            Err(error) => {
                // Stale or refused: nothing is overwritten, and nothing is lost.
                let message = say_with(
                    s,
                    "boards.not_saved",
                    &[("title", board.title.clone()), ("error", error)],
                );
                leave_board(s, key, message);
                if let Some(server) =
                    find_workspace(s.shell.workspaces, key).and_then(|ws| ws.server_id)
                {
                    reload_boards(key, server);
                }
            }
        }
        for key in AGAIN.with(|again| std::mem::take(&mut *again.borrow_mut())) {
            save_line(s, key);
        }
    });
}

/// Opens one of the active tab's boards. A line the tab holds that nothing
/// stores is first kept as a board of its own, so opening never loses it.
pub(crate) fn select_board(s: AppState) -> impl Fn(String) + Copy + 'static {
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move |id: String| {
        let key = active_ws.get_untracked();
        save_workspace(s)();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        if !ws.unsaved_line() {
            open_board(s, key, &id);
            return;
        }
        let Some(keep) = keep_line(s, key) else {
            boards_msg.set(say(s, "boards.target_busy"));
            return;
        };
        boards_busy.set(true);
        spawn_detached(async move {
            match keep.await {
                Ok(kept) => {
                    cache_board(s, key, &kept);
                    open_board(s, key, &id);
                    match find_workspace(workspaces, key).and_then(|ws| ws.server_id) {
                        Some(server) => reload_boards(key, server),
                        None => boards_busy.set(false),
                    }
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

/// Opens revision `revision` of the active tab's open board as a new board
/// beside it. The board and its history stay as they are.
pub(crate) fn open_revision_copy(s: AppState) -> impl Fn(i64) + Copy + 'static {
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move |revision: i64| {
        let key = active_ws.get_untracked();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(board) = ws.open_board() else {
            boards_msg.set(say(s, "boards.none_open"));
            return;
        };
        let id = board.id.clone();
        let title = say_with(
            s,
            "boards.revision_title",
            &[
                ("title", board.title.clone()),
                ("revision", revision.to_string()),
            ],
        );
        let server_id = ws.server_id.clone();
        boards_busy.set(true);
        spawn_detached(async move {
            match api::copy_board_revision(&id, revision, &title).await {
                Ok(copy) => {
                    cache_board(s, key, &copy);
                    open_board(s, key, &copy.id);
                    match server_id {
                        Some(server) => reload_boards(key, server),
                        None => boards_busy.set(false),
                    }
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

/// Keeps the active tab's own line as a new board and opens it: the way back
/// onto a board after a refused write.
pub(crate) fn keep_line_as_board(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        save_workspace(s)();
        let Some(keep) = keep_line(s, key) else {
            boards_msg.set(say(s, "boards.target_busy"));
            return;
        };
        boards_busy.set(true);
        spawn_detached(async move {
            match keep.await {
                Ok(kept) => {
                    cache_board(s, key, &kept);
                    open_board(s, key, &kept.id);
                    match find_workspace(workspaces, key).and_then(|ws| ws.server_id) {
                        Some(server) => reload_boards(key, server),
                        None => boards_busy.set(false),
                    }
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

/// A new board from the position on screen, opened at once. A line the tab
/// holds that nothing stores is kept as a board first.
pub(crate) fn new_board(s: AppState) -> impl Fn() + Copy + 'static {
    let AnalysisState { fen, .. } = s.analysis;
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        save_workspace(s)();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(server_id) = ws.backend().map(str::to_string) else {
            boards_msg.set(say(s, "boards.no_server"));
            return;
        };
        let keep = if ws.unsaved_line() {
            match keep_line(s, key) {
                Some(keep) => Some(keep),
                None => {
                    boards_msg.set(say(s, "boards.target_busy"));
                    return;
                }
            }
        } else {
            None
        };
        let fen = fen.get_untracked();
        let title = format!("{} {}", ws.title, ws.boards.len() + 1);
        let kind = ws.kind;
        boards_busy.set(true);
        spawn_detached(async move {
            if let Some(keep) = keep {
                match keep.await {
                    Ok(kept) => cache_board(s, key, &kept),
                    Err(error) => {
                        boards_msg.set(error);
                        boards_busy.set(false);
                        return;
                    }
                }
            }
            match api::create_board("workspace", &server_id, kind.as_str(), &title, &fen, "").await
            {
                Ok(board) => {
                    cache_board(s, key, &board);
                    open_board(s, key, &board.id);
                    reload_boards(key, server_id);
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

pub(crate) fn copy_active_board(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(board) = ws.open_board() else {
            boards_msg.set(say(s, "boards.none_to_copy"));
            return;
        };
        let id = board.id.clone();
        let title = say_with(s, "boards.copy_title", &[("title", board.title.clone())]);
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_detached(async move {
            match api::copy_board(&id, Some(&title)).await {
                Ok(_) => match server_id {
                    Some(server_id) => reload_boards(key, server_id),
                    None => boards_busy.set(false),
                },
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

// Move the open board into another workspace.
//
// The target workspace may not have a server side yet, so it is created
// first; then the move is a revision-checked reparent and both lists are
// refreshed, because the board leaves one workspace and appears in another.
pub(crate) fn move_active_board(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState {
        active_ws,
        board_move_target,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(board) = ws.open_board() else {
            boards_msg.set(say(s, "boards.none_open"));
            return;
        };
        let board_id = board.id.clone();
        let revision = board.revision;
        let Ok(target_key) = board_move_target.get_untracked().parse::<u32>() else {
            boards_msg.set(say(s, "boards.choose_target"));
            return;
        };
        if target_key == key {
            boards_msg.set(say(s, "boards.already_here"));
            return;
        }
        if find_workspace(workspaces, target_key).is_none() {
            boards_msg.set(say(s, "boards.target_gone"));
            return;
        }
        let Some(pending) = server_workspace(workspaces, target_key) else {
            boards_msg.set(say(s, "boards.target_busy"));
            return;
        };
        let source_server = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_detached(async move {
            let target_server = match pending.await {
                Ok(id) => id,
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                    return;
                }
            };
            match api::reparent_board(&board_id, "workspace", &target_server, revision).await {
                Ok(_) => {
                    boards_msg.set(String::new());
                    board_move_target.set(String::new());
                    reload_boards(target_key, target_server);
                    if let Some(server) = source_server {
                        reload_boards(key, server);
                    }
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

pub(crate) fn toggle_active_board_lock(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(board) = ws.open_board() else {
            boards_msg.set(say(s, "boards.none_open"));
            return;
        };
        let id = board.id.clone();
        let locked = board.locked();
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_detached(async move {
            match api::lock_board(&id, !locked).await {
                Ok(_) => match server_id {
                    Some(server_id) => reload_boards(key, server_id),
                    None => boards_busy.set(false),
                },
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

pub(crate) fn activate_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let AnalysisState {
        board_variant,
        goto_sig,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let EditorState { editor_variant, .. } = s.editor;
    let ensure_workspace = crate::handlers::ensure_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |key: u32| {
        save_workspace();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        active_ws.set(key);
        // The strip shows whatever the server holds for this workspace. A blank
        // New tab has nothing on the server until it becomes something.
        if ws.kind != WorkspaceKind::New {
            ensure_workspace(key);
        }
        if ws.kind != WorkspaceKind::Analysis {
            tab.set(ws.kind.tab());
            return;
        }
        tab.set(Tab::Analysis);
        // A tab on a board shows what the board stores, which the assistant
        // may have moved on since the tab was last seen.
        if let Some(board) = ws.open_board() {
            let board = returning_line(board, &ws.moves, writing(key));
            let ply = ws.ply.min(board.moves().len());
            show_line(s, &board);
            tree_ply.set(ply);
            goto_sig.set(Some(ply));
            return;
        }
        selected_pgn.set(ws.shown_pgn());
        selected_title.set(ws.title.clone());
        selected_game_id.set(ws.game_id());
        selected_moves.set(ws.moves.clone());
        board_variant.set(ws.variant.clone());
        editor_variant.set(ws.variant.clone());
        variant_only.set(ws.preview_only);
        tree_ply.set(ws.ply);
        goto_sig.set(Some(ws.ply));
        reset_analysis_view(s);
        if let Some(id) = ws.game_id() {
            load_game_extras(s, id);
        }
    }
}

/// Whether a move of tab `key` is being written, or waits to be.
fn writing(key: u32) -> bool {
    SAVING.with(|saving| saving.get() == Some(key))
        || AGAIN.with(|again| again.borrow().contains(&key))
}

/// The line a tab returns to on its open board. While a move of it is being
/// written the cached board does not hold that move yet: the tab's own line
/// is the newer one, and drawing the cached board would write the move away.
fn returning_line(board: &BoardRef, tab_moves: &[String], writing: bool) -> BoardRef {
    let mut board = board.clone();
    if writing {
        board.content_json = with_moves(&board.content_json, tab_moves);
    }
    board
}

/// A closed tab's server workspace is archived, not deleted: its boards stay,
/// and it can be reopened from the board tree.
fn archive_server_side(s: AppState, key: u32) {
    let Some(server) = find_workspace(s.shell.workspaces, key).and_then(|ws| ws.server_id) else {
        return;
    };
    spawn_detached(async move {
        if let Err(error) = api::archive_workspace(&server).await {
            s.shell.status.set(error);
            return;
        }
        // The Closed workspaces list may be open: it shows this one at once.
        if let Ok(list) = api::archived_workspaces().await {
            s.shell.closed_workspaces.set(list);
        }
    });
}

/// Reopens a closed server workspace in a tab of its own, with its boards.
pub(crate) fn reopen_workspace(s: AppState) -> impl Fn(rbc_wire::Workspace) + Copy + 'static {
    let ShellState {
        active_ws,
        closed_workspaces,
        status,
        ..
    } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |closed: rbc_wire::Workspace| {
        spawn_detached(async move {
            if let Err(error) = api::restore_workspace(&closed.id).await {
                status.set(error);
                return;
            }
            closed_workspaces.update(|list| list.retain(|w| w.id != closed.id));
            save_workspace();
            let key = bind_tab(s, &closed.id, &closed.title);
            if active_ws.get_untracked() != key {
                activate_workspace(key);
            }
        });
    }
}

/// Goes to board `board_id` of server workspace `server` (titled `title`):
/// its tab is activated, or opened when no tab shows it (a closed workspace is
/// reopened), and the board is selected there.
pub(crate) fn open_target_board(s: AppState) -> impl Fn(String, String, String) + Copy + 'static {
    let ShellState {
        active_ws,
        boards_msg,
        workspaces,
        ..
    } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    let select_board = crate::handlers::select_board(s);
    move |board_id: String, server: String, title: String| {
        let bound = workspaces.with_untracked(|list| {
            list.iter()
                .any(|w| w.server_id.as_deref() == Some(server.as_str()))
        });
        spawn_detached(async move {
            if !bound && let Err(error) = api::restore_workspace(&server).await {
                boards_msg.set(error);
                return;
            }
            let board = match api::get_board(&board_id).await {
                Ok(board) => board,
                Err(error) => {
                    boards_msg.set(error);
                    return;
                }
            };
            let key = bind_tab(s, &server, &title);
            if active_ws.get_untracked() != key {
                activate_workspace(key);
            }
            cache_board(s, key, &board);
            select_board(board.id);
        });
    }
}

/// The tab bound to server workspace `server`, opened as an analysis tab
/// beside the others when no tab is.
fn bind_tab(s: AppState, server: &str, title: &str) -> u32 {
    let workspaces = s.shell.workspaces;
    if let Some(key) = workspaces.with_untracked(|list| {
        list.iter()
            .find(|w| w.server_id.as_deref() == Some(server))
            .map(|w| w.key)
    }) {
        return key;
    }
    let key = next_ws_key(s);
    let mut ws = Workspace::new(key, WorkspaceKind::Analysis, title.to_owned());
    ws.server_id = Some(server.to_owned());
    ws.pgn = "*".into();
    let active = s.shell.active_ws.get_untracked();
    workspaces.update(|list| place_tab(list, active, ws));
    key
}

pub(crate) fn close_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let AnalysisState {
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        ..
    } = s.analysis;
    let ShellState {
        active_ws,
        workspaces,
        ..
    } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    let new_blank_tab = crate::handlers::new_blank_tab(s);
    move |key: u32| {
        archive_server_side(s, key);
        let was_active = active_ws.get_untracked() == key;
        let next = workspaces.with_untracked(|list| {
            let idx = list.iter().position(|w| w.key == key);
            idx.and_then(|i| {
                list.get(i + 1)
                    .or_else(|| i.checked_sub(1).and_then(|j| list.get(j)))
                    .map(|w| w.key)
            })
        });
        workspaces.update(|list| list.retain(|w| w.key != key));
        if was_active {
            match next {
                Some(key) => activate_workspace(key),
                None => {
                    active_ws.set(0);
                    selected_pgn.set(String::new());
                    selected_title.set(String::new());
                    selected_game_id.set(None);
                    selected_moves.set(Vec::new());
                    tree_ply.set(0);
                    // Like En Croissant: closing the last tab leaves a New tab.
                    new_blank_tab();
                }
            }
        }
    }
}

pub(crate) fn create_analysis_workspace(
    s: AppState,
) -> impl Fn(String, String, Vec<String>, String, usize) + Copy + 'static {
    let AnalysisState {
        board_variant,
        goto_sig,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let ShellState {
        active_ws,
        boards_msg,
        tab,
        workspaces,
        ..
    } = s.shell;
    let EditorState { editor_variant, .. } = s.editor;
    let save_workspace = crate::handlers::save_workspace(s);
    move |title: String, pgn: String, moves: Vec<String>, variant: String, ply: usize| {
        save_workspace();
        let key = next_ws_key(s);
        let active = active_ws.get_untracked();
        let mut ws = Workspace::new(key, WorkspaceKind::Analysis, title.clone());
        ws.start_fen = pgn_tag(&pgn, "FEN").unwrap_or(START_FEN).to_owned();
        ws.pgn = pgn.clone();
        ws.ply = ply;
        ws.variant = variant.clone();
        ws.moves = moves.clone();
        workspaces.update(|list| place_tab(list, active, ws));
        // Create the server side straight away. Without it the strip's board
        // actions can only refuse ("the workspace has no server side yet"),
        // which left a fresh tab unable to store a board at all.
        if let Some(pending) = server_workspace(workspaces, key) {
            spawn_detached(async move {
                if let Err(error) = pending.await {
                    boards_msg.set(error);
                }
            });
        }
        active_ws.set(key);
        selected_pgn.set(pgn);
        selected_title.set(title);
        selected_game_id.set(None);
        selected_moves.set(moves);
        editor_variant.set(variant.clone());
        board_variant.set(variant);
        variant_only.set(false);
        tree_ply.set(ply);
        goto_sig.set(Some(ply));
        reset_analysis_view(s);
        tab.set(Tab::Analysis);
    }
}

pub(crate) fn new_workspace(s: AppState) -> impl Fn() + Copy + 'static {
    let SettingsState { language, .. } = s.settings;
    let create_analysis_workspace = crate::handlers::create_analysis_workspace(s);
    move || {
        create_analysis_workspace(
            i18n::t(&language.get(), "practice.new_analysis_tab").into(),
            "*".into(),
            Vec::new(),
            "standard".into(),
            0,
        );
    }
}

pub(crate) fn open_study_board(
    s: AppState,
) -> impl Fn(api::Board, Vec<String>, usize) + Copy + 'static {
    let create_analysis_workspace = crate::handlers::create_analysis_workspace(s);
    move |board: api::Board, moves: Vec<String>, ply: usize| {
        let pgn = crate::board::pgn_for(&board, &moves);
        let ply = ply.min(moves.len());
        create_analysis_workspace(board.title, pgn, moves, board.variant, ply);
    }
}

/// Shows study `id` on the Study page.
pub(crate) fn open_study(s: AppState) -> impl Fn(String) + Copy + 'static {
    let ShellState { study_id, .. } = s.shell;
    let switch_tab = crate::handlers::switch_tab(s);
    move |id: String| {
        study_id.set(Some(id));
        switch_tab(Tab::Study);
    }
}

// Pin an assistant conversation into a tab of its own, so two sessions can
// be watched side by side. Re-pinning focuses the tab it already has.
pub(crate) fn pin_session(s: AppState) -> impl Fn(String) + Copy + 'static {
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let save_workspace = crate::handlers::save_workspace(s);
    move |session_id: String| {
        save_workspace();
        let existing = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| {
                    w.kind == WorkspaceKind::Assistant
                        && w.session_id.as_deref() == Some(session_id.as_str())
                })
                .map(|w| w.key)
        });
        let key = match existing {
            Some(key) => key,
            None => {
                let key = next_ws_key(s);
                let active = active_ws.get_untracked();
                let title = i18n::t(&language.get_untracked(), "nav.assistant").to_string();
                let mut ws = Workspace::new(key, WorkspaceKind::Assistant, title);
                ws.session_id = Some(session_id.clone());
                workspaces.update(|list| place_tab(list, active, ws));
                key
            }
        };
        active_ws.set(key);
        tab.set(Tab::Assistant);
    }
}

pub(crate) fn open_page_tab(s: AppState) -> impl Fn(WorkspaceKind) + Copy + 'static {
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let save_workspace = crate::handlers::save_workspace(s);
    move |kind: WorkspaceKind| {
        save_workspace();
        let existing =
            workspaces.with_untracked(|list| list.iter().find(|w| w.kind == kind).map(|w| w.key));
        let active = active_ws.get_untracked();
        let key = match existing {
            Some(key) => {
                // The page already has a tab: go there, and drop the blank tab
                // that asked for it.
                workspaces.update(|list| {
                    list.retain(|w| !(w.key == active && w.kind == WorkspaceKind::New))
                });
                key
            }
            None => {
                let key = next_ws_key(s);
                let title = i18n::t(&language.get_untracked(), kind.tab().label());
                workspaces.update(|list| {
                    place_tab(list, active, Workspace::new(key, kind, title.into()))
                });
                key
            }
        };
        active_ws.set(key);
        tab.set(kind.tab());
    }
}

/// Open a Library game in a review tab of its own. A game already under review
/// goes to its tab; a blank New tab becomes the review.
pub(crate) fn open_review(s: AppState) -> impl Fn((i64, String)) + Copy + 'static {
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let LibraryState { db_list, .. } = s.library;
    let save_workspace = crate::handlers::save_workspace(s);
    move |(game, title): (i64, String)| {
        save_workspace();
        let active = active_ws.get_untracked();
        let existing =
            workspaces.with_untracked(|list| game_tab(list, WorkspaceKind::Review, game));
        let key = match existing {
            Some(key) => {
                workspaces.update(|list| {
                    list.retain(|w| !(w.key == active && w.kind == WorkspaceKind::New))
                });
                key
            }
            None => {
                let key = next_ws_key(s);
                let mut ws = Workspace::new(key, WorkspaceKind::Review, title);
                ws.show_game(game, db_list.with_untracked(|list| open_database(list)));
                workspaces.update(|list| place_tab(list, active, ws));
                key
            }
        };
        active_ws.set(key);
        tab.set(Tab::Review);
    }
}

pub(crate) fn move_workspace(s: AppState) -> impl Fn(u32, i32) + Copy + 'static {
    let ShellState { workspaces, .. } = s.shell;
    move |key: u32, delta: i32| {
        workspaces.update(|list| {
            let Some(index) = list.iter().position(|w| w.key == key) else {
                return;
            };
            let target = index as i32 + delta;
            if target >= 0 && (target as usize) < list.len() {
                list.swap(index, target as usize);
            }
        });
    }
}

/// Gives a tab's server workspace the tab's title, so the board tree, the
/// assistant and MCP name it as the tab bar does.
fn rename_server_side(s: AppState, key: u32) {
    let Some(ws) = find_workspace(s.shell.workspaces, key) else {
        return;
    };
    let Some(server) = ws.server_id else {
        // Created with whatever title the tab has when it is created.
        return;
    };
    spawn_detached(async move {
        if let Err(error) = api::rename_workspace(&server, &ws.title).await {
            s.shell.status.set(error);
        }
    });
}

pub(crate) fn commit_rename(s: AppState) -> impl Fn() + Copy + 'static {
    let AnalysisState { selected_title, .. } = s.analysis;
    let ShellState {
        active_ws,
        rename_text,
        renaming_ws,
        workspaces,
        ..
    } = s.shell;
    move || {
        let Some(key) = renaming_ws.get_untracked() else {
            return;
        };
        let text = rename_text.get_untracked().trim().to_owned();
        if !text.is_empty() {
            update_workspace(workspaces, key, |ws| ws.title = text.clone());
            rename_server_side(s, key);
            if active_ws.get_untracked() == key
                && workspaces
                    .with_untracked(|list| list.iter().find(|w| w.key == key).map(|w| w.kind))
                    == Some(WorkspaceKind::Analysis)
            {
                selected_title.set(text);
            }
        }
        renaming_ws.set(None);
    }
}

pub(crate) fn switch_tab(s: AppState) -> impl Fn(Tab) + Copy + 'static {
    let AnalysisState {
        goto_sig, tree_ply, ..
    } = s.analysis;
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |next: Tab| {
        if tab.get_untracked() == Tab::Analysis && next != Tab::Analysis {
            save_workspace();
        }
        if let Some(kind) = WorkspaceKind::of_page(next) {
            if let Some(key) = workspaces
                .with_untracked(|list| list.iter().find(|w| w.kind == kind).map(|w| w.key))
            {
                active_ws.set(key);
            }
            tab.set(next);
            return;
        }
        if next == Tab::Review {
            // Back to the review you had open. A New tab asks which game instead.
            let active = active_ws.get_untracked();
            let open = workspaces.with_untracked(|list| {
                let kind = list.iter().find(|w| w.key == active).map(|w| w.kind);
                if matches!(kind, Some(WorkspaceKind::New | WorkspaceKind::Review)) {
                    None
                } else {
                    list.iter()
                        .rev()
                        .find(|w| w.kind == WorkspaceKind::Review)
                        .map(|w| w.key)
                }
            });
            if let Some(key) = open {
                activate_workspace(key);
                return;
            }
        }
        if next == Tab::Analysis {
            let active_kind = workspaces.with_untracked(|list| {
                list.iter()
                    .find(|w| w.key == active_ws.get_untracked())
                    .map(|w| w.kind)
            });
            if active_kind != Some(WorkspaceKind::Analysis)
                && let Some(key) = workspaces.with_untracked(|list| {
                    list.iter()
                        .rev()
                        .find(|w| w.kind == WorkspaceKind::Analysis)
                        .map(|w| w.key)
                })
            {
                activate_workspace(key);
                return;
            }
            if tree_ply.get_untracked() > 0 {
                goto_sig.set(Some(tree_ply.get_untracked()));
            }
        }
        tab.set(next);
    }
}

pub(crate) fn open_game_at(s: AppState) -> impl Fn((api::Game, usize)) + Copy + 'static {
    let AnalysisState {
        ann_ply,
        board_variant,
        goto_sig,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let ShellState { status, tab, .. } = s.shell;
    let EditorState { editor_variant, .. } = s.editor;
    let SettingsState { language, .. } = s.settings;
    let remember_workspace = crate::handlers::remember_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |(g, ply): (api::Game, usize)| {
        save_workspace();
        let sans: Vec<String> = g.moves.split_whitespace().map(str::to_owned).collect();
        let preview_only = g
            .variant
            .as_deref()
            .is_some_and(|v| !VARIANTS.iter().any(|(value, _)| *value == v));
        let variant_name = g.variant.clone().unwrap_or_else(|| "standard".into());
        board_variant.set(variant_name.clone());
        editor_variant.set(variant_name.clone());
        variant_only.set(preview_only);
        if preview_only {
            selected_pgn.set(line_pgn(&g.fen, &[], &variant_name));
            status.set(i18n::tf(
                &language.get(),
                "status.d04",
                &[("variant", g.variant.clone().unwrap_or_default())],
            ));
        } else {
            selected_pgn.set(line_pgn(&g.fen, &sans, &variant_name));
        }
        selected_game_id.set(Some(g.id));
        selected_moves.set(sans.clone());
        selected_title.set(game_title(
            &g.white,
            &g.black,
            &g.result,
            g.variant.as_deref(),
        ));
        remember_workspace(
            g.id,
            selected_title.get_untracked(),
            selected_pgn.get_untracked(),
            sans.clone(),
            variant_name.clone(),
            preview_only,
        );
        let ply = if preview_only { 0 } else { ply.min(sans.len()) };
        reset_analysis_view(s);
        tree_ply.set(ply);
        ann_ply.set(ply as i64);
        goto_sig.set(Some(ply));
        load_game_extras(s, g.id);
        tab.set(Tab::Analysis);
    }
}

pub(crate) fn open_game(s: AppState) -> impl Fn(api::Game) + Copy + 'static {
    let open_game_at = crate::handlers::open_game_at(s);
    move |game| open_game_at((game, 0))
}

/// A new tab takes the place of the blank New tab the user is on (En Croissant's
/// rule); otherwise it goes at the end.
pub(crate) fn place_tab(list: &mut Vec<Workspace>, active: u32, ws: Workspace) {
    match list
        .iter()
        .position(|w| w.key == active && w.kind == WorkspaceKind::New)
    {
        Some(index) => list[index] = ws,
        None => list.push(ws),
    }
}

/// Whether closing this tab would lose moves: an analysis line that is neither
/// a Library game nor a stored board's.
pub(crate) fn has_unsaved_moves(ws: &Workspace) -> bool {
    ws.unsaved_line()
}

/// A blank tab showing the New tab page. Reuses the blank tab if there is one.
pub(crate) fn new_blank_tab(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState {
        active_ws,
        tab,
        workspaces,
        ..
    } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let save_workspace = crate::handlers::save_workspace(s);
    move || {
        save_workspace();
        let key = match workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| w.kind == WorkspaceKind::New)
                .map(|w| w.key)
        }) {
            Some(key) => key,
            None => {
                let key = next_ws_key(s);
                workspaces.update(|list| {
                    list.push(Workspace::new(
                        key,
                        WorkspaceKind::New,
                        i18n::t(&language.get_untracked(), "ws.new_tab").into(),
                    ))
                });
                key
            }
        };
        active_ws.set(key);
        tab.set(Tab::Blank);
    }
}

/// A copy of an analysis tab, opened beside the others.
pub(crate) fn duplicate_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let ShellState { workspaces, .. } = s.shell;
    let save_workspace = crate::handlers::save_workspace(s);
    let create_analysis_workspace = crate::handlers::create_analysis_workspace(s);
    move |key: u32| {
        save_workspace();
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        if ws.kind != WorkspaceKind::Analysis {
            return;
        }
        create_analysis_workspace(
            format!("{} (2)", ws.title),
            ws.shown_pgn(),
            ws.moves,
            ws.variant,
            ws.ply,
        );
    }
}

/// Moves a tab to `index` (drag and drop).
pub(crate) fn reorder_workspace(s: AppState) -> impl Fn(u32, usize) + Copy + 'static {
    let ShellState { workspaces, .. } = s.shell;
    move |key: u32, index: usize| {
        workspaces.update(|list| {
            let Some(from) = list.iter().position(|w| w.key == key) else {
                return;
            };
            let ws = list.remove(from);
            list.insert(index.min(list.len()), ws);
        });
    }
}

/// Activates the tab `delta` places from the active one, wrapping around.
pub(crate) fn cycle_workspace(s: AppState) -> impl Fn(i32) + Copy + 'static {
    let ShellState {
        active_ws,
        workspaces,
        ..
    } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    move |delta: i32| {
        let next = workspaces.with_untracked(|list| {
            if list.is_empty() {
                return None;
            }
            let at = list
                .iter()
                .position(|w| w.key == active_ws.get_untracked())
                .unwrap_or(0) as i32;
            let n = list.len() as i32;
            Some(list[((at + delta) % n + n) as usize % list.len()].key)
        });
        if let Some(key) = next {
            activate_workspace(key);
        }
    }
}

/// Activates the tab at a 1-based position; 9 is always the last tab.
pub(crate) fn activate_position(s: AppState) -> impl Fn(usize) + Copy + 'static {
    let ShellState { workspaces, .. } = s.shell;
    let activate_workspace = crate::handlers::activate_workspace(s);
    move |position: usize| {
        let key = workspaces.with_untracked(|list| {
            if position >= 9 {
                list.last().map(|w| w.key)
            } else {
                list.get(position.saturating_sub(1)).map(|w| w.key)
            }
        });
        if let Some(key) = key {
            activate_workspace(key);
        }
    }
}

/// Closes a tab, first asking when it holds moves that are not saved.
pub(crate) fn request_close(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let ShellState {
        confirm_close,
        workspaces,
        ..
    } = s.shell;
    let save_workspace = crate::handlers::save_workspace(s);
    let close_workspace = crate::handlers::close_workspace(s);
    move |key: u32| {
        save_workspace();
        let dirty = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| w.key == key)
                .is_some_and(has_unsaved_moves)
        });
        if dirty {
            confirm_close.set(Some(key));
        } else {
            close_workspace(key);
        }
    }
}

/// Closes every tab but `key`, skipping (and keeping) any with unsaved moves.
pub(crate) fn close_others(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let ShellState { workspaces, .. } = s.shell;
    let save_workspace = crate::handlers::save_workspace(s);
    let activate_workspace = crate::handlers::activate_workspace(s);
    move |key: u32| {
        save_workspace();
        let closing: Vec<u32> = workspaces.with_untracked(|list| {
            list.iter()
                .filter(|w| w.key != key && !has_unsaved_moves(w))
                .map(|w| w.key)
                .collect()
        });
        for closed in &closing {
            archive_server_side(s, *closed);
        }
        workspaces.update(|list| list.retain(|w| !closing.contains(&w.key)));
        activate_workspace(key);
    }
}

/// An answer to the unsaved-moves prompt.
#[derive(Clone, Copy)]
pub(crate) enum CloseChoice {
    /// Keep the moves in the Library, then close.
    Save,
    Discard,
    Cancel,
}

/// Answers the unsaved-moves prompt.
pub(crate) fn resolve_close(s: AppState) -> impl Fn(CloseChoice) + Copy + 'static {
    let ShellState {
        confirm_close,
        status,
        workspaces,
        ..
    } = s.shell;
    let close_workspace = crate::handlers::close_workspace(s);
    move |choice: CloseChoice| {
        let Some(key) = confirm_close.get_untracked() else {
            return;
        };
        confirm_close.set(None);
        match choice {
            CloseChoice::Discard => close_workspace(key),
            CloseChoice::Save => {
                let Some(pgn) = find_workspace(workspaces, key).map(|w| w.pgn) else {
                    return;
                };
                spawn_detached(async move {
                    match api::import_pgn_ids(&pgn).await {
                        Ok(_) => close_workspace(key),
                        Err(error) => status.set(error),
                    }
                });
            }
            CloseChoice::Cancel => {}
        }
    }
}

/// The open game's annotations, details and evals. Opening another game
/// before these arrive makes them stale, so game A's data never lands on B,
/// and neither does it on a tab that left the game some other way.
pub(crate) fn load_game_extras(s: AppState, id: i64) {
    let ticket = s.analysis.game_load.ticket();
    let AnalysisState {
        annotations,
        game_detail,
        evals,
        selected_game_id,
        ..
    } = s.analysis;
    let open = move || ticket.current() && selected_game_id.get_untracked() == Some(id);
    spawn_detached(async move {
        let found = api::annotations(id).await;
        if !open() {
            return;
        }
        if let Ok(a) = found {
            annotations.set(a);
        }
        let detail = api::get_game(id).await;
        if !open() {
            return;
        }
        if let Ok(d) = detail {
            game_detail.set(Some(d));
        }
        let found = api::evals(id, None).await;
        if open()
            && let Ok(e) = found
        {
            evals.set(e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(id: &str, revision: i64) -> BoardRef {
        serde_json::from_value(serde_json::json!({"id": id, "title": id, "revision": revision}))
            .unwrap()
    }

    fn tab_on(open: &str, boards: Vec<BoardRef>) -> Workspace {
        let mut ws = Workspace::new(1, WorkspaceKind::Analysis, "T".into());
        ws.active_board = boards.iter().position(|b| b.id == open).unwrap();
        ws.boards = boards;
        ws.board_line = true;
        ws
    }

    #[test]
    fn a_board_write_reloads_only_the_tabs_that_hold_it() {
        let bound = |key: u32, boards: Vec<BoardRef>| {
            let mut ws = Workspace::new(key, WorkspaceKind::Analysis, "T".into());
            ws.boards = boards;
            ws.server_id = Some(format!("w{key}"));
            ws
        };
        let mut local = bound(4, vec![board("d", 1)]);
        local.server_id = None;
        let list = [
            bound(1, vec![board("a", 1)]),
            bound(2, vec![board("b", 1), board("c", 1)]),
            bound(3, vec![]),
            local,
        ];
        let reload = |all: bool, boards: &[&str]| {
            let written = Written {
                due: false,
                all,
                boards: boards.iter().map(|id| id.to_string()).collect(),
            };
            tabs_to_reload(&list, &written)
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        assert_eq!(reload(false, &["c"]), [2]);
        assert_eq!(reload(false, &["a", "b"]), [1, 2]);
        assert_eq!(reload(false, &[]), Vec::<u32>::new());
        // A board no tab holds may be new in any of them; a tab without a
        // server copy has nothing to read again.
        assert_eq!(reload(false, &["new"]), [1, 2, 3]);
        assert_eq!(reload(true, &["a"]), [1, 2, 3]);
    }

    #[test]
    fn a_newer_stored_revision_of_the_open_board_is_drawn_again() {
        let mut ws = tab_on("b", vec![board("a", 1), board("b", 2)]);
        let newer = take_boards(&mut ws, vec![board("a", 1), board("b", 3)]);
        assert_eq!(newer.map(|b| b.revision), Some(3));
        assert_eq!(ws.open_board().map(|b| b.id.as_str()), Some("b"));
    }

    #[test]
    fn a_list_read_before_a_write_answered_never_takes_the_board_back() {
        let mut ws = tab_on("b", vec![board("b", 4)]);
        let newer = take_boards(&mut ws, vec![board("c", 1), board("b", 3)]);
        assert_eq!(newer, None);
        assert_eq!(ws.open_board().map(|b| b.revision), Some(4));
        assert_eq!(ws.active_board, 1, "the open board is followed by id");
    }

    #[test]
    fn a_board_that_left_the_workspace_leaves_its_line_with_the_tab() {
        let mut ws = tab_on("b", vec![board("a", 1), board("b", 2)]);
        ws.moves = vec!["e4".into()];
        assert_eq!(take_boards(&mut ws, vec![board("a", 1)]), None);
        assert!(!ws.board_line);
        assert!(ws.unsaved_line(), "the moves are the tab's own now");
    }

    const ROOK_END: &str = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";

    fn moves(list: &[&str]) -> Vec<String> {
        list.iter().map(|san| san.to_string()).collect()
    }

    fn stored(id: &str, start: &str, line: &[&str]) -> BoardRef {
        let mut board = board(id, 2);
        board.start_fen = start.into();
        board.content_json = with_moves("", &moves(line));
        board
    }

    #[test]
    fn a_line_from_a_set_up_position_is_kept_from_that_position() {
        let mut ws = Workspace::new(1, WorkspaceKind::Analysis, "T".into());
        // The board's PGN of the line names no start; the tab keeps it.
        ws.pgn = "[Event \"BrickChess\"]\n\n1. Rf8 *".into();
        ws.moves = moves(&["Rf8"]);
        ws.start_fen = ROOK_END.into();
        let (start, title, content) = kept_line(&ws);
        assert_eq!(start, ROOK_END);
        assert_eq!(title.as_deref(), Some("1. Rf8"));
        assert_eq!(content, with_moves("", &ws.moves));
    }

    #[test]
    fn a_move_on_the_open_board_is_written_and_a_lock_refuses_it() {
        let mut ws = tab_on("b", vec![stored("b", "", &["e4"])]);
        ws.start_fen = START_FEN.into();
        assert_eq!(line_write(&ws, &moves(&["e4+"])), LineWrite::Keep);
        assert!(matches!(
            line_write(&ws, &moves(&["e4", "e5"])),
            LineWrite::Write(_)
        ));
        ws.boards[0].mutability = "locked".into();
        assert!(matches!(
            line_write(&ws, &moves(&["e4", "e5"])),
            LineWrite::Locked(_)
        ));
    }

    #[test]
    fn a_position_loaded_over_a_board_leaves_the_board_as_stored() {
        let mut ws = tab_on("b", vec![stored("b", "", &["e4", "e5"])]);
        // The board reported another start: an empty line there is not the
        // board's line emptied, and later moves are not the board's.
        ws.start_fen = ROOK_END.into();
        assert!(matches!(line_write(&ws, &[]), LineWrite::Elsewhere(_)));
        assert!(matches!(
            line_write(&ws, &moves(&["Rf8"])),
            LineWrite::Elsewhere(_)
        ));
        // The board's own start, however its FEN is spelled, is its line.
        ws.start_fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -".into();
        assert!(matches!(
            line_write(&ws, &moves(&["e4", "e5", "Nf3"])),
            LineWrite::Write(_)
        ));
    }

    #[test]
    fn a_tab_returns_to_its_own_line_while_a_move_of_it_is_written() {
        let cached = stored("b", "", &["e4"]);
        let line = moves(&["e4", "e5"]);
        assert_eq!(returning_line(&cached, &line, true).moves(), line);
        assert_eq!(
            returning_line(&cached, &line, false).moves(),
            moves(&["e4"])
        );
    }
}
