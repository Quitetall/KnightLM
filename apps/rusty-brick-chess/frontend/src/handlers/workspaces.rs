//! Workspace and board-strip handlers: tabs, stored boards, sessions, navigation.

use crate::latest::spawn_detached;
use leptos::prelude::*;

use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::EditorState;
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
fn to_board_ref(info: &api::BoardInfo) -> BoardRef {
    BoardRef {
        id: info.id.clone(),
        title: info.title.clone(),
        kind: info.kind.clone(),
        start_fen: info.start_fen.clone(),
        content_json: info.content_json.clone(),
        revision: info.revision,
        mutability: info.mutability.clone(),
        lifecycle: info.lifecycle.clone(),
    }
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
) -> impl Fn(Option<i64>, String, String, Vec<String>, String, bool) + Copy + 'static {
    let ShellState {
        active_ws,
        workspaces,
        ..
    } = s.shell;
    move |game_id: Option<i64>,
          title: String,
          pgn: String,
          moves: Vec<String>,
          variant: String,
          preview_only: bool| {
        let existing = workspaces.with_untracked(|list| {
            game_id.and_then(|id| list.iter().find(|w| w.game_id == Some(id)).map(|w| w.key))
        });
        let key = match existing {
            Some(key) => key,
            None => {
                let key = next_ws_key(s);
                let active = active_ws.get_untracked();
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            game_id,
                            pgn: pgn.clone(),
                            variant: variant.clone(),
                            preview_only,
                            moves: moves.clone(),
                            ..Workspace::new(key, WorkspaceKind::Analysis, title.clone())
                        },
                    )
                });
                key
            }
        };
        update_workspace(workspaces, key, |ws| {
            ws.title = title;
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
                    update_workspace(workspaces, key, |ws| {
                        ws.boards = refs;
                        if ws.active_board >= ws.boards.len() {
                            ws.active_board = 0;
                        }
                    });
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
        update_workspace(workspaces, key, |ws| ws.server_id = Some(id.clone()));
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

pub(crate) fn select_board(s: AppState) -> impl Fn(usize) + Copy + 'static {
    let AnalysisState {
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
        workspaces,
        ..
    } = s.shell;
    move |index: usize| {
        let key = active_ws.get_untracked();
        update_workspace(workspaces, key, |ws| ws.active_board = index);
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let Some(board) = ws.boards.get(index).cloned() else {
            return;
        };
        // Opening a board loads its own line, not the workspace's.
        let moves = board.moves();
        let pgn = line_pgn(board.start(), &moves, &ws.variant);
        selected_pgn.set(pgn);
        selected_title.set(board.title.clone());
        selected_game_id.set(None);
        selected_moves.set(moves);
        variant_only.set(board.kind == "puzzle");
        tree_ply.set(0);
        goto_sig.set(Some(0));
        boards_msg.set(String::new());
    }
}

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
        let Some(ws) = find_workspace(workspaces, key) else {
            return;
        };
        let fen = fen.get_untracked();
        let title = format!("{} {}", ws.title, ws.boards.len() + 1);
        let kind = ws.kind;
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_detached(async move {
            let Some(server_id) = server_id else {
                boards_msg.set("the workspace has no server side yet".to_string());
                boards_busy.set(false);
                return;
            };
            match api::create_board("workspace", &server_id, kind.as_str(), &title, &fen, "").await
            {
                Ok(_) => reload_boards(key, server_id),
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
        let Some(board) = ws.active_board_ref() else {
            boards_msg.set("there is no board to copy".to_string());
            return;
        };
        let id = board.id.clone();
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_detached(async move {
            match api::copy_board(&id, Some("copy")).await {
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
        let Some(board) = ws.active_board_ref() else {
            boards_msg.set("there is no open board".to_string());
            return;
        };
        let board_id = board.id.clone();
        let revision = board.revision;
        let Ok(target_key) = board_move_target.get_untracked().parse::<u32>() else {
            boards_msg.set("choose a workspace to move the board to".to_string());
            return;
        };
        if target_key == key {
            boards_msg.set("the board is already in this workspace".to_string());
            return;
        }
        if find_workspace(workspaces, target_key).is_none() {
            boards_msg.set("that workspace is gone".to_string());
            return;
        }
        let Some(pending) = server_workspace(workspaces, target_key) else {
            boards_msg.set("that workspace is still being set up; try again".to_string());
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
        let Some(board) = ws.active_board_ref() else {
            boards_msg.set("there is no open board".to_string());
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
        selected_pgn.set(ws.pgn.clone());
        selected_title.set(ws.title.clone());
        selected_game_id.set(ws.game_id);
        selected_moves.set(ws.moves.clone());
        board_variant.set(ws.variant.clone());
        editor_variant.set(ws.variant.clone());
        variant_only.set(ws.preview_only);
        tree_ply.set(ws.ply);
        goto_sig.set(Some(ws.ply));
        reset_analysis_view(s);
        if let Some(id) = ws.game_id {
            load_game_extras(s, id);
        }
        tab.set(Tab::Analysis);
    }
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
        workspaces.update(|list| {
            place_tab(
                list,
                active,
                Workspace {
                    pgn: pgn.clone(),
                    ply,
                    variant: variant.clone(),
                    moves: moves.clone(),
                    ..Workspace::new(key, WorkspaceKind::Analysis, title.clone())
                },
            )
        });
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
) -> impl Fn((api::BoardInfo, Vec<String>, usize)) + Copy + 'static {
    let create_analysis_workspace = crate::handlers::create_analysis_workspace(s);
    move |(board, moves, ply): (api::BoardInfo, Vec<String>, usize)| {
        let pgn = crate::board::pgn_for(&board, &moves);
        let ply = ply.min(moves.len());
        create_analysis_workspace(board.title, pgn, moves, board.variant, ply);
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
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            session_id: Some(session_id.clone()),
                            ..Workspace::new(
                                key,
                                WorkspaceKind::Assistant,
                                i18n::t(&language.get_untracked(), "nav.assistant").to_string(),
                            )
                        },
                    )
                });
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
    let save_workspace = crate::handlers::save_workspace(s);
    move |(game, title): (i64, String)| {
        save_workspace();
        let active = active_ws.get_untracked();
        let existing = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| w.kind == WorkspaceKind::Review && w.game_id == Some(game))
                .map(|w| w.key)
        });
        let key = match existing {
            Some(key) => {
                workspaces.update(|list| {
                    list.retain(|w| !(w.key == active && w.kind == WorkspaceKind::New))
                });
                key
            }
            None => {
                let key = next_ws_key(s);
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            game_id: Some(game),
                            ..Workspace::new(key, WorkspaceKind::Review, title)
                        },
                    )
                });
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

pub(crate) fn open_game_at(s: AppState) -> impl Fn((api::GameSummary, usize)) + Copy + 'static {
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
    move |(g, ply): (api::GameSummary, usize)| {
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
            Some(g.id),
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

pub(crate) fn open_game(s: AppState) -> impl Fn(api::GameSummary) + Copy + 'static {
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

/// Whether closing this tab would lose moves: an analysis tab whose moves are
/// not a Library game.
pub(crate) fn has_unsaved_moves(ws: &Workspace) -> bool {
    ws.kind == WorkspaceKind::Analysis && ws.game_id.is_none() && !ws.moves.is_empty()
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
            ws.pgn,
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
        workspaces.update(|list| list.retain(|w| w.key == key || has_unsaved_moves(w)));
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
