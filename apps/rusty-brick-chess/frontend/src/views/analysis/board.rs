//! The board column of the Analysis page: the clocks, the game's board (or
//! the preview board standing in for it) and the evaluation graph.

use super::preview::Preview;
use super::white_first;
use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::model::*;
use crate::views::number_input::{on_number_commit, on_number_input};
use crate::views::{AnalysisState, AppState, ClockState, SettingsState};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

pub(super) fn column(ctx: AppState, preview: Preview) -> impl IntoView {
    view! {
        <div class="board-pane">
            {clocks(ctx)}
            {recorded_board(ctx, preview)}
            {preview.board()}
            {eval_graph(ctx)}
        </div>
    }
}

/// Both players' clocks and their controls, while the board has a clock.
fn clocks(ctx: AppState) -> impl IntoView {
    let ClockState {
        clock,
        clock_active,
        clock_base_input,
        clock_epoch,
        clock_inc,
        clock_inc_input,
        ..
    } = ctx.clock;
    let fen = ctx.analysis.fen;
    let language = ctx.settings.language;
    move || {
        clock.get().map(|(white, black)| {
            let black_turn = !white_to_move(&fen.get());
            let running = clock_active.get();
            let mut white_cls = String::from("clock-chip");
            let mut black_cls = String::from("clock-chip");
            if running && !black_turn {
                white_cls.push_str(" active");
            }
            if running && black_turn {
                black_cls.push_str(" active");
            }
            if white < 30 {
                white_cls.push_str(" low");
            }
            if black < 30 {
                black_cls.push_str(" low");
            }
            view! {
                <div class="clocks">
                    <div class=white_cls>
                        {format!(
                            "{} {}",
                            i18n::t(&language.get(), "common.white"),
                            format_clock(white),
                        )}
                    </div>
                    <div class=black_cls>
                        {format!(
                            "{} {}",
                            i18n::t(&language.get(), "common.black"),
                            format_clock(black),
                        )}
                    </div>
                </div>
                <div class="clock-controls">
                    <button
                        on:click=move |_| {
                            if clock_active.get_untracked() {
                                clock_active.set(false);
                            } else if clock.get_untracked().is_some() {
                                clock_epoch.update(|e| *e += 1);
                                clock_active.set(true);
                            }
                        }
                    >
                        {move || if clock_active.get() {
                        i18n::t(&language.get(), "common.pause")
                    } else {
                        i18n::t(&language.get(), "common.start")
                    }}
                    </button>
                    <button on:click=move |_| {
                        let base = clock_base_input.get_untracked() as i64;
                        let inc = clock_inc_input.get_untracked() as i64;
                        clock.set(Some((base, base)));
                        clock_inc.set(inc);
                        clock_active.set(false);
                        clock_epoch.update(|e| *e += 1);
                    }>{move || i18n::t(&language.get(), "common.reset")}</button>
                    <input
                        type="number"
                        min="0"
                        max="86400"
                        title=move || i18n::t(&language.get(), "clock.base")
                        prop:value=move || clock_base_input.get().to_string()
                        on:input=on_number_input(clock_base_input)
                        on:change=on_number_commit(clock_base_input, 0, 86400)
                    />
                    <input
                        type="number"
                        min="0"
                        max="300"
                        title=move || i18n::t(&language.get(), "clock.increment")
                        prop:value=move || clock_inc_input.get().to_string()
                        on:input=on_number_input(clock_inc_input)
                        on:change=on_number_commit(clock_inc_input, 0, 300)
                    />
                </div>
            }
        })
    }
}

/// The game's board.
fn recorded_board(ctx: AppState, preview: Preview) -> impl IntoView {
    let AnalysisState {
        analysis,
        board_variant,
        fen,
        goto_sig,
        lines,
        load_fen_sig,
        play_as,
        play_uci,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        thinking,
        tree_ply,
        variant_only,
        vs_engine,
        ..
    } = ctx.analysis;
    let ai_shapes = ctx.dock.ai_shapes;
    let SettingsState {
        animate_last_move,
        keybinds,
        piece_animation_ms,
        settings_pieces,
        settings_theme,
        ..
    } = ctx.settings;
    let on_board_move = crate::handlers::on_board_move(ctx);
    let on_engine_play = crate::handlers::on_engine_play(ctx);
    let open_pasted_game = crate::handlers::open_pasted_game(ctx);
    let persist_settings = crate::handlers::persist_settings(ctx);
    view! {
        <div class="recorded-board" hidden=move || preview.active()>
            <Board
                pgn=selected_pgn
                title=Signal::derive(move || selected_title.get())
                on_position=Callback::new(move |f: String| fen.set(f))
                on_variant=Callback::new(move |variant: String| board_variant.set(variant))
                on_ply=Callback::new(move |p: usize| tree_ply.set(p))
                resize_key="analysis"
                eval=Signal::derive(move || {
                    // Both are cleared when the position changes, so they belong to it.
                    let white = fen.with(|f| white_to_move(f));
                    analysis
                        .with(|a| a.as_ref().and_then(|a| crate::model::eval_bar(a.score_cp, a.mate, white)))
                        .or_else(|| {
                            lines.with(|l| l.first().and_then(|l| crate::model::eval_bar(l.score_cp, l.mate, white)))
                        })
                })
                on_moves=Callback::new(move |(sans, pgn): (Vec<String>, String)| {
                    // A line that is not a Library game lives only on this board:
                    // keep the tab's copy current, so the tree shows it, the tab
                    // keeps it, and closing the tab knows there is something to lose.
                    if selected_game_id.get_untracked().is_none() {
                        if selected_moves.with_untracked(|m| *m != sans) {
                            selected_moves.set(sans);
                        }
                        if selected_pgn.with_untracked(|p| *p != pgn) {
                            selected_pgn.set(pgn);
                        }
                    }
                })
                on_annotated_pgn=Callback::new(open_pasted_game)
                goto=Signal::derive(move || goto_sig.get())
                play=Signal::derive(move || play_uci.get())
                load_fen=Signal::derive(move || load_fen_sig.get())
                on_move=Callback::new(on_board_move)
                on_play=Callback::new(on_engine_play)
                animate_last=Signal::derive(move || animate_last_move.get())
                animation_ms=Signal::derive(move || piece_animation_ms.get())
                keybinds=Signal::derive(move || keybinds.get())
                orientation=Signal::derive(move || {
                    if vs_engine.get() && play_as.get() == "black" {
                        "black".to_string()
                    } else {
                        "white".to_string()
                    }
                })
                interaction_disabled=Signal::derive(move || {
                    // The engine's turn: the side to move is not yours.
                    variant_only.get() || (vs_engine.get() && (thinking.get()
                        || white_to_move(&fen.get()) != (play_as.get() == "white")))
                })
                shapes=Signal::derive(move || {
                    let mut list = shapes.get();
                    list.extend(ai_shapes.get());
                    list.extend(preview.arrows());
                    list
                })
                on_shape=Callback::new(move |s: brick_chess::Shape| {
                    shapes.update(|v| v.push(s));
                })
                on_theme=Callback::new(move |v: String| {
                    settings_theme.set(v);
                    persist_settings();
                })
                on_pieces=Callback::new(move |v: String| {
                    settings_pieces.set(v);
                    persist_settings();
                })
            />
        </div>
    }
}

/// White's chances move by move; pointing reads a move's evaluation, a
/// click goes to it.
fn eval_graph(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        eval_hover,
        evals,
        game_detail,
        report,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let select_node = crate::handlers::select_node(ctx);
    view! {
        <div class="eval-graph">
            {move || {
                let rows = evals.get();
                if rows.is_empty() {
                    return view! {
                        <div class="muted eval-empty">
                            {move || i18n::t(&language.get(), "analysis.classify_hint")}
                        </div>
                    }
                    .into_any();
                }
                let n = rows.len().max(2) as f64;
                let first = white_first(ctx);
                let pts: Vec<(f64, f64)> =
                    rows.iter().map(|row| eval_point(row, first)).collect();
                let poly = pts
                    .iter()
                    .map(|(ply, y)| {
                        format!("{:.2},{:.2}", ply * 100.0 / (n - 1.0), y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let hover = eval_hover.get().filter(|h| *h < rows.len());
                let marker = hover.map(|h| {
                    (h as f64 * 100.0 / (n - 1.0), pts[h].1)
                });
                let readout = hover.map(|h| {
                    let san = report
                        .get()
                        .and_then(|r| {
                            r.moves.iter().find(|m| m.ply == h).map(|m| m.san.clone())
                        })
                        .unwrap_or_default();
                    format!("ply {} {} · {}", h, san, eval_text(&rows[h]))
                });
                view! {
                    <div class="eval-readout muted">
                        {readout.unwrap_or_else(|| i18n::t(&language.get(), "analysis.graph_hint").into())}
                    </div>
                    <svg
                        class="eval-svg"
                        viewBox="0 0 100 100"
                        preserveAspectRatio="none"
                        on:mousemove=move |ev| {
                            let Some(target) = ev.current_target() else { return };
                            let Ok(el) = target.dyn_into::<web_sys::Element>() else {
                                return;
                            };
                            let width = el.client_width().max(1) as f64;
                            let x = ev.offset_x() as f64;
                            let idx = ((x / width) * (n - 1.0))
                                .round()
                                .clamp(0.0, n - 1.0) as usize;
                            eval_hover.set(Some(idx));
                        }
                        on:mouseleave=move |_| eval_hover.set(None)
                        on:click=move |_| {
                            let Some(ply) = eval_hover.get() else { return };
                            if let Some(detail) = game_detail.get() {
                                let items = detail
                                    .movetext
                                    .as_deref()
                                    .map(|json| tree_items(&api::parse_movetext(json)))
                                    .unwrap_or_default();
                                if let Some(index) = items
                                    .iter()
                                    .position(|i| i.depth == 0 && i.ply == ply)
                                {
                                    select_node(&items, index);
                                }
                            }
                        }
                    >
                        <line class="review-mid" x1="0" y1="50" x2="100" y2="50" vector-effect="non-scaling-stroke"></line>
                        <polyline class="review-curve" points=poly vector-effect="non-scaling-stroke"></polyline>
                        {marker
                            .map(|(x, y)| {
                                view! {
                                    <line class="eval-cursor" x1=x y1="0" x2=x y2="100" vector-effect="non-scaling-stroke"></line>
                                    <circle class="eval-dot" cx=x cy=y r="1.6"></circle>
                                }
                            })}
                    </svg>
                }
                .into_any()
            }}
        </div>
    }
}
