//! Play handlers: the assistant chat, engine replies, practice, sparring and engine matches.

use crate::latest::spawn_detached;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;

use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::ClockState;
use crate::views::DockState;
use crate::views::PracticeState;
use crate::views::SettingsState;
use crate::views::ShellState;
use crate::{api, i18n};
use leptos::ev::MouseEvent;

pub(crate) fn apply_ai_action(s: AppState) -> impl Fn(serde_json::Value) + Copy + 'static {
    let AnalysisState { play_uci, .. } = s.analysis;
    let DockState { ai_shapes, .. } = s.dock;
    move |action: serde_json::Value| match action.get("kind").and_then(|v| v.as_str()) {
        Some("arrow") => {
            let from = action
                .get("from")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let to = action
                .get("to")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let color = action
                .get("color")
                .and_then(|v| v.as_str())
                .unwrap_or("green");
            if !from.is_empty() && !to.is_empty() {
                ai_shapes.update(|list| {
                    list.retain(|shape| {
                        !matches!(shape, brick_chess::Shape::Arrow { from: f, to: t, .. } if f == from && t == to)
                    });
                    list.push(brick_chess::Shape::Arrow {
                        from: from.to_owned(),
                        to: to.to_owned(),
                        color: color.to_owned(),
                    });
                });
            }
        }
        Some("circle") => {
            let square = action
                .get("square")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let color = action
                .get("color")
                .and_then(|v| v.as_str())
                .unwrap_or("green");
            if !square.is_empty() {
                ai_shapes.update(|list| {
                    list.retain(|shape| {
                        !matches!(shape, brick_chess::Shape::Circle { square: s, .. } if s == square)
                    });
                    list.push(brick_chess::Shape::Circle {
                        square: square.to_owned(),
                        color: color.to_owned(),
                    });
                });
            }
        }
        Some("clear") => ai_shapes.set(Vec::new()),
        Some("move") => {
            if let Some(uci) = action.get("uci").and_then(|v| v.as_str()) {
                play_uci.set(Some(uci.to_owned()));
            }
        }
        _ => {}
    }
}

pub(crate) fn send_chat(s: AppState) -> impl Fn() + Copy + 'static {
    let AnalysisState {
        analysis_position, ..
    } = s.analysis;
    let ShellState { tab, .. } = s.shell;
    let DockState {
        chat_messages,
        chat_reply,
        chat_text,
        chat_tools,
        ..
    } = s.dock;
    let apply_ai_action = crate::handlers::apply_ai_action(s);
    move || {
        let message = chat_text.get_untracked();
        if message.trim().is_empty() {
            return;
        }
        let position = analysis_position.get_untracked();
        let ticket = chat_reply.ticket();
        chat_messages.update(|list| list.push(("user".into(), message.clone())));
        chat_text.set(String::new());
        spawn_detached(async move {
            let result = api::chat(&position.fen, &message).await;
            if tab.get_untracked() != Tab::Analysis
                || analysis_position.get_untracked() != position
                || !ticket.current()
            {
                return;
            }
            match result {
                Ok(reply) => {
                    chat_messages
                        .update(|list| list.push(("assistant".into(), reply.reply.clone())));
                    chat_tools.set(reply.tools.clone());
                    for action in reply.actions {
                        apply_ai_action(action);
                    }
                }
                Err(error) => {
                    chat_messages.update(|list| list.push(("error".into(), error)));
                }
            }
        });
    }
}

pub(crate) fn cancel_engine_reply(s: AppState) -> impl Fn() + Copy + 'static {
    let AnalysisState {
        engine_reply,
        thinking,
        ..
    } = s.analysis;
    move || {
        engine_reply.cancel();
        thinking.set(false);
    }
}

pub(crate) fn ask_engine(s: AppState) -> impl Fn(String) + Copy + 'static {
    let AnalysisState {
        board_variant,
        engine_reply,
        fen,
        play_as,
        play_uci,
        selected_game_id,
        thinking,
        vs_engine,
        ..
    } = s.analysis;
    let ShellState {
        active_ws,
        status,
        tab,
        ..
    } = s.shell;
    let SettingsState { settings_depth, .. } = s.settings;
    move |position: String| {
        let ticket = engine_reply.ticket();
        thinking.set(true);
        let depth = settings_depth.get_untracked();
        let workspace = active_ws.get_untracked();
        let game = selected_game_id.get_untracked();
        let variant = board_variant.get_untracked();
        let side = play_as.get_untracked();
        spawn_detached(async move {
            let reply = api::analyze(&position, depth, &variant).await;
            if !ticket.current() {
                return;
            }
            thinking.set(false);
            if !vs_engine.get_untracked()
                || tab.get_untracked() != Tab::Analysis
                || active_ws.get_untracked() != workspace
                || selected_game_id.get_untracked() != game
                || fen.get_untracked() != position
                || board_variant.get_untracked() != variant
                || play_as.get_untracked() != side
            {
                return;
            }
            match reply {
                Ok(a) => {
                    play_uci.set(Some(a.best_move));
                }
                Err(error) => status.set(error),
            }
        });
    }
}

/// A move played on the board, waiting to be stored in its game's tree.
struct Recorded {
    game: i64,
    san: String,
    clock: Option<String>,
}

thread_local! {
    /// Moves not stored yet, oldest first, and whether a task is storing them.
    /// The player's and the engine's moves share it: each must hang off the
    /// node the move before it created.
    static RECORDING: std::cell::RefCell<(bool, std::collections::VecDeque<Recorded>)> =
        const { std::cell::RefCell::new((false, std::collections::VecDeque::new())) };
}

pub(crate) fn record_played_move(s: AppState) -> impl Fn(&str, bool) + Copy + 'static {
    let AnalysisState {
        edit_moves_for,
        game_detail,
        selected_game_id,
        selected_moves,
        tree_current,
        ..
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let ClockState {
        clock,
        record_moves,
        ..
    } = s.clock;
    move |san: &str, now_black: bool| {
        let Some(game) = selected_game_id.get_untracked() else {
            return;
        };
        if !record_moves.get_untracked() {
            return;
        }
        let clock = clock.get_untracked().map(|(white, black)| {
            let mover_clock = if now_black { white } else { black };
            clock_pgn(mover_clock)
        });
        let start = RECORDING.with(|recording| {
            let mut recording = recording.borrow_mut();
            recording.1.push_back(Recorded {
                game,
                san: san.to_owned(),
                clock,
            });
            !std::mem::replace(&mut recording.0, true)
        });
        if !start {
            return;
        }
        spawn_detached(async move {
            while let Some(next) = RECORDING.with(|recording| recording.borrow_mut().1.pop_front())
            {
                // Moves of a game you have since left stay unrecorded.
                if selected_game_id.get_untracked() != Some(next.game) {
                    continue;
                }
                // The answer for the move before this one put the cursor on its node.
                let parent = tree_current.get_untracked();
                match api::add_tree_move(next.game, &parent, &next.san, next.clock.as_deref()).await
                {
                    Ok((detail, path)) => {
                        if selected_game_id.get_untracked() != Some(next.game) {
                            continue;
                        }
                        selected_moves.set(detail.sans());
                        game_detail.set(Some(detail));
                        if tree_current.get_untracked() == parent {
                            tree_current.set(path);
                        }
                        // The box's text lacks this move: saving it would erase it.
                        edit_moves_for.set(None);
                    }
                    Err(e) => {
                        status.set(e);
                        // The moves after it were played after this one.
                        RECORDING.with(|recording| recording.borrow_mut().1.clear());
                    }
                }
            }
            RECORDING.with(|recording| recording.borrow_mut().0 = false);
        });
    }
}

/// Adds the increment to the side that just moved: White when Black is now to
/// move. An imported time control can be any number, so the sum saturates.
fn add_increment(clock: &mut Option<(i64, i64)>, inc: i64, now_black: bool) {
    if let Some((white, black)) = clock
        && inc > 0
    {
        let mover = if now_black { white } else { black };
        *mover = mover.saturating_add(inc);
    }
}

/// Whether the engine, playing against `play_as`, is to move at `fen`.
fn engine_to_move(fen: &str, play_as: &str) -> bool {
    white_to_move(fen) != (play_as == "white")
}

pub(crate) fn on_board_move(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let AnalysisState {
        play_as, vs_engine, ..
    } = s.analysis;
    let ClockState {
        clock,
        clock_active,
        clock_epoch,
        clock_inc,
        ..
    } = s.clock;
    let ask_engine = crate::handlers::ask_engine(s);
    let record_played_move = crate::handlers::record_played_move(s);
    move |(_uci, san, fen_after): (String, String, String)| {
        let now_black = !white_to_move(&fen_after);
        if clock.get_untracked().is_some() {
            let inc = clock_inc.get_untracked();
            clock.update(|c| add_increment(c, inc, now_black));
            if !clock_active.get_untracked() {
                clock_epoch.update(|e| *e += 1);
                clock_active.set(true);
            }
        }
        record_played_move(&san, now_black);
        if vs_engine.get_untracked() && engine_to_move(&fen_after, &play_as.get_untracked()) {
            ask_engine(fen_after);
        }
    }
}

pub(crate) fn on_engine_play(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let AnalysisState { play_uci, .. } = s.analysis;
    let ClockState {
        clock, clock_inc, ..
    } = s.clock;
    let record_played_move = crate::handlers::record_played_move(s);
    move |(uci, san, fen_after): (String, String, String)| {
        if !play_uci.with_untracked(|pending| pending.as_deref() == Some(uci.as_str())) {
            return;
        }
        play_uci.set(None);
        let inc = clock_inc.get_untracked();
        let now_black = !white_to_move(&fen_after);
        record_played_move(&san, now_black);
        if inc > 0 && clock.get_untracked().is_some() {
            clock.update(|c| add_increment(c, inc, now_black));
        }
    }
}

pub(crate) fn toggle_vs_engine(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AnalysisState {
        fen,
        play_as,
        vs_engine,
        ..
    } = s.analysis;
    let ask_engine = crate::handlers::ask_engine(s);
    let cancel_engine_reply = crate::handlers::cancel_engine_reply(s);
    move |ev: leptos::ev::Event| {
        let on = event_target_checked(&ev);
        cancel_engine_reply();
        vs_engine.set(on);
        let position = fen.get_untracked();
        if on && engine_to_move(&position, &play_as.get_untracked()) {
            ask_engine(position);
        }
    }
}

pub(crate) fn choose_side(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AnalysisState {
        fen,
        play_as,
        vs_engine,
        ..
    } = s.analysis;
    let ask_engine = crate::handlers::ask_engine(s);
    let cancel_engine_reply = crate::handlers::cancel_engine_reply(s);
    move |ev: leptos::ev::Event| {
        let side = event_target_value(&ev);
        cancel_engine_reply();
        play_as.set(side.clone());
        let position = fen.get_untracked();
        if vs_engine.get_untracked() && engine_to_move(&position, &side) {
            ask_engine(position);
        }
    }
}

fn normalize_san(san: &str) -> String {
    san.chars()
        .filter(|c| !matches!(c, '+' | '#' | '!' | '?'))
        .collect::<String>()
        .to_lowercase()
}

/// Guessing `game`'s moves starts again from its first move.
pub(crate) fn reset_guess(s: AppState, game: &api::GameDetail) {
    s.practice.practice_step.set(0);
    s.practice.practice_hits.set(0);
    s.practice.practice_misses.set(0);
    s.practice
        .practice_pgn
        .set(line_pgn(&game.fen, &[], game.variant_name()));
    s.practice.practice_goto.set(Some(0));
}

pub(crate) fn start_guess(s: AppState) -> impl Fn(i64) + Copy + 'static {
    let PracticeState {
        practice_feedback,
        practice_game,
        practice_sans,
        ..
    } = s.practice;
    let SettingsState { language, .. } = s.settings;
    // Only the game asked for last is shown, whichever answer comes first.
    let load = crate::latest::Latest::new();
    move |id: i64| {
        if id <= 0 {
            load.cancel();
            practice_feedback.set(i18n::t(&language.get(), "practice.choose_game_first").into());
            return;
        }
        let ticket = load.ticket();
        spawn_detached(async move {
            let answer = api::get_game(id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(detail) => {
                    if detail.moves.trim().is_empty() {
                        practice_feedback.set(i18n::t(&language.get(), "practice.no_moves").into());
                        return;
                    }
                    let sans = detail.sans();
                    practice_feedback.set(i18n::tf(
                        &language.get(),
                        "status.d40",
                        &[("n", sans.len().to_string())],
                    ));
                    practice_sans.set(sans);
                    reset_guess(s, &detail);
                    practice_game.set(Some(detail));
                }
                Err(e) => practice_feedback.set(e),
            }
        });
    }
}

pub(crate) fn on_practice_move(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let PracticeState {
        practice_feedback,
        practice_goto,
        practice_hits,
        practice_misses,
        practice_sans,
        practice_step,
        ..
    } = s.practice;
    let SettingsState { language, .. } = s.settings;
    move |(_uci, san, _fen): (String, String, String)| {
        let sans = practice_sans.get_untracked();
        let step = practice_step.get_untracked();
        if step >= sans.len() {
            return;
        }
        if normalize_san(&san) == normalize_san(&sans[step]) {
            let hits = practice_hits.get_untracked() + 1;
            practice_hits.set(hits);
            practice_step.set(step + 1);
            if step + 1 >= sans.len() {
                practice_feedback.set(i18n::tf(
                    &language.get(),
                    "status.d27",
                    &[
                        ("hits", hits.to_string()),
                        ("total", sans.len().to_string()),
                    ],
                ));
            } else {
                practice_feedback.set(i18n::tf(
                    &language.get(),
                    "status.d28",
                    &[("remaining", (sans.len() - step - 1).to_string())],
                ));
            }
        } else {
            practice_misses.update(|m| *m += 1);
            practice_feedback.set(i18n::tf(
                &language.get(),
                "status.d41",
                &[("mv", sans[step].clone())],
            ));
            practice_goto.set(Some(step));
        }
    }
}

pub(crate) fn advance_spar(s: AppState) -> impl Fn(String) + Copy + 'static {
    let PracticeState {
        spar_epoch,
        spar_finished,
        spar_play,
        spar_player,
        spar_status,
        spar_thinking,
        ..
    } = s.practice;
    let SettingsState {
        language,
        settings_depth,
        ..
    } = s.settings;
    move |position: String| {
        let board = match brick_chess::Widget::from_fen(&position) {
            Ok(board) => board,
            Err(error) => {
                spar_thinking.set(false);
                spar_status.set(error.to_string());
                return;
            }
        };
        if let Some(reason) = board.current().facts().terminal_reason {
            spar_finished.set(true);
            spar_thinking.set(false);
            spar_status.set(i18n::tf(
                &language.get_untracked(),
                "practice.finished",
                &[("reason", reason)],
            ));
            return;
        }
        if white_to_move(&position) == (spar_player.get_untracked() != "black") {
            spar_thinking.set(false);
            spar_status.set(i18n::t(&language.get_untracked(), "play.your_turn").into());
            return;
        }

        spar_thinking.set(true);
        spar_status.set(i18n::t(&language.get_untracked(), "analysis.engine_thinking").into());
        let epoch = spar_epoch.get_untracked();
        let depth = settings_depth.get_untracked();
        spawn_detached(async move {
            let reply = api::analyze(&position, depth, "standard").await;
            if spar_epoch.get_untracked() != epoch {
                return;
            }
            match reply {
                Ok(a) if board.current().is_legal(&a.best_move) => {
                    spar_play.set(Some(a.best_move));
                }
                Ok(_) => {
                    spar_thinking.set(false);
                    spar_status
                        .set(i18n::t(&language.get_untracked(), "practice.engine_illegal").into());
                }
                Err(e) => {
                    spar_thinking.set(false);
                    spar_status.set(e);
                }
            }
        });
    }
}

pub(crate) fn start_spar(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let PracticeState {
        spar_color,
        spar_epoch,
        spar_fen,
        spar_finished,
        spar_pgn,
        spar_play,
        spar_player,
        spar_status,
        ..
    } = s.practice;
    let advance_spar = crate::handlers::advance_spar(s);
    move |_| {
        let entered = spar_fen.get_untracked();
        let position = if entered.trim().is_empty() {
            START_FEN.to_owned()
        } else {
            entered
        };
        if let Err(error) = brick_chess::Widget::from_fen(&position) {
            spar_status.set(error.to_string());
            return;
        }
        spar_epoch.update(|epoch| *epoch += 1);
        spar_player.set(spar_color.get_untracked());
        spar_finished.set(false);
        spar_play.set(None);
        spar_pgn.set(line_pgn(&position, &[], "standard"));
        advance_spar(position);
    }
}

pub(crate) fn on_spar_move(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let advance_spar = crate::handlers::advance_spar(s);
    move |(_uci, _san, position): (String, String, String)| {
        advance_spar(position);
    }
}

pub(crate) fn request_match_move(s: AppState) -> impl Fn(String, u32) + Copy + 'static {
    let PracticeState {
        match_black,
        match_depth,
        match_epoch,
        match_play,
        match_result,
        match_running,
        match_status,
        match_white,
        ..
    } = s.practice;
    let SettingsState {
        engines, language, ..
    } = s.settings;
    move |board_fen: String, epoch: u32| {
        if !match_running.get_untracked() || match_epoch.get_untracked() != epoch {
            return;
        }
        let white_moves = white_to_move(&board_fen);
        let list = engines.get_untracked();
        let index = if white_moves {
            match_white.get_untracked()
        } else {
            match_black.get_untracked()
        };
        let Some(entry) = list.get(index).cloned() else {
            match_status.set(i18n::t(&language.get(), "status.m04").into());
            match_running.set(false);
            return;
        };
        let depth = match_depth.get_untracked().clamp(1, 30);

        match_status.set(i18n::tf(
            &language.get(),
            "play.is_thinking",
            &[("name", entry.name.clone())],
        ));
        spawn_detached(async move {
            let body = api::AnalyzeBody {
                fen: &board_fen,
                variant: "standard",
                depth,
                lines: 1,
                engines: api::Engines::Named(&entry.path),
            };
            let reply = api::ask_engines(&body).await;
            if !match_running.get_untracked() || match_epoch.get_untracked() != epoch {
                return;
            }
            if let Ok(api::AnalyzeReply {
                game_over: Some(over),
                ..
            }) = &reply
            {
                let result = if over == "checkmate" {
                    if white_moves { "0-1" } else { "1-0" }
                } else {
                    "1/2-1/2"
                };
                match_result.set(result.to_owned());
                match_status.set(i18n::tf(
                    &language.get(),
                    "status.d25",
                    &[("result", result.to_string()), ("over", over.clone())],
                ));
                match_running.set(false);
                return;
            }
            let lines = reply.and_then(api::AnalyzeReply::lines);
            match lines.map(|lines| lines.into_iter().next().map(|line| line.best_move)) {
                Ok(Some(best_move)) if !best_move.is_empty() && best_move != "(none)" => {
                    match_play.set(Some(best_move));
                }
                Ok(_) => {
                    match_result.set("1/2-1/2".into());
                    match_status.set(i18n::t(&language.get(), "status.m09").into());
                    match_running.set(false);
                }
                Err(error) => {
                    match_status.set(error);
                    match_running.set(false);
                }
            }
        });
    }
}

pub(crate) fn on_match_play(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let PracticeState {
        match_epoch,
        match_moves,
        match_running,
        match_status,
        ..
    } = s.practice;
    let SettingsState { language, .. } = s.settings;
    let request_match_move = crate::handlers::request_match_move(s);
    move |(_uci, san, fen_after): (String, String, String)| {
        match_moves.update(|list| list.push(san));
        if !match_running.get_untracked() {
            return;
        }
        let lang = language.get();
        let side = i18n::side(&lang, white_to_move(&fen_after));
        match_status.set(i18n::tf(
            &lang,
            "play.side_turn",
            &[("side", side.to_string())],
        ));
        let epoch = match_epoch.get_untracked();
        spawn_detached(async move {
            TimeoutFuture::new(150).await;
            request_match_move(fen_after, epoch);
        });
    }
}

pub(crate) fn start_match(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState { fen, .. } = s.analysis;
    let PracticeState {
        match_epoch,
        match_moves,
        match_pgn,
        match_play,
        match_result,
        match_running,
        match_start_fen,
        match_status,
        ..
    } = s.practice;
    let SettingsState { language, .. } = s.settings;
    let request_match_move = crate::handlers::request_match_move(s);
    move |_: leptos::ev::MouseEvent| {
        let entered = match_start_fen.get_untracked();
        let start = if entered.trim().is_empty() {
            START_FEN.to_owned()
        } else {
            entered
        };
        let start = match brick_chess::Widget::from_fen(&start) {
            Ok(board) => board.fen(),
            Err(error) => {
                match_status.set(error.to_string());
                return;
            }
        };
        let epoch = match_epoch.get_untracked().wrapping_add(1);
        match_epoch.set(epoch);
        match_pgn.set(line_pgn(&start, &[], "standard"));
        match_moves.set(Vec::new());
        match_result.set(String::new());
        match_status.set(i18n::t(&language.get(), "status.m27").into());
        match_play.set(None);
        match_running.set(true);
        spawn_detached(async move {
            for _ in 0..20 {
                TimeoutFuture::new(100).await;
                if match_epoch.get_untracked() != epoch || !match_running.get_untracked() {
                    return;
                }
                if fen.get_untracked() == start {
                    request_match_move(start, epoch);
                    return;
                }
            }
            match_running.set(false);
            match_status
                .set(i18n::t(&language.get_untracked(), "practice.position_unavailable").into());
        });
    }
}

pub(crate) fn pause_match(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let PracticeState {
        match_epoch,
        match_result,
        match_running,
        match_status,
        ..
    } = s.practice;
    let SettingsState { language, .. } = s.settings;
    move |_: leptos::ev::MouseEvent| {
        match_epoch.update(|epoch| *epoch = epoch.wrapping_add(1));
        match_running.set(false);
        if match_result.get_untracked().is_empty() {
            match_status.set(i18n::t(&language.get(), "status.m17").into());
        }
    }
}

pub(crate) fn reset_match(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let PracticeState {
        match_epoch,
        match_moves,
        match_pgn,
        match_play,
        match_result,
        match_running,
        match_start_fen,
        match_status,
        ..
    } = s.practice;
    move |_: leptos::ev::MouseEvent| {
        match_epoch.update(|epoch| *epoch = epoch.wrapping_add(1));
        match_running.set(false);
        match_play.set(None);
        match_moves.set(Vec::new());
        match_result.set(String::new());
        match_status.set(String::new());
        let start = match_start_fen.get_untracked();
        let start = if start.trim().is_empty() {
            START_FEN.to_owned()
        } else {
            start
        };
        match_pgn.set(line_pgn(&start, &[], "standard"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_increment_goes_to_the_side_that_moved_and_saturates() {
        let mut clock = Some((60, 60));
        add_increment(&mut clock, 5, true);
        assert_eq!(clock, Some((65, 60)));
        add_increment(&mut clock, 5, false);
        assert_eq!(clock, Some((65, 65)));
        add_increment(&mut clock, 0, true);
        assert_eq!(clock, Some((65, 65)));
        add_increment(&mut clock, i64::MAX, true);
        assert_eq!(clock, Some((i64::MAX, 65)));
        let mut none = None;
        add_increment(&mut none, 5, true);
        assert_eq!(none, None);
    }

    #[test]
    fn the_engine_moves_for_the_side_the_player_left() {
        let white = START_FEN;
        let black = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        assert!(!engine_to_move(white, "white"));
        assert!(engine_to_move(black, "white"));
        assert!(engine_to_move(white, "black"));
        assert!(!engine_to_move(black, "black"));
    }
}
