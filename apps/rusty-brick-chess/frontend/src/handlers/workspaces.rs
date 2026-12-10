//! Workspace and board-strip handlers: tabs, stored boards, sessions, navigation.

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::model::*;
use crate::views::AppState;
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

pub(crate) fn save_workspace(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState {
        active_ws,
        selected_moves,
        selected_pgn,
        tree_ply,
        workspaces,
        ..
    } = s;
    move || {
        let key = active_ws.get_untracked();
        if key == 0 {
            return;
        }
        let ply = tree_ply.get_untracked();
        let pgn = selected_pgn.get_untracked();
        let moves = selected_moves.get_untracked();
        workspaces.update(|list| {
            if let Some(ws) = list.iter_mut().find(|w| w.key == key)
                && ws.kind == "analysis"
            {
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
    let AppState {
        active_ws,
        workspaces,
        ws_seq,
        ..
    } = s;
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
                let key = ws_seq.get_untracked();
                ws_seq.set(key + 1);
                let active = active_ws.get_untracked();
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            key,
                            kind: "analysis".into(),
                            game_id,
                            title: title.clone(),
                            pgn: pgn.clone(),
                            ply: 0,
                            variant: variant.clone(),
                            preview_only,
                            moves: moves.clone(),
                            boards: Vec::new(),
                            active_board: 0,
                            server_id: None,
                            session_id: None,
                        },
                    )
                });
                key
            }
        };
        workspaces.update(|list| {
            if let Some(ws) = list.iter_mut().find(|w| w.key == key) {
                ws.title = title;
                ws.pgn = pgn;
                ws.moves = moves;
                ws.variant = variant;
                ws.preview_only = preview_only;
                ws.ply = 0;
            }
        });
        active_ws.set(key);
    }
}

// Re-read a workspace's boards from the server into the local cache.
pub(crate) fn reload_boards(s: AppState) -> impl Fn(u32, String) + Copy + 'static {
    let AppState {
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s;
    move |key: u32, server_id: String| {
        boards_busy.set(true);
        spawn_local(async move {
            match api::list_boards(&server_id).await {
                Ok(list) => {
                    let refs: Vec<BoardRef> = list.iter().map(to_board_ref).collect();
                    workspaces.update(|all| {
                        if let Some(ws) = all.iter_mut().find(|w| w.key == key) {
                            ws.boards = refs;
                            if ws.active_board >= ws.boards.len() {
                                ws.active_board = 0;
                            }
                        }
                    });
                    boards_msg.set(String::new());
                }
                Err(error) => boards_msg.set(error),
            }
            boards_busy.set(false);
        });
    }
}

// The server workspace behind a local one, created on first use.
thread_local! {
    /// Tabs whose server workspace is being created right now.
    static CREATING: std::cell::RefCell<std::collections::HashSet<u32>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

pub(crate) fn ensure_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let AppState {
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s;
    let reload_boards = crate::handlers::reload_boards(s);
    move |key: u32| {
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
            return;
        };
        if let Some(server_id) = ws.backend().map(str::to_string) {
            reload_boards(key, server_id);
            return;
        }
        // Opening a board twice before the server answers must not create
        // two server workspaces for one tab.
        if !CREATING.with(|keys| keys.borrow_mut().insert(key)) {
            return;
        }
        boards_busy.set(true);
        let title = ws.title.clone();
        let kind = ws.kind.clone();
        spawn_local(async move {
            let created = api::create_workspace(&title, &kind).await;
            CREATING.with(|keys| keys.borrow_mut().remove(&key));
            match created {
                Ok(info) => {
                    let server_id = info.id.clone();
                    workspaces.update(|all| {
                        if let Some(ws) = all.iter_mut().find(|w| w.key == key) {
                            ws.server_id = Some(server_id.clone());
                        }
                    });
                    reload_boards(key, info.id);
                }
                Err(error) => {
                    boards_msg.set(error);
                    boards_busy.set(false);
                }
            }
        });
    }
}

pub(crate) fn select_board(s: AppState) -> impl Fn(usize) + Copy + 'static {
    let AppState {
        active_ws,
        boards_msg,
        goto_seq,
        goto_sig,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        variant_only,
        workspaces,
        ..
    } = s;
    move |index: usize| {
        let key = active_ws.get_untracked();
        workspaces.update(|all| {
            if let Some(ws) = all.iter_mut().find(|w| w.key == key) {
                ws.active_board = index;
            }
        });
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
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
        goto_sig.set(Some((goto_seq.get_untracked() + 1, 0)));
        boards_msg.set(String::new());
    }
}

pub(crate) fn new_board(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState {
        active_ws,
        boards_busy,
        boards_msg,
        fen,
        workspaces,
        ..
    } = s;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
            return;
        };
        let fen = fen.get_untracked();
        let title = format!("{} {}", ws.title, ws.boards.len() + 1);
        let kind = ws.kind.clone();
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_local(async move {
            let Some(server_id) = server_id else {
                boards_msg.set("the workspace has no server side yet".to_string());
                boards_busy.set(false);
                return;
            };
            match api::create_board("workspace", &server_id, &kind, &title, &fen, "").await {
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
    let AppState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
            return;
        };
        let Some(board) = ws.active_board_ref() else {
            boards_msg.set("there is no board to copy".to_string());
            return;
        };
        let id = board.id.clone();
        let server_id = ws.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_local(async move {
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
    let AppState {
        active_ws,
        board_move_target,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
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
        let Some(target) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == target_key)
        else {
            boards_msg.set("that workspace is gone".to_string());
            return;
        };
        let source_server = ws.backend().map(str::to_string);
        let target_title = target.title.clone();
        let target_kind = target.kind.clone();
        let target_server = target.backend().map(str::to_string);
        boards_busy.set(true);
        spawn_local(async move {
            let target_server = match target_server {
                Some(id) => Some(id),
                None => match api::create_workspace(&target_title, &target_kind).await {
                    Ok(info) => {
                        let id = info.id.clone();
                        workspaces.update(|all| {
                            if let Some(ws) = all.iter_mut().find(|w| w.key == target_key) {
                                ws.server_id = Some(id.clone());
                            }
                        });
                        Some(id)
                    }
                    Err(error) => {
                        boards_msg.set(error);
                        boards_busy.set(false);
                        return;
                    }
                },
            };
            let Some(target_server) = target_server else {
                boards_busy.set(false);
                return;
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
    let AppState {
        active_ws,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = s;
    let reload_boards = crate::handlers::reload_boards(s);
    move || {
        let key = active_ws.get_untracked();
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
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
        spawn_local(async move {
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
    let AppState {
        active_ws,
        add_collection,
        analysis,
        ann_ply,
        annotations,
        board_variant,
        editor_variant,
        evals,
        game_detail,
        goto_seq,
        goto_sig,
        lines,
        play_uci,
        report,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        tab,
        tb_result,
        tb_status,
        thinking,
        tree_current,
        tree_ply,
        variant_only,
        vs_engine,
        workspaces,
        ..
    } = s;
    let ensure_workspace = crate::handlers::ensure_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |key: u32| {
        save_workspace();
        let Some(ws) = workspaces
            .get_untracked()
            .into_iter()
            .find(|w| w.key == key)
        else {
            return;
        };
        active_ws.set(key);
        // The strip shows whatever the server holds for this workspace. A blank
        // New tab has nothing on the server until it becomes something.
        if ws.kind != "new" {
            ensure_workspace(key);
        }
        if ws.kind != "analysis" {
            tab.set(match ws.kind.as_str() {
                "new" => Tab::Blank,
                "database" => Tab::Database,
                "openings" => Tab::Openings,
                "puzzles" => Tab::Puzzles,
                "review" => Tab::Review,
                "assistant" => Tab::Assistant,
                "play" => Tab::Play,
                _ => Tab::Analysis,
            });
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
        goto_sig.set(Some((goto_seq.get_untracked() + 1, ws.ply)));
        report.set(None);
        evals.set(Vec::new());
        lines.set(Vec::new());
        analysis.set(None);
        annotations.set(Vec::new());
        shapes.set(Vec::new());
        tree_current.set(String::new());
        ann_ply.set(0);
        vs_engine.set(false);
        play_uci.set(None);
        thinking.set(false);
        tb_result.set(None);
        tb_status.set(String::new());
        add_collection.set(0);
        game_detail.set(None);
        if let Some(id) = ws.game_id {
            load_game_extras(s, id);
        } else {
            s.game_load.cancel();
        }
        tab.set(Tab::Analysis);
    }
}

pub(crate) fn close_workspace(s: AppState) -> impl Fn(u32) + Copy + 'static {
    let AppState {
        active_ws,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        tree_ply,
        workspaces,
        ..
    } = s;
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
    let AppState {
        active_ws,
        analysis,
        annotations,
        board_variant,
        boards_msg,
        editor_variant,
        evals,
        game_detail,
        goto_seq,
        goto_sig,
        lines,
        play_uci,
        report,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        tab,
        tb_result,
        tb_status,
        thinking,
        tree_current,
        tree_ply,
        variant_only,
        vs_engine,
        workspaces,
        ws_seq,
        ..
    } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    move |title: String, pgn: String, moves: Vec<String>, variant: String, ply: usize| {
        save_workspace();
        let key = ws_seq.get_untracked();
        ws_seq.set(key + 1);
        let active = active_ws.get_untracked();
        workspaces.update(|list| {
            place_tab(
                list,
                active,
                Workspace {
                    key,
                    kind: "analysis".into(),
                    game_id: None,
                    title: title.clone(),
                    pgn: pgn.clone(),
                    ply,
                    variant: variant.clone(),
                    preview_only: false,
                    moves: moves.clone(),
                    boards: Vec::new(),
                    active_board: 0,
                    server_id: None,
                    session_id: None,
                },
            )
        });
        // Create the server side straight away. Without it the strip's board
        // actions can only refuse ("the workspace has no server side yet"),
        // which left a fresh tab unable to store a board at all.
        let server_title = title.clone();
        let boards_msg_for_create = boards_msg;
        spawn_local(async move {
            match api::create_workspace(&server_title, "analysis").await {
                Ok(created) => {
                    workspaces.update(|list| {
                        if let Some(ws) = list.iter_mut().find(|ws| ws.key == key) {
                            ws.server_id = Some(created.id);
                        }
                    });
                }
                Err(error) => boards_msg_for_create.set(error),
            }
        });
        active_ws.set(key);
        selected_pgn.set(pgn);
        selected_title.set(title);
        selected_game_id.set(None);
        selected_moves.set(moves);
        game_detail.set(None);
        editor_variant.set(variant.clone());
        board_variant.set(variant);
        variant_only.set(false);
        tree_ply.set(ply);
        goto_sig.set(Some((goto_seq.get_untracked() + 1, ply)));
        report.set(None);
        evals.set(Vec::new());
        lines.set(Vec::new());
        analysis.set(None);
        annotations.set(Vec::new());
        shapes.set(Vec::new());
        tree_current.set(String::new());
        vs_engine.set(false);
        play_uci.set(None);
        thinking.set(false);
        tb_result.set(None);
        tb_status.set(String::new());
        tab.set(Tab::Analysis);
    }
}

pub(crate) fn new_workspace(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState { language, .. } = s;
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
    let _ = s;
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
    let AppState {
        active_ws,
        language,
        tab,
        workspaces,
        ws_seq,
        ..
    } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    move |session_id: String| {
        save_workspace();
        let existing = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| {
                    w.kind == "assistant" && w.session_id.as_deref() == Some(session_id.as_str())
                })
                .map(|w| w.key)
        });
        let key = match existing {
            Some(key) => key,
            None => {
                let key = ws_seq.get_untracked();
                ws_seq.set(key + 1);
                let active = active_ws.get_untracked();
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            key,
                            kind: "assistant".into(),
                            game_id: None,
                            title: i18n::t(&language.get_untracked(), "nav.assistant").to_string(),
                            pgn: String::new(),
                            ply: 0,
                            variant: "standard".into(),
                            preview_only: false,
                            moves: Vec::new(),
                            boards: Vec::new(),
                            active_board: 0,
                            server_id: None,
                            session_id: Some(session_id.clone()),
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

pub(crate) fn open_page_tab(s: AppState) -> impl Fn(String) + Copy + 'static {
    let AppState {
        active_ws,
        language,
        tab,
        workspaces,
        ws_seq,
        ..
    } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    move |kind: String| {
        save_workspace();
        let existing =
            workspaces.with_untracked(|list| list.iter().find(|w| w.kind == kind).map(|w| w.key));
        let active = active_ws.get_untracked();
        let key = match existing {
            Some(key) => {
                // The page already has a tab: go there, and drop the blank tab
                // that asked for it.
                workspaces.update(|list| list.retain(|w| !(w.key == active && w.kind == "new")));
                key
            }
            None => {
                let key = ws_seq.get_untracked();
                ws_seq.set(key + 1);
                let title = match kind.as_str() {
                    "database" => i18n::t(&language.get(), "db.database"),
                    "openings" => i18n::t(&language.get(), "nav.openings"),
                    "puzzles" => i18n::t(&language.get(), "nav.puzzles"),
                    _ => i18n::t(&language.get(), "nav.analysis"),
                };
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            key,
                            kind: kind.clone(),
                            game_id: None,
                            title: title.into(),
                            pgn: String::new(),
                            ply: 0,
                            variant: "standard".into(),
                            preview_only: false,
                            moves: Vec::new(),
                            boards: Vec::new(),
                            active_board: 0,
                            server_id: None,
                            session_id: None,
                        },
                    )
                });
                key
            }
        };
        active_ws.set(key);
        tab.set(match kind.as_str() {
            "database" => Tab::Database,
            "openings" => Tab::Openings,
            "puzzles" => Tab::Puzzles,
            _ => Tab::Analysis,
        });
    }
}

/// Open a Library game in a review tab of its own. A game already under review
/// goes to its tab; a blank New tab becomes the review.
pub(crate) fn open_review(s: AppState) -> impl Fn((i64, String)) + Copy + 'static {
    let AppState {
        active_ws,
        tab,
        workspaces,
        ws_seq,
        ..
    } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    move |(game, title): (i64, String)| {
        save_workspace();
        let active = active_ws.get_untracked();
        let existing = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| w.kind == "review" && w.game_id == Some(game))
                .map(|w| w.key)
        });
        let key = match existing {
            Some(key) => {
                workspaces.update(|list| list.retain(|w| !(w.key == active && w.kind == "new")));
                key
            }
            None => {
                let key = ws_seq.get_untracked();
                ws_seq.set(key + 1);
                workspaces.update(|list| {
                    place_tab(
                        list,
                        active,
                        Workspace {
                            key,
                            kind: "review".into(),
                            game_id: Some(game),
                            title,
                            pgn: String::new(),
                            ply: 0,
                            variant: "standard".into(),
                            preview_only: false,
                            moves: Vec::new(),
                            boards: Vec::new(),
                            active_board: 0,
                            server_id: None,
                            session_id: None,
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
    let AppState { workspaces, .. } = s;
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
    let AppState {
        active_ws,
        rename_text,
        renaming_ws,
        selected_title,
        workspaces,
        ..
    } = s;
    move || {
        let Some(key) = renaming_ws.get_untracked() else {
            return;
        };
        let text = rename_text.get_untracked().trim().to_owned();
        if !text.is_empty() {
            workspaces.update(|list| {
                if let Some(ws) = list.iter_mut().find(|w| w.key == key) {
                    ws.title = text.clone();
                }
            });
            if active_ws.get_untracked() == key
                && workspaces
                    .with_untracked(|list| {
                        list.iter().find(|w| w.key == key).map(|w| w.kind.clone())
                    })
                    .as_deref()
                    == Some("analysis")
            {
                selected_title.set(text);
            }
        }
        renaming_ws.set(None);
    }
}

pub(crate) fn switch_tab(s: AppState) -> impl Fn(Tab) + Copy + 'static {
    let AppState {
        active_ws,
        goto_seq,
        goto_sig,
        tab,
        tree_ply,
        workspaces,
        ..
    } = s;
    let activate_workspace = crate::handlers::activate_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |next: Tab| {
        if tab.get_untracked() == Tab::Analysis && next != Tab::Analysis {
            save_workspace();
        }
        let kind = match next {
            Tab::Database => "database",
            Tab::Openings => "openings",
            Tab::Puzzles => "puzzles",
            Tab::Analysis => "",
            _ => "",
        };
        if !kind.is_empty() {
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
                let kind = list
                    .iter()
                    .find(|w| w.key == active)
                    .map(|w| w.kind.as_str());
                if matches!(kind, Some("new" | "review")) {
                    None
                } else {
                    list.iter()
                        .rev()
                        .find(|w| w.kind == "review")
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
                    .map(|w| w.kind.clone())
            });
            if active_kind.as_deref() != Some("analysis")
                && let Some(key) = workspaces.with_untracked(|list| {
                    list.iter()
                        .rev()
                        .find(|w| w.kind == "analysis")
                        .map(|w| w.key)
                })
            {
                activate_workspace(key);
                return;
            }
            if tree_ply.get_untracked() > 0 {
                goto_sig.set(Some((
                    goto_seq.get_untracked() + 1,
                    tree_ply.get_untracked(),
                )));
            }
        }
        tab.set(next);
    }
}

pub(crate) fn open_game_at(s: AppState) -> impl Fn((api::GameSummary, usize)) + Copy + 'static {
    let AppState {
        add_collection,
        analysis,
        ann_ply,
        annotations,
        board_variant,
        editor_variant,
        evals,
        game_detail,
        goto_seq,
        goto_sig,
        language,
        lines,
        play_uci,
        report,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        status,
        tab,
        tb_result,
        tb_status,
        thinking,
        tree_current,
        tree_ply,
        variant_only,
        vs_engine,
        ..
    } = s;
    let remember_workspace = crate::handlers::remember_workspace(s);
    let save_workspace = crate::handlers::save_workspace(s);
    move |(g, ply): (api::GameSummary, usize)| {
        save_workspace();
        let sans: Vec<String> = g.moves.split_whitespace().map(str::to_owned).collect();
        let preview_only = g
            .variant
            .as_deref()
            .map(|v| {
                !matches!(
                    v,
                    "standard"
                        | "chess960"
                        | "atomic"
                        | "antichess"
                        | "kingofthehill"
                        | "3check"
                        | "crazyhouse"
                        | "racingkings"
                        | "horde"
                )
            })
            .unwrap_or(false);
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
        selected_title.set(
            if let Some(v) = g.variant.as_deref().filter(|v| *v != "standard") {
                format!("{} vs {} · {} · {}", g.white, g.black, g.result, v)
            } else {
                format!("{} vs {} · {}", g.white, g.black, g.result)
            },
        );
        remember_workspace(
            Some(g.id),
            selected_title.get_untracked(),
            selected_pgn.get_untracked(),
            sans.clone(),
            variant_name.clone(),
            preview_only,
        );
        let ply = if preview_only { 0 } else { ply.min(sans.len()) };
        report.set(None);
        evals.set(Vec::new());
        lines.set(Vec::new());
        analysis.set(None);
        tree_current.set(String::new());
        tree_ply.set(ply);
        ann_ply.set(ply as i64);
        shapes.set(Vec::new());
        vs_engine.set(false);
        play_uci.set(None);
        thinking.set(false);
        tb_result.set(None);
        tb_status.set(String::new());
        goto_sig.set(Some((goto_seq.get_untracked() + 1, ply)));
        add_collection.set(0);
        annotations.set(Vec::new());
        game_detail.set(None);
        load_game_extras(s, g.id);
        tab.set(Tab::Analysis);
    }
}

pub(crate) fn open_game(s: AppState) -> impl Fn(api::GameSummary) + Copy + 'static {
    let _ = s;
    let open_game_at = crate::handlers::open_game_at(s);
    move |game| open_game_at((game, 0))
}

/// A new tab takes the place of the blank New tab the user is on (En Croissant's
/// rule); otherwise it goes at the end.
pub(crate) fn place_tab(list: &mut Vec<Workspace>, active: u32, ws: Workspace) {
    match list.iter().position(|w| w.key == active && w.kind == "new") {
        Some(index) => list[index] = ws,
        None => list.push(ws),
    }
}

/// Whether closing this tab would lose moves: an analysis tab whose moves are
/// not a Library game.
pub(crate) fn has_unsaved_moves(ws: &Workspace) -> bool {
    ws.kind == "analysis" && ws.game_id.is_none() && !ws.moves.is_empty()
}

/// A blank tab showing the New tab page. Reuses the blank tab if there is one.
pub(crate) fn new_blank_tab(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState {
        active_ws,
        language,
        tab,
        workspaces,
        ws_seq,
        ..
    } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    move || {
        save_workspace();
        let key = match workspaces
            .with_untracked(|list| list.iter().find(|w| w.kind == "new").map(|w| w.key))
        {
            Some(key) => key,
            None => {
                let key = ws_seq.get_untracked();
                ws_seq.set(key + 1);
                workspaces.update(|list| {
                    list.push(Workspace {
                        key,
                        kind: "new".into(),
                        game_id: None,
                        title: i18n::t(&language.get_untracked(), "ws.new_tab").into(),
                        pgn: String::new(),
                        ply: 0,
                        variant: "standard".into(),
                        preview_only: false,
                        moves: Vec::new(),
                        boards: Vec::new(),
                        active_board: 0,
                        server_id: None,
                        session_id: None,
                    })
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
    let AppState { workspaces, .. } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    let create_analysis_workspace = crate::handlers::create_analysis_workspace(s);
    move |key: u32| {
        save_workspace();
        let Some(ws) =
            workspaces.with_untracked(|list| list.iter().find(|w| w.key == key).cloned())
        else {
            return;
        };
        if ws.kind != "analysis" {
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
    let AppState { workspaces, .. } = s;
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
    let AppState {
        active_ws,
        workspaces,
        ..
    } = s;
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
    let AppState { workspaces, .. } = s;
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
    let AppState {
        confirm_close,
        workspaces,
        ..
    } = s;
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
    let AppState { workspaces, .. } = s;
    let save_workspace = crate::handlers::save_workspace(s);
    let activate_workspace = crate::handlers::activate_workspace(s);
    move |key: u32| {
        save_workspace();
        workspaces.update(|list| list.retain(|w| w.key == key || has_unsaved_moves(w)));
        activate_workspace(key);
    }
}

/// Answers the unsaved-moves prompt: "save" keeps the moves in the Library first.
pub(crate) fn resolve_close(s: AppState) -> impl Fn(&'static str) + Copy + 'static {
    let AppState {
        confirm_close,
        status,
        workspaces,
        ..
    } = s;
    let close_workspace = crate::handlers::close_workspace(s);
    move |choice: &'static str| {
        let Some(key) = confirm_close.get_untracked() else {
            return;
        };
        confirm_close.set(None);
        match choice {
            "discard" => close_workspace(key),
            "save" => {
                let pgn = workspaces.with_untracked(|list| {
                    list.iter().find(|w| w.key == key).map(|w| w.pgn.clone())
                });
                let Some(pgn) = pgn else { return };
                spawn_local(async move {
                    match api::import_pgn_ids(&pgn).await {
                        Ok(_) => close_workspace(key),
                        Err(error) => status.set(error),
                    }
                });
            }
            _ => {}
        }
    }
}

/// The open game's annotations, details and evals. Opening another game
/// before these arrive makes them stale, so game A's data never lands on B.
pub(crate) fn load_game_extras(s: AppState, id: i64) {
    let ticket = s.game_load.ticket();
    let AppState {
        annotations,
        game_detail,
        evals,
        ..
    } = s;
    spawn_local(async move {
        let found = api::annotations(id).await;
        if !ticket.current() {
            return;
        }
        if let Ok(a) = found {
            annotations.set(a);
        }
        let detail = api::get_game(id).await;
        if !ticket.current() {
            return;
        }
        if let Ok(d) = detail {
            game_detail.set(Some(d));
        }
        let found = api::evals(id, None).await;
        if ticket.current()
            && let Ok(e) = found
        {
            evals.set(e);
        }
    });
}
