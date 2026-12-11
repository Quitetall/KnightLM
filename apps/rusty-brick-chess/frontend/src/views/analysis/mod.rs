mod dock;
mod editor;
mod explorer;
mod notes;
mod tools;
mod tree;

use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::Tasks;
use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::ClockState;
use crate::views::SettingsState;
use crate::views::number_input::{on_number_commit, on_number_input};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

struct LinePreview {
    position: AnalysisPosition,
    moves: Vec<String>,
    fens: Vec<String>,
}

pub fn analysis(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let AnalysisState {
        analysis,
        analyzing,
        cloud,
        board_variant,
        engine_results,
        eval_hover,
        evals,
        fen,
        game_detail,
        goto_sig,
        lines,
        load_fen_sig,
        play_as,
        play_uci,
        report,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        tb_result,
        tb_status,
        thinking,
        tree_ply,
        variant_only,
        vs_engine,
        ..
    } = ctx.analysis;
    let ClockState {
        clock,
        clock_active,
        clock_base_input,
        clock_epoch,
        clock_inc,
        clock_inc_input,
        ..
    } = ctx.clock;
    let ai_shapes = ctx.dock.ai_shapes;
    let SettingsState {
        animate_last_move,
        keybinds,
        language,
        piece_animation_ms,
        settings_pieces,
        settings_theme,
        ..
    } = ctx.settings;
    let choose_side = crate::handlers::choose_side(ctx);
    let fetch_cloud = crate::handlers::fetch_cloud(ctx);
    let fetch_engine_lines = crate::handlers::fetch_engine_lines(ctx);
    let fetch_lines = crate::handlers::fetch_lines(ctx);
    let on_board_move = crate::handlers::on_board_move(ctx);
    let on_engine_play = crate::handlers::on_engine_play(ctx);
    let persist_settings = crate::handlers::persist_settings(ctx);
    let probe_tablebase = crate::handlers::probe_tablebase(ctx);
    let run_analysis = crate::handlers::run_analysis(ctx);
    let select_node = crate::handlers::select_node(ctx);
    let toggle_vs_engine = crate::handlers::toggle_vs_engine(ctx);
    let score = move || {
        analysis
            .get()
            .map(|a| score_text(a.score_cp, a.mate))
            .unwrap_or_else(|| "—".to_owned())
    };
    let is_detailed = move || {
        ctx.analysis
            .detailed_workspaces
            .with(|set| set.contains(&ctx.shell.active_ws.get()))
    };
    let select_mode = move |detailed| {
        let active = ctx.shell.active_ws.get_untracked();
        ctx.analysis.detailed_workspaces.update(|set| {
            if detailed {
                set.insert(active);
            } else {
                set.remove(&active);
            }
        });
    };
    let preview = RwSignal::new(None::<LinePreview>);
    let preview_ply = RwSignal::new(1usize);
    let preview_active = move || {
        is_detailed()
            && preview.with(|line| {
                line.as_ref()
                    .is_some_and(|line| line.position == ctx.analysis.analysis_position.get())
            })
    };
    Effect::new(move |_| {
        ctx.analysis.analysis_position.track();
        is_detailed();
        preview.set(None);
    });
    // The engine line under the pointer (or keyboard focus): its first moves
    // are drawn on the board as numbered arrows, as Nibbler does.
    let hover_line = RwSignal::new(Vec::<String>::new());
    Effect::new(move |_| {
        ctx.analysis.analysis_position.track();
        hover_line.set(Vec::new());
    });
    let pane = RwSignal::new("engine");
    let pane_tabs = move || {
        let tab = move |name: &'static str, key: &'static str| {
            view! {
                <button type="button" role="tab" class="an-tab" data-pane-tab=name
                    aria-selected=move || if pane.get() == name { "true" } else { "false" }
                    on:click=move |_| pane.set(name)>
                    {move || i18n::t(&language.get(), key)}
                </button>
            }
        };
        view! {
            <div class="an-tabs" role="tablist" aria-label=move || i18n::t(&language.get(), "analysis.panes")>
                {tab("engine", "settings.engine")}
                {tab("explorer", "openings.explorer")}
                {tab("notes", "analysis.notes")}
                {tab("tools", "analysis.tools")}
            </div>
        }
    };
    let preview_button = move |moves: Vec<String>| {
        // Shown as numbered SAN from the position the line was computed for;
        // the raw UCI only if it does not replay (a stale or odd line).
        let label = {
            let position = ctx.analysis.analysis_position.get_untracked();
            crate::review::line_text(&position.fen, &moves, &position.variant)
                .unwrap_or_else(|| moves.join(" "))
        };
        let accessible_moves = label.clone();
        let selected_moves = moves.clone();
        view! {
            <button class="preview-engine-line" type="button"
                disabled=moves.is_empty()
                on:pointerenter={
                    let moves = moves.clone();
                    move |_| hover_line.set(moves.clone())
                }
                on:focus={
                    let moves = moves.clone();
                    move |_| hover_line.set(moves.clone())
                }
                on:pointerleave=move |_| hover_line.set(Vec::new())
                on:blur=move |_| hover_line.set(Vec::new())
                aria-label=move || format!("{} — {accessible_moves}", i18n::t(&language.get(), "analysis.preview_line"))
                aria-pressed=move || if preview_active() && preview.with(|line| line.as_ref().is_some_and(|line| line.moves == selected_moves)) { "true" } else { "false" }
                on:click=move |_| {
                    if preview_active() && preview.with_untracked(|line| line.as_ref().is_some_and(|line| line.moves == moves)) {
                        preview.set(None);
                        return;
                    }
                    let position = ctx.analysis.analysis_position.get_untracked();
                    let fens = (!moves.is_empty())
                        .then(|| crate::review::play_line(&position.fen, &moves, &position.variant))
                        .flatten()
                        .map(|line| {
                            std::iter::once(position.fen.clone())
                                .chain(line.into_iter().map(|(_, fen)| fen))
                                .collect::<Vec<_>>()
                        });
                    if let Some(fens) = fens {
                        preview_ply.set(1);
                        preview.set(Some(LinePreview { position, moves: moves.clone(), fens }));
                    } else {
                        preview.set(None);
                        ctx.shell.status.set(i18n::t(&language.get(), "analysis.preview_invalid").into());
                    }
                }>
                <span class="pv">{label}</span>
            </button>
        }
    };
    view! {
        <section class="analysis" data-analysis-mode=move || if is_detailed() { "detailed" } else { "simple" }>
            <div class="board-pane">
                {move || {
                    clock
                        .get()
                        .map(|(white, black)| {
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
                }}
                <div class="recorded-board" hidden=preview_active>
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
                        let brushes = ["green", "blue", "green"];
                        list.extend(hover_line.get().iter().take(3).zip(brushes).filter_map(|(uci, color)| {
                            // A drop (P@e4) has no from-square to draw from.
                            let (from, to) = crate::board::uci_squares(uci)?;
                            Some(brick_chess::Shape::Arrow {
                                from: from.to_owned(),
                                to: to.to_owned(),
                                color: color.into(),
                            })
                        }));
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
                <Show when=preview_active>
                    <section class="engine-line-preview" aria-label=move || i18n::t(&language.get(), "analysis.preview_line")>
                        <div class="row-btns">
                            <button on:click=move |_| preview.set(None)>
                                {move || i18n::t(&language.get(), "analysis.preview_return")}
                            </button>
                            <button disabled=move || preview_ply.get() == 0
                                on:click=move |_| preview_ply.update(|ply| *ply = ply.saturating_sub(1))>
                                {move || i18n::t(&language.get(), "board.previous")}
                            </button>
                            <button disabled=move || preview.with(|line| line.as_ref().is_none_or(|line| preview_ply.get() >= line.moves.len()))
                                on:click=move |_| preview_ply.update(|ply| *ply += 1)>
                                {move || i18n::t(&language.get(), "board.next")}
                            </button>
                        </div>
                        <p role="status">{move || preview.with(|line| {
                            line.as_ref().map_or_else(String::new, |line| {
                                let ply = preview_ply.get();
                                let move_text = ply.checked_sub(1).and_then(|index| line.moves.get(index)).cloned().unwrap_or_default();
                                i18n::tf(&language.get(), "analysis.preview_ply", &[
                                    ("ply", ply.to_string()), ("count", line.moves.len().to_string()), ("move", move_text)
                                ])
                            })
                        })}</p>
                        <Board
                            pgn=Signal::derive(String::new)
                            board_only=true
                            read_only=true
                            load_fen=Signal::derive(move || preview.with(|line| {
                                let line = line.as_ref()?;
                                let ply = preview_ply.get();
                                Some((line.fens.get(ply)?.clone(), line.position.variant.clone()))
                            }))
                        />
                    </section>
                </Show>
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
                                        if let Some(item) = items
                                            .into_iter()
                                            .find(|i| i.depth == 0 && i.ply == ply)
                                        {
                                            select_node(item);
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
            </div>
            <aside class="engine-pane">
                <div class="row-btns analysis-mode" role="group" aria-label=move || i18n::t(&language.get(), "analysis.mode")>
                    <button data-analysis-view="simple" aria-pressed=move || if is_detailed() { "false" } else { "true" }
                        on:click=move |_| select_mode(false)>{move || i18n::t(&language.get(), "analysis.simple")}</button>
                    <button data-analysis-view="detailed" aria-pressed=move || if is_detailed() { "true" } else { "false" }
                        on:click=move |_| select_mode(true)>{move || i18n::t(&language.get(), "analysis.detailed")}</button>
                </div>
                <div class="simple-analysis" hidden=is_detailed>
                    <div class="eval-score">{score}</div>
                    {move || analysis.get().map(|result| view! {
                        <p>{i18n::tf(&language.get(), "analysis.best_suggestion", &[("move", result.best_move)])}</p>
                    })}
                    <button on:click=run_analysis disabled=move || analyzing.get() || variant_only.get()>
                        {move || i18n::t(&language.get(), if analyzing.get() { "analysis.analyzing" } else { "analysis.analyze" })}
                    </button>
                    {review_button(ctx)}
                </div>
                <div class="detailed-analysis" hidden=move || !is_detailed()>
                {pane_tabs}
                <div class="an-pane" data-pane="engine" hidden=move || pane.get() != "engine">
                <div class="row-btns">
                    <label class="checkline">
                        <input
                            type="checkbox"
                            prop:checked=move || vs_engine.get()
                            disabled=move || variant_only.get()
                            on:change=toggle_vs_engine
                        />
                        {move || i18n::t(&language.get(), "analysis.play_engine")}
                    </label>
                    <select
                        prop:value=move || play_as.get()
                        on:change=choose_side
                    >
                        <option value="white">
                            {move || i18n::t(&language.get(), "analysis.you_white")}
                        </option>
                        <option value="black">
                            {move || i18n::t(&language.get(), "analysis.you_black")}
                        </option>
                    </select>
                    {move || thinking.get().then(|| view! {
                        <span class="muted">
                            {i18n::t(&language.get(), "analysis.engine_thinking")}
                        </span>
                    })}
                </div>
                <div class="eval-card">
                    {move || {
                        analysis
                            .get()
                            .map(|a| {
                                view! {
                                    <div class="eval-score">{score}</div>
                                    <div class="muted">{format!("depth {}", a.depth)}</div>
                                }
                                .into_any()
                            })
                            .unwrap_or_else(|| {
                                view! { <div class="muted">{i18n::t(&language.get(), "analysis.no_analysis")}</div> }.into_any()
                            })
                    }}
                </div>
                {move || {
                    cloud
                        .get()
                        .map(|c| {
                            if !c.available {
                                return view! {
                                    <div class="muted">
                                        {i18n::t(&language.get(), "analysis.cloud_missing")}
                                    </div>
                                }
                                    .into_any();
                            }
                            let score = score_text(c.cp, c.mate);
                            view! {
                                <div class="engine-body">
                                    <div class="best">{format!("Cloud {score}")}</div>
                                    <div class="muted">
                                        {format!(
                                            "depth {} · {} knodes",
                                            c.depth.unwrap_or(0),
                                            c.knodes.unwrap_or(0),
                                        )}
                                    </div>
                                    {preview_button(c.pv)}
                                </div>
                            }
                                .into_any()
                        })
                }}
                <div class="row-btns">
                    <button on:click=run_analysis disabled=move || analyzing.get() || variant_only.get()>
                        {move || {
                            if analyzing.get() {
                                i18n::t(&language.get(), "analysis.analyzing")
                            } else {
                                i18n::t(&language.get(), "analysis.analyze")
                            }
                        }}
                    </button>
                    <button on:click=move |_| {
                        ctx.practice.spar_fen.set(fen.get_untracked());
                        ctx.practice.practice_mode.set(PracticeMode::Spar);
                        crate::handlers::switch_tab(ctx)(Tab::Practice);
                    }>{move || i18n::t(&language.get(), "practice.spar_from_here")}</button>
                    <button on:click=fetch_lines disabled=move || variant_only.get()>
                        {move || i18n::t(&language.get(), "analysis.lines")}
                    </button>
                    <button on:click=fetch_engine_lines disabled=move || variant_only.get()>
                        {move || i18n::t(&language.get(), "analysis.all_engines")}
                    </button>
                    <button on:click=fetch_cloud>
                        {move || i18n::t(&language.get(), "analysis.cloud_eval")}
                    </button>
                    <button on:click=move |_| {
                        ctx.openings.opening_fen.set(fen.get_untracked());
                        ctx.openings.opening_mode.set(OpeningMode::Explorer);
                        crate::handlers::switch_tab(ctx)(Tab::Openings);
                    }>{move || i18n::t(&language.get(), "analysis.open_openings")}</button>
                </div>
                {move || {
                    let list = engine_results.get();
                    if list.is_empty() {
                        return None;
                    }
                    Some(view! {
                        <div class="lines">
                            {list
                                .into_iter()
                                .map(|engine| {
                                    view! {
                                        <div class="engine-group">
                                            <div class="panel-sub">{engine.name.clone()}</div>
                                            {match engine.error {
                                                Some(error) => view! {
                                                    <div class="muted">{error}</div>
                                                }.into_any(),
                                                None => view! {
                                                    {engine
                                                        .lines
                                                        .into_iter()
                                                        .map(|l| {
                                                            let score = score_text(l.score_cp, l.mate);
                                                            view! {
                                                                <div class="line">
                                                                    <span class="line-score">{score}</span>
                                                                    {preview_button(l.pv)}
                                                                </div>
                                                            }
                                                        })
                                                        .collect_view()}
                                                }.into_any(),
                                            }}
                                        </div>
                                    }
                                })
                                .collect_view()}
                        </div>
                    })
                }}
                {move || {
                    let ls = lines.get();
                    if ls.is_empty() {
                        return None;
                    }
                    Some(view! {
                        <div class="lines">
                            {ls
                                .into_iter()
                                .map(|l| {
                                    let score = score_text(l.score_cp, l.mate);
                                    view! {
                                        <div class="line">
                                            <span class="line-score">{score}</span>
                                            {preview_button(l.pv)}
                                        </div>
                                    }
                                })
                                .collect_view()}
                        </div>
                    })
                }}
                {move || {
                    analysis
                        .get()
                        .map(|a| {
                            view! {
                                <div class="engine-body">
                                    <div class="best">{format!("Best: {}", a.best_move)}</div>
                                    {preview_button(a.pv)}
                                    <div class="muted">
                                        {a.nodes.map(|n| format!("{n} nodes")).unwrap_or_default()}
                                    </div>
                                </div>
                            }
                        })
                }}
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.tablebase")}</div>
                <div class="row-btns">
                    <button on:click=probe_tablebase>{move || i18n::t(&language.get(), "tb.probe")}</button>
                    <span class="muted">{move || tb_status.get()}</span>
                </div>
                {move || {
                    tb_result
                        .get()
                        .map(|t| {
                            let wdl = match t.wdl.as_str() {
                                "win" => i18n::t(&language.get(), "tb.win"),
                                "cursed-win" => i18n::t(&language.get(), "tb.cursed"),
                                "draw" => i18n::t(&language.get(), "db.draw"),
                                "blessed-loss" => i18n::t(&language.get(), "tb.blessed"),
                                "loss" => i18n::t(&language.get(), "tb.loss"),
                                other => other,
                            };
                            view! {
                                <div class="engine-body">
                                    <div class="best">{format!("{wdl} · {} pieces", t.pieces)}</div>
                                    <div class="muted">
                                        {t.best_move.clone().map(|m| format!("best: {m}")).unwrap_or_default()}
                                    </div>
                                    <div class="muted">{format!("tables: {}", t.path)}</div>
                                </div>
                            }
                        })
                }}
                </div>
                <div class="an-pane" data-pane="explorer" hidden=move || pane.get() != "explorer">
                    {explorer::explorer(ctx, tasks, pane)}
                </div>
                <div class="an-pane" data-pane="tools" hidden=move || pane.get() != "tools">
                    {tools::tools(ctx)}
                </div>
                <div class="an-pane" data-pane="notes" hidden=move || pane.get() != "notes">
                    {notes::notes(ctx)}
                </div>
                </div>
            </aside>
            {dock::dock(ctx)}
        </section>
    }
    .into_any()
}

/// Whether White makes the game's first move; a line with no game starts
/// from the standard position.
fn white_first(ctx: AppState) -> bool {
    ctx.analysis
        .game_detail
        .with(|d| d.as_ref().is_none_or(|d| white_to_move(&d.fen)))
}

/// Opens the selected Library game in a review tab, from the simple and the Tools pane.
fn review_button(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        selected_game_id,
        selected_title,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    view! {
        <button
            class="review-open"
            hidden=move || selected_game_id.get().is_none()
            on:click=move |_| {
                if let Some(id) = selected_game_id.get_untracked() {
                    let title = i18n::tf(
                        &language.get_untracked(), "review.tab_named",
                        &[("title", selected_title.get_untracked())],
                    );
                    crate::handlers::open_review(ctx)((id, title));
                }
            }
        >
            {move || i18n::t(&language.get(), "review.open")}
        </button>
    }
}
