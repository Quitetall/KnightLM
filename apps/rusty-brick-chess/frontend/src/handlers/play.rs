//! Play handlers: the assistant chat, engine replies, practice, sparring and engine matches.

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::model::*;
use crate::views::AppState;
use crate::{api, i18n};
use leptos::ev::MouseEvent;

pub(crate) fn apply_ai_action(s: AppState) -> impl Fn(serde_json::Value) + Copy + 'static {
    let AppState {
        ai_shapes,
        play_seq,
        play_uci,
        ..
    } = s;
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
                let seq = play_seq.get_untracked() + 1;
                play_seq.set(seq);
                play_uci.set(Some((seq, uci.to_owned())));
            }
        }
        _ => {}
    }
}

pub(crate) fn send_chat(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn() + Copy + 'static {
    let AppState {
        chat_messages,
        chat_request,
        chat_text,
        chat_tools,
        tab,
        ..
    } = s;
    let apply_ai_action = crate::handlers::apply_ai_action(s);
    move || {
        let message = chat_text.get_untracked();
        if message.trim().is_empty() {
            return;
        }
        let position = analysis_position.get_untracked();
        let request = chat_request.get_untracked() + 1;
        chat_request.set(request);
        chat_messages.update(|list| list.push(("user".into(), message.clone())));
        chat_text.set(String::new());
        spawn_local(async move {
            let result = api::chat(&position.fen, &message).await;
            if tab.get_untracked() != Tab::Analysis
                || analysis_position.get_untracked() != position
                || chat_request.get_untracked() != request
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
    let AppState {
        engine_reply_seq,
        thinking,
        ..
    } = s;
    move || {
        engine_reply_seq.update(|seq| *seq += 1);
        thinking.set(false);
    }
}

pub(crate) fn ask_engine(s: AppState) -> impl Fn(String) + Copy + 'static {
    let AppState {
        active_ws,
        board_variant,
        engine_reply_seq,
        fen,
        play_as,
        play_seq,
        play_uci,
        selected_game_id,
        settings_depth,
        status,
        tab,
        thinking,
        vs_engine,
        ..
    } = s;
    move |position: String| {
        let request = engine_reply_seq.get_untracked() + 1;
        engine_reply_seq.set(request);
        thinking.set(true);
        let depth = settings_depth.get_untracked();
        let workspace = active_ws.get_untracked();
        let game = selected_game_id.get_untracked();
        let variant = board_variant.get_untracked();
        let side = play_as.get_untracked();
        spawn_local(async move {
            let reply = api::analyze(&position, depth, &variant).await;
            if engine_reply_seq.get_untracked() != request {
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
                    let seq = play_seq.get_untracked() + 1;
                    play_seq.set(seq);
                    play_uci.set(Some((seq, a.best_move)));
                }
                Err(error) => status.set(error),
            }
        });
    }
}

pub(crate) fn record_played_move(s: AppState) -> impl Fn(&str, bool) + Copy + 'static {
    let AppState {
        clock,
        game_detail,
        record_moves,
        selected_game_id,
        selected_moves,
        selected_title,
        status,
        tree_current,
        ..
    } = s;
    move |san: &str, now_black: bool| {
        let Some(game) = selected_game_id.get_untracked() else {
            return;
        };
        if !record_moves.get_untracked() {
            return;
        }
        let clock_text = clock.get_untracked().map(|(white, black)| {
            let mover_clock = if now_black { white } else { black };
            clock_pgn(mover_clock)
        });
        let parent = tree_current.get_untracked();
        let san = san.to_owned();
        spawn_local(async move {
            match api::add_tree_move(game, &parent, &san, clock_text.as_deref()).await {
                Ok((detail, path)) => {
                    let sans: Vec<String> =
                        detail.moves.split_whitespace().map(str::to_owned).collect();
                    selected_moves.set(sans);
                    selected_title.set(format!(
                        "{} vs {} · {}",
                        detail.white, detail.black, detail.result
                    ));
                    game_detail.set(Some(detail));
                    tree_current.set(path);
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn on_board_move(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let AppState {
        clock,
        clock_active,
        clock_epoch,
        clock_inc,
        play_as,
        vs_engine,
        ..
    } = s;
    let ask_engine = crate::handlers::ask_engine(s);
    let record_played_move = crate::handlers::record_played_move(s);
    move |(_uci, san, fen_after): (String, String, String)| {
        if clock.get_untracked().is_some() {
            let inc = clock_inc.get_untracked();
            let now_black = fen_after.split_whitespace().nth(1) == Some("b");
            clock.update(|c| {
                if let Some((white, black)) = c
                    && inc > 0
                {
                    if now_black {
                        *white += inc;
                    } else {
                        *black += inc;
                    }
                }
            });
            if !clock_active.get_untracked() {
                clock_epoch.update(|e| *e += 1);
                clock_active.set(true);
            }
        }
        record_played_move(&san, fen_after.split_whitespace().nth(1) == Some("b"));
        if !vs_engine.get_untracked() {
            return;
        }
        let engine_black = play_as.get_untracked() == "white";
        let turn_black = fen_after.split_whitespace().nth(1) == Some("b");
        if turn_black == engine_black {
            ask_engine(fen_after);
        }
    }
}

pub(crate) fn on_engine_play(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let AppState {
        clock,
        clock_inc,
        play_uci,
        ..
    } = s;
    let record_played_move = crate::handlers::record_played_move(s);
    move |(uci, san, fen_after): (String, String, String)| {
        if !play_uci.with_untracked(|pending| pending.as_ref().is_some_and(|(_, mv)| *mv == uci)) {
            return;
        }
        play_uci.set(None);
        let inc = clock_inc.get_untracked();
        record_played_move(&san, fen_after.split_whitespace().nth(1) == Some("b"));
        if inc > 0 && clock.get_untracked().is_some() {
            let now_black = fen_after.split_whitespace().nth(1) == Some("b");
            clock.update(|c| {
                if let Some((white, black)) = c {
                    if now_black {
                        *white += inc;
                    } else {
                        *black += inc;
                    }
                }
            });
        }
    }
}

pub(crate) fn toggle_vs_engine(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AppState {
        fen,
        play_as,
        vs_engine,
        ..
    } = s;
    let ask_engine = crate::handlers::ask_engine(s);
    let cancel_engine_reply = crate::handlers::cancel_engine_reply(s);
    move |ev: leptos::ev::Event| {
        let on = event_target_checked(&ev);
        cancel_engine_reply();
        vs_engine.set(on);
        if on {
            let engine_black = play_as.get_untracked() == "white";
            let position = fen.get_untracked();
            let turn_black = position.split_whitespace().nth(1) == Some("b");
            if turn_black == engine_black {
                ask_engine(position);
            }
        }
    }
}

pub(crate) fn choose_side(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AppState {
        fen,
        play_as,
        vs_engine,
        ..
    } = s;
    let ask_engine = crate::handlers::ask_engine(s);
    let cancel_engine_reply = crate::handlers::cancel_engine_reply(s);
    move |ev: leptos::ev::Event| {
        let side = event_target_value(&ev);
        cancel_engine_reply();
        play_as.set(side.clone());
        if vs_engine.get_untracked() {
            let engine_black = side == "white";
            let position = fen.get_untracked();
            let turn_black = position.split_whitespace().nth(1) == Some("b");
            if turn_black == engine_black {
                ask_engine(position);
            }
        }
    }
}

pub(crate) fn normalize_san(s: AppState) -> impl Fn(&str) -> String + Copy + 'static {
    let _ = s;
    |san: &str| -> String {
        san.chars()
            .filter(|c| !matches!(c, '+' | '#' | '!' | '?'))
            .collect::<String>()
            .to_lowercase()
    }
}

pub(crate) fn start_guess(s: AppState) -> impl Fn(i64) + Copy + 'static {
    let AppState {
        language,
        practice_feedback,
        practice_game,
        practice_goto,
        practice_hits,
        practice_misses,
        practice_pgn,
        practice_sans,
        practice_seq,
        practice_step,
        ..
    } = s;
    move |id: i64| {
        if id <= 0 {
            practice_feedback.set(i18n::t(&language.get(), "practice.choose_game_first").into());
            return;
        }
        spawn_local(async move {
            match api::get_game(id).await {
                Ok(detail) => {
                    if detail.moves.trim().is_empty() {
                        practice_feedback.set(i18n::t(&language.get(), "practice.no_moves").into());
                        return;
                    }
                    let sans: Vec<String> =
                        detail.moves.split_whitespace().map(str::to_owned).collect();
                    let variant = detail.variant.clone().unwrap_or_else(|| "standard".into());
                    practice_sans.set(sans.clone());
                    practice_step.set(0);
                    practice_hits.set(0);
                    practice_misses.set(0);
                    practice_feedback.set(i18n::tf(
                        &language.get(),
                        "status.d40",
                        &[("n", sans.len().to_string())],
                    ));
                    practice_pgn.set(line_pgn(&detail.fen, &[], &variant));
                    let seq = practice_seq.get_untracked() + 1;
                    practice_seq.set(seq);
                    practice_goto.set(Some((seq, 0)));
                    practice_game.set(Some(detail));
                }
                Err(e) => practice_feedback.set(e),
            }
        });
    }
}

pub(crate) fn on_practice_move(s: AppState) -> impl Fn((String, String, String)) + Copy + 'static {
    let AppState {
        language,
        practice_feedback,
        practice_goto,
        practice_hits,
        practice_misses,
        practice_sans,
        practice_seq,
        practice_step,
        ..
    } = s;
    let normalize_san = crate::handlers::normalize_san(s);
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
            let seq = practice_seq.get_untracked() + 1;
            practice_seq.set(seq);
            practice_goto.set(Some((seq, step)));
        }
    }
}

pub(crate) fn advance_spar(s: AppState) -> impl Fn(String) + Copy + 'static {
    let AppState {
        language,
        settings_depth,
        spar_epoch,
        spar_finished,
        spar_play,
        spar_player,
        spar_seq,
        spar_status,
        spar_thinking,
        ..
    } = s;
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
        let player_turn = position.split_whitespace().nth(1)
            == Some(if spar_player.get_untracked() == "black" {
                "b"
            } else {
                "w"
            });
        if player_turn {
            spar_thinking.set(false);
            spar_status.set(i18n::t(&language.get_untracked(), "practice.your_move").into());
            return;
        }

        spar_thinking.set(true);
        spar_status.set(i18n::t(&language.get_untracked(), "analysis.engine_thinking_caps").into());
        let epoch = spar_epoch.get_untracked();
        let depth = settings_depth.get_untracked();
        spawn_local(async move {
            let reply = api::analyze(&position, depth, "standard").await;
            if spar_epoch.get_untracked() != epoch {
                return;
            }
            match reply {
                Ok(a) if board.current().is_legal(&a.best_move) => {
                    let seq = spar_seq.get_untracked() + 1;
                    spar_seq.set(seq);
                    spar_play.set(Some((seq, a.best_move)));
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
    let AppState {
        spar_color,
        spar_epoch,
        spar_fen,
        spar_finished,
        spar_pgn,
        spar_play,
        spar_player,
        spar_status,
        ..
    } = s;
    let advance_spar = crate::handlers::advance_spar(s);
    move |_| {
        let entered = spar_fen.get_untracked();
        let position = if entered.trim().is_empty() {
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_owned()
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
    let _ = s;
    let advance_spar = crate::handlers::advance_spar(s);
    move |(_uci, _san, position): (String, String, String)| {
        advance_spar(position);
    }
}

pub(crate) fn request_match_move(s: AppState) -> impl Fn(String, u32) + Copy + 'static {
    let AppState {
        engines,
        language,
        match_black,
        match_depth,
        match_epoch,
        match_play,
        match_result,
        match_running,
        match_seq,
        match_status,
        match_white,
        ..
    } = s;
    move |board_fen: String, epoch: u32| {
        if !match_running.get_untracked() || match_epoch.get_untracked() != epoch {
            return;
        }
        let turn_black = board_fen.split_whitespace().nth(1) == Some("b");
        let list = engines.get_untracked();
        let index = if turn_black {
            match_black.get_untracked()
        } else {
            match_white.get_untracked()
        };
        let Some(entry) = list.get(index).cloned() else {
            match_status.set(i18n::t(&language.get(), "status.m04").into());
            match_running.set(false);
            return;
        };
        let depth = match_depth.get_untracked().clamp(1, 30);

        match_status.set(i18n::tf(
            &language.get(),
            "status.d24",
            &[("name", entry.name.clone())],
        ));
        spawn_local(async move {
            let reply = api::analyze_engine(&board_fen, depth, &entry.path).await;
            if !match_running.get_untracked() || match_epoch.get_untracked() != epoch {
                return;
            }
            match reply {
                Ok(mv) => {
                    if let Some(over) = mv.game_over {
                        let white_to_move = board_fen.split_whitespace().nth(1) != Some("b");
                        let result = if over == "checkmate" {
                            if white_to_move { "0-1" } else { "1-0" }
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
                    if mv.best_move.is_empty() || mv.best_move == "(none)" {
                        match_result.set("1/2-1/2".into());
                        match_status.set(i18n::t(&language.get(), "status.m09").into());
                        match_running.set(false);
                        return;
                    }
                    let seq = match_seq.get_untracked() + 1;
                    match_seq.set(seq);
                    match_play.set(Some((seq, mv.best_move)));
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
    let AppState {
        language,
        match_epoch,
        match_moves,
        match_running,
        match_status,
        ..
    } = s;
    let request_match_move = crate::handlers::request_match_move(s);
    move |(_uci, san, fen_after): (String, String, String)| {
        match_moves.update(|list| list.push(san));
        if !match_running.get_untracked() {
            return;
        }
        let turn = if fen_after.split_whitespace().nth(1) == Some("b") {
            i18n::t(&language.get(), "common.black")
        } else {
            i18n::t(&language.get(), "common.white")
        };
        match_status.set(i18n::tf(
            &language.get(),
            "status.d26",
            &[("turn", turn.to_string())],
        ));
        let epoch = match_epoch.get_untracked();
        spawn_local(async move {
            TimeoutFuture::new(150).await;
            request_match_move(fen_after, epoch);
        });
    }
}

pub(crate) fn start_match(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        fen,
        language,
        match_epoch,
        match_moves,
        match_pgn,
        match_play,
        match_result,
        match_running,
        match_seq,
        match_start_fen,
        match_status,
        ..
    } = s;
    let request_match_move = crate::handlers::request_match_move(s);
    move |_: leptos::ev::MouseEvent| {
        let entered = match_start_fen.get_untracked();
        let start = if entered.trim().is_empty() {
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_owned()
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
        let seq = match_seq.get_untracked() + 1;
        match_seq.set(seq);
        match_running.set(true);
        spawn_local(async move {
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
    let AppState {
        language,
        match_epoch,
        match_result,
        match_running,
        match_status,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        match_epoch.update(|epoch| *epoch = epoch.wrapping_add(1));
        match_running.set(false);
        if match_result.get_untracked().is_empty() {
            match_status.set(i18n::t(&language.get(), "status.m17").into());
        }
    }
}

pub(crate) fn reset_match(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        match_epoch,
        match_moves,
        match_pgn,
        match_play,
        match_result,
        match_running,
        match_seq,
        match_start_fen,
        match_status,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        match_epoch.update(|epoch| *epoch = epoch.wrapping_add(1));
        match_running.set(false);
        match_play.set(None);
        match_moves.set(Vec::new());
        match_result.set(String::new());
        match_status.set(String::new());
        let seq = match_seq.get_untracked() + 1;
        match_seq.set(seq);
        let start = if match_start_fen.get_untracked().trim().is_empty() {
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_owned()
        } else {
            match_start_fen.get_untracked()
        };
        match_pgn.set(line_pgn(&start, &[], "standard"));
    }
}
