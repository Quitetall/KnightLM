use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::{Latest, Tasks, spawn_detached};
use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::ClockState;
use crate::views::DockState;
use crate::views::EditorState;
use crate::views::LibraryState;
use crate::views::OpeningState;
use crate::views::SettingsState;
use crate::views::number_input::{on_number_commit, on_number_input};
use brick_chess::scene::index_to_name;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

struct LinePreview {
    position: AnalysisPosition,
    moves: Vec<String>,
    fens: Vec<String>,
}

pub fn analysis(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        analysis,
        analysis_rep,
        analyzing,
        ann_nag,
        ann_text,
        annotating,
        cloud,
        board_variant,
        edit_moves_for,
        engine_results,
        eval_hover,
        evals,
        fen,
        game_detail,
        goto_sig,
        lines,
        load_fen_sig,
        moves_text,
        play_as,
        play_uci,
        report,
        reporting,
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        shapes,
        show_tags,
        tag_black,
        tag_black_elo,
        tag_date,
        tag_event,
        tag_result,
        tag_round,
        tag_site,
        tag_time_control,
        tag_white,
        tag_white_elo,
        tb_result,
        tb_status,
        thinking,
        tree_current,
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
        record_moves,
        ..
    } = ctx.clock;
    let EditorState {
        editor_castling,
        editor_ep,
        editor_open,
        editor_palette,
        editor_pieces,
        editor_turn,
        editor_variant,
        ..
    } = ctx.editor;
    let DockState {
        ai_shapes,
        chat_messages,
        chat_text,
        chat_tools,
        console_busy,
        console_cmd,
        console_log,
        console_name,
        console_path,
        console_running,
        dock,
        ..
    } = ctx.dock;
    let OpeningState { reps, .. } = ctx.openings;
    let LibraryState {
        add_collection,
        collections,
        ..
    } = ctx.library;
    let SettingsState {
        animate_last_move,
        engines,
        keybinds,
        language,
        piece_animation_ms,
        settings_pieces,
        settings_theme,
        vision_msg,
        ..
    } = ctx.settings;
    let add_game_to_collection = crate::handlers::add_game_to_collection(ctx);
    let add_game_to_repertoire = crate::handlers::add_game_to_repertoire(ctx);
    let add_line_to_repertoire = crate::handlers::add_line_to_repertoire(ctx);
    let annotate_game = crate::handlers::annotate_game(ctx);
    let apply_editor = crate::handlers::apply_editor(ctx);
    let apply_moves = crate::handlers::apply_moves(ctx);
    let choose_side = crate::handlers::choose_side(ctx);
    let classify = crate::handlers::classify(ctx);
    let console_send = crate::handlers::console_send(ctx);
    let console_start = crate::handlers::console_start(ctx);
    let console_stop = crate::handlers::console_stop(ctx);
    let delete_current = crate::handlers::delete_current(ctx);
    let delete_tree_from_here = crate::handlers::delete_tree_from_here(ctx);
    let export_report = crate::handlers::export_report(ctx);
    let fetch_cloud = crate::handlers::fetch_cloud(ctx);
    let fetch_engine_lines = crate::handlers::fetch_engine_lines(ctx);
    let fetch_lines = crate::handlers::fetch_lines(ctx);
    let on_board_move = crate::handlers::on_board_move(ctx);
    let on_engine_play = crate::handlers::on_engine_play(ctx);
    let open_editor = crate::handlers::open_editor(ctx);
    let persist_settings = crate::handlers::persist_settings(ctx);
    let probe_tablebase = crate::handlers::probe_tablebase(ctx);
    let promote_selected = crate::handlers::promote_selected(ctx);
    let run_analysis = crate::handlers::run_analysis(ctx);
    let save_annotation = crate::handlers::save_annotation(ctx);
    let save_tags = crate::handlers::save_tags(ctx);
    let scan_image = crate::handlers::scan_image(ctx);
    let select_node = crate::handlers::select_node(ctx);
    let send_chat = crate::handlers::send_chat(ctx);
    let toggle_vs_engine = crate::handlers::toggle_vs_engine(ctx);
    let tree_nodes = tree_nodes(ctx);
    let truncate_moves = crate::handlers::truncate_moves(ctx);
    let moves_box_open = move || {
        let open = edit_moves_for.get();
        open.is_some() && open == selected_game_id.get()
    };
    let score = move || {
        analysis
            .get()
            .map(|a| score_text(a.score_cp, a.mate))
            .unwrap_or_else(|| "—".to_owned())
    };
    // Whether White makes the game's first move; a line with no game starts
    // from the standard position.
    let white_first =
        move || game_detail.with(|d| d.as_ref().is_none_or(|d| white_to_move(&d.fen)));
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
    // The opening explorer for the board's position, fetched while its tab is open.
    let explored = RwSignal::new(None::<Result<api::Explorer, String>>);
    let tasks = Tasks::new();
    let explore = Latest::new();
    Effect::new(move |_| {
        let ticket = explore.ticket();
        if pane.get() != "explorer" {
            return;
        }
        let position = ctx.analysis.analysis_position.get();
        explored.set(None);
        tasks.spawn(async move {
            let result = api::explore(&position.fen, None).await;
            if ticket.current() {
                explored.set(Some(result));
            }
        });
    });
    let explorer_pane = move || {
        view! {
            <div class="an-pane" data-pane="explorer" hidden=move || pane.get() != "explorer">
                {move || match explored.get() {
                    None => view! { <p class="muted">{i18n::t(&language.get(), "analysis.explorer_loading")}</p> }.into_any(),
                    Some(Err(e)) => view! { <p class="muted">{e}</p> }.into_any(),
                    Some(Ok(ex)) if ex.continuations.is_empty() => view! {
                        <p>{i18n::t(&language.get(), "analysis.explorer_empty")}</p>
                        <p class="muted">{i18n::t(&language.get(), "analysis.explorer_empty_hint")}</p>
                    }.into_any(),
                    Some(Ok(ex)) => {
                        let lang = language.get();
                        let name = ex.name.clone().map(|n| match ex.eco.clone() {
                            Some(eco) => format!("{eco} {n}"),
                            None => n,
                        });
                        view! {
                            {name.map(|n| view! { <p class="explorer-name">{n}</p> })}
                            <table class="explorer-table">
                                <thead><tr>
                                    <th scope="col">{i18n::t(&lang, "analysis.explorer_move")}</th>
                                    <th scope="col" class="num">{i18n::t(&lang, "analysis.explorer_games")}</th>
                                    <th scope="col">{i18n::t(&lang, "analysis.explorer_wdl")}</th>
                                </tr></thead>
                                <tbody>
                                    {ex.continuations.into_iter().map(|c| {
                                        let total = (c.white + c.draw + c.black).max(1) as f64;
                                        let pct = |x: i64| (x as f64 * 100.0 / total).round();
                                        let (w, d, b) = (pct(c.white), pct(c.draw), pct(c.black));
                                        let uci = c.uci.clone();
                                        let label = format!("{} {}: {w}% / {d}% / {b}%", c.san, c.games);
                                        view! {
                                            <tr data-explorer-move=c.uci.clone()>
                                                <td>
                                                    <button type="button" class="explorer-move" aria-label=label
                                                        on:click=move |_| {
                                                            play_uci.set(Some(uci.clone()));
                                                        }>{c.san}</button>
                                                </td>
                                                <td class="num">{c.games}</td>
                                                <td>
                                                    <div class="wdl" aria-hidden="true">
                                                        <i class="w" style=format!("width:{w}%")>{(w >= 12.0).then(|| format!("{w}%"))}</i>
                                                        <i class="d" style=format!("width:{d}%")>{(d >= 12.0).then(|| format!("{d}%"))}</i>
                                                        <i class="b" style=format!("width:{b}%")>{(b >= 12.0).then(|| format!("{b}%"))}</i>
                                                    </div>
                                                </td>
                                            </tr>
                                        }
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }.into_any()
                    }
                }}
            </div>
        }
    };
    // Opens the selected Library game in a review tab, from the simple and the Tools pane.
    let review_button = move || {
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
                        let first = white_first();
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
                    {review_button}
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
                {explorer_pane}
                <div class="an-pane" data-pane="tools" hidden=move || pane.get() != "tools">
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.move_classification")}</div>
                <div class="row-btns">
                    {review_button}
                    <button on:click=export_report disabled=move || report.get().is_none()>
                        {move || i18n::t(&language.get(), "analysis.export_report")}
                    </button>
                    <button on:click=annotate_game disabled=move || annotating.get() || report.get().is_none()>
                        {move || i18n::t(&language.get(), "analysis.annotate")}
                    </button>
                    <button on:click=classify disabled=move || reporting.get() || variant_only.get()>
                        {move || {
                            if reporting.get() {
                                i18n::t(&language.get(), "analysis.classifying")
                            } else {
                                i18n::t(&language.get(), "analysis.classify")
                            }
                        }}
                    </button>
                    <a
                        class="link"
                        href=move || {
                            selected_game_id.get().map(api::game_pgn_url).unwrap_or_default()
                        }
                        download=move || {
                            let title = selected_title.get();
                            let name: String = title
                                .chars()
                                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                                .collect();
                            format!("{name}.pgn")
                        }
                        target="_blank"
                        rel="noopener"
                    >
                        {move || i18n::t(&language.get(), "db.save_pgn")}
                    </a>
                    <button on:click=delete_current>{move || i18n::t(&language.get(), "common.delete")}</button>
                </div>
                <div class="row-btns">
                    <select
                        prop:value=move || add_collection.get().to_string()
                        on:change=move |ev| {
                            add_collection.set(event_target_value(&ev).parse().unwrap_or(0))
                        }
                    >
                        <option value="0">{move || i18n::t(&language.get(), "db.add_to_collection")}</option>
                        {move || {
                            collections
                                .get()
                                .into_iter()
                                .map(|c| {
                                    view! {
                                        <option value=c.id.to_string()>{c.name.clone()}</option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    <button on:click=add_game_to_collection>{move || i18n::t(&language.get(), "common.add")}</button>
                </div>
                {move || {
                    report
                        .get()
                        .map(|r| {
                            let n = r.moves.len().max(2) as f64;
                            // White's chances after each move, so the line reads one way.
                            let points = crate::review::white_series(&r, white_first())
                                .into_iter()
                                .skip(1)
                                .enumerate()
                                .map(|(i, win)| {
                                    let x = i as f64 * (400.0 / (n - 1.0));
                                    let y = 100.0 - win;
                                    format!("{x:.1},{y:.1}")
                                })
                                .collect::<Vec<_>>()
                                .join(" ");
                            view! {
                                <div class="report">
                                    <div class="acc">
                                        {format!(
                                            "White {:.1}% · Black {:.1}%",
                                            r.white_accuracy.unwrap_or(0.0),
                                            r.black_accuracy.unwrap_or(0.0),
                                        )}
                                    </div>
                                    <div class="muted">
                                        {format!(
                                            "Lichess — inacc {} · mistakes {} · blunders {}",
                                            r.lichess_counts.inaccuracy,
                                            r.lichess_counts.mistake,
                                            r.lichess_counts.blunder,
                                        )}
                                    </div>
                                    <div class="muted">
                                        {format!(
                                            "Expected points — inacc {} · mistakes {} · blunders {}",
                                            r.expected_points_counts.inaccuracy,
                                            r.expected_points_counts.mistake,
                                            r.expected_points_counts.blunder,
                                        )}
                                    </div>
                                    <svg class="spark" viewBox="0 0 400 100" preserveAspectRatio="none">
                                        <polyline points=points fill="none" stroke-width="2"></polyline>
                                    </svg>
                                    <div class="mv-list">
                                        {r
                                            .moves
                                            .iter()
                                            .map(|m| {
                                                view! {
                                                    <span class=format!("mv {}", m.lichess)>{m.san.clone()}</span>
                                                }
                                            })
                                            .collect_view()}
                                    </div>
                                </div>
                            }
                        })
                }}
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.tree")}</div>
                {tree_nodes}
                <div class="row-btns">
                    <button on:click=delete_tree_from_here disabled=move || variant_only.get()>
                        {move || i18n::t(&language.get(), "analysis.delete_from")}
                    </button>
                    <button on:click=promote_selected disabled=move || variant_only.get()>
                        {move || i18n::t(&language.get(), "analysis.promote")}
                    </button>
                    <label class="checkline">
                        <input
                            type="checkbox"
                            prop:checked=move || record_moves.get()
                            disabled=move || variant_only.get()
                            on:change=move |ev| record_moves.set(event_target_checked(&ev))
                        />
                        {move || i18n::t(&language.get(), "analysis.record_moves")}
                    </label>
                </div>
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.assistant")}</div>
                <div class="row-btns">
                    <button on:click=move |_| dock.set("ai".into())>{move || i18n::t(&language.get(), "analysis.ai_chat")}</button>
                    <button on:click=move |_| dock.set("console".into())>{move || i18n::t(&language.get(), "analysis.engine_console")}</button>
                </div>
                <div class="muted">
                    {move || i18n::t(&language.get(), "analysis.assistant_hint")}
                </div>
                </div>
                <div class="an-pane" data-pane="notes" hidden=move || pane.get() != "notes">
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.game_tags")}</div>
                <div class="row-btns">
                    <button on:click=move |_| show_tags.update(|v| *v = !*v)>
                        {move || {
                            if show_tags.get() {
                                i18n::t(&language.get(), "db.hide_tags")
                            } else {
                                i18n::t(&language.get(), "db.edit_tags")
                            }
                        }}
                    </button>
                    <span class="muted">{move || game_detail.get().map(|d| d.event.unwrap_or_default()).unwrap_or_default()}</span>
                </div>
                {move || {
                    show_tags
                        .get()
                        .then(|| {
                            view! {
                                <div class="tag-form">
                                    <label>{move || i18n::t(&language.get(), "db.event")}<input type="text" prop:value=move || tag_event.get() on:input=move |ev| tag_event.set(event_target_value(&ev))/></label>
                                    <label>"Site"<input type="text" prop:value=move || tag_site.get() on:input=move |ev| tag_site.set(event_target_value(&ev))/></label>
                                    <label>{move || i18n::t(&language.get(), "db.date")}<input type="text" placeholder="YYYY.MM.DD" prop:value=move || tag_date.get() on:input=move |ev| tag_date.set(event_target_value(&ev))/></label>
                                    <label>"Round"<input type="text" prop:value=move || tag_round.get() on:input=move |ev| tag_round.set(event_target_value(&ev))/></label>
                                    <label>"White"<input type="text" prop:value=move || tag_white.get() on:input=move |ev| tag_white.set(event_target_value(&ev))/></label>
                                    <label>"Black"<input type="text" prop:value=move || tag_black.get() on:input=move |ev| tag_black.set(event_target_value(&ev))/></label>
                                    <label>"Result"<input type="text" prop:value=move || tag_result.get() on:input=move |ev| tag_result.set(event_target_value(&ev))/></label>
                                    <label>"WhiteElo"<input type="text" prop:value=move || tag_white_elo.get() on:input=move |ev| tag_white_elo.set(event_target_value(&ev))/></label>
                                    <label>"BlackElo"<input type="text" prop:value=move || tag_black_elo.get() on:input=move |ev| tag_black_elo.set(event_target_value(&ev))/></label>
                                    <label>"TimeControl"<input type="text" prop:value=move || tag_time_control.get() on:input=move |ev| tag_time_control.set(event_target_value(&ev))/></label>
                                    <button on:click=save_tags>{move || i18n::t(&language.get(), "db.save_tags")}</button>
                                </div>
                            }
                        })
                }}
                </div>
                <div class="an-pane" data-pane="tools" hidden=move || pane.get() != "tools">
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.board_editor")}</div>
                <div class="row-btns">
                    <button on:click=open_editor>
                        {move || if editor_open.get() {
                            i18n::t(&language.get(), "editor.close")
                        } else {
                            i18n::t(&language.get(), "analysis.edit_position")
                        }}
                    </button>
                </div>
                {move || {
                    editor_open
                        .get()
                        .then(|| {
                            let palette = editor_palette.get();
                            let options = ['K', 'Q', 'R', 'B', 'N', 'P', 'k', 'q', 'r', 'b', 'n', 'p'];
                            view! {
                                <div class="editor">
                                    <div class="editor-palette">
                                        {options
                                            .into_iter()
                                            .map(|ch| {
                                                let cls = if palette == Some(ch) { "palette-btn active" } else { "palette-btn" };
                                                view! {
                                                    <button
                                                        class=cls
                                                        on:click=move |_| editor_palette.set(Some(ch))
                                                    >
                                                        {piece_glyph(ch)}
                                                    </button>
                                                }
                                            })
                                            .collect_view()}
                                        <button
                                            class=if palette.is_none() { "palette-btn active" } else { "palette-btn" }
                                            on:click=move |_| editor_palette.set(None)
                                        >
                                            "⌫"
                                        </button>
                                    </div>
                                    <div class="editor-grid">
                                        {move || {
                                            let pieces = editor_pieces.get();
                                            (0..64)
                                                .map(|display| {
                                                    let rank = 7 - display / 8;
                                                    let file = display % 8;
                                                    let idx = rank * 8 + file;
                                                    let ch = pieces[idx];
                                                    let cls = format!(
                                                        "edit-sq {} {}",
                                                        if (display / 8 + display % 8) % 2 == 0 { "light" } else { "dark" },
                                                        ch.map(|c| if c.is_ascii_uppercase() { "white" } else { "black" }).unwrap_or(""),
                                                    );
                                                    view! {
                                                        <button
                                                            class=cls
                                                            data-edit-square=index_to_name(idx)
                                                            on:click=move |_| {
                                                                let piece = editor_palette.get_untracked();
                                                                editor_pieces.update(|v| v[idx] = piece);
                                                            }
                                                        >
                                                            {ch.map(piece_glyph).unwrap_or("·")}
                                                        </button>
                                                    }
                                                })
                                                .collect_view()
                                        }}
                                    </div>
                                    <div class="editor-fields">
                                        <label>"Turn"<input type="text" prop:value=move || editor_turn.get() on:input=move |ev| editor_turn.set(event_target_value(&ev))/></label>
                                        <label>{move || i18n::t(&language.get(), "editor.castling")}<input type="text" prop:value=move || editor_castling.get() on:input=move |ev| editor_castling.set(event_target_value(&ev))/></label>
                                        <label>{move || i18n::t(&language.get(), "editor.en_passant")}<input type="text" prop:value=move || editor_ep.get() on:input=move |ev| editor_ep.set(event_target_value(&ev))/></label>
                                        <label class="checkline">
                                            {move || i18n::t(&language.get(), "settings.scan_image")}
                                            <input
                                                type="file"
                                                accept="image/*"
                                                on:change=scan_image
                                            />
                                        </label>
                                        <label>
                                            {move || i18n::t(&language.get(), "db.variant")}
                                            <select
                                                prop:value=move || editor_variant.get()
                                                on:change=move |ev| editor_variant.set(event_target_value(&ev))
                                            >
                                                {VARIANTS
                                                    .into_iter()
                                                    .map(|(value, label)| view! { <option value=value>{label}</option> })
                                                    .collect_view()}
                                            </select>
                                        </label>
                                    </div>
                                    <div class="row-btns">
                                        <button on:click=move |_| {
                                            editor_pieces.update(|pieces| {
                                                for rank in 0..4 {
                                                    for file in 0..8 {
                                                        pieces.swap(rank * 8 + file, (7 - rank) * 8 + file);
                                                    }
                                                }
                                            });
                                        }>{move || i18n::t(&language.get(), "editor.flip_ranks")}</button>
                                        <button on:click=move |_| {
                                            editor_pieces.update(|pieces| {
                                                for rank in 0..8 {
                                                    for file in 0..4 {
                                                        pieces.swap(rank * 8 + file, rank * 8 + (7 - file));
                                                    }
                                                }
                                            });
                                        }>{move || i18n::t(&language.get(), "editor.flip_files")}</button>
                                        <button on:click=move |_| {
                                            editor_pieces.update(|pieces| {
                                                pieces.reverse();
                                            });
                                        }>{move || i18n::t(&language.get(), "editor.rotate")}</button>
                                    </div>
                                    <button on:click=apply_editor>{move || i18n::t(&language.get(), "editor.use_position")}</button>
                                    <div class="muted">{move || vision_msg.get()}</div>
                                </div>
                            }
                        })
                }}
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.edit_moves")}</div>
                <div class="row-btns">
                    <button
                        disabled=move || selected_game_id.get().is_none()
                        on:click=move |_| {
                            let Some(id) = selected_game_id.get_untracked() else { return };
                            if edit_moves_for.get_untracked() == Some(id) {
                                edit_moves_for.set(None);
                                return;
                            }
                            edit_moves_for.set(Some(id));
                            moves_text.set(String::new());
                            let status = ctx.shell.status;
                            // Outlives the view: the box and its text are app state, and a box
                            // left open without its game's text would save nothing useful.
                            spawn_detached(async move {
                                let loaded = api::game_pgn_text(id).await;
                                // Only into the box still open for this game.
                                if edit_moves_for.get_untracked() != Some(id) {
                                    return;
                                }
                                match loaded {
                                    Ok(text) => moves_text.set(text),
                                    Err(error) => status.set(error),
                                }
                            });
                        }
                    >
                        {move || if moves_box_open() {
                            i18n::t(&language.get(), "editor.close")
                        } else {
                            i18n::t(&language.get(), "analysis.edit_moves")
                        }}
                    </button>
                    // The cut is made on the main line at the board's ply, which
                    // inside a variation names another move.
                    <button on:click=truncate_moves
                        disabled=move || variant_only.get() || tree_current.get().contains('~')>
                        {move || i18n::t(&language.get(), "analysis.keep_up")}
                    </button>
                </div>
                {move || {
                    moves_box_open()
                        .then(|| {
                            view! {
                                <div class="pgn-box">
                                    <textarea
                                        placeholder="1. e4 e5 2. Nf3 (2. Bc4 Nf6) …"
                                        prop:value=move || moves_text.get()
                                        readonly=move || variant_only.get()
                                        on:input=move |ev| moves_text.set(event_target_value(&ev))
                                    ></textarea>
                                    <button on:click=apply_moves disabled=move || variant_only.get()>{move || i18n::t(&language.get(), "analysis.save_moves")}</button>
                                </div>
                            }
                        })
                }}
                <div class="panel-sub">{move || i18n::t(&language.get(), "openings.repertoire")}</div>
                <div class="row-btns">
                    <select
                        prop:value=move || analysis_rep.get().to_string()
                        on:change=move |ev| {
                            analysis_rep.set(event_target_value(&ev).parse().unwrap_or(0))
                        }
                    >
                        <option value="0">{move || i18n::t(&language.get(), "analysis.add_line_to")}</option>
                        {move || {
                            reps
                                .get()
                                .into_iter()
                                .map(|r| {
                                    view! {
                                        <option value=r.id.to_string()>
                                            {format!("{} ({})", r.name, r.color)}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    <button on:click=add_line_to_repertoire>
                        {move || i18n::t(&language.get(), "analysis.add_line")}
                    </button>
                    <button on:click=add_game_to_repertoire>
                        {move || i18n::t(&language.get(), "analysis.add_game")}
                    </button>
                </div>
                </div>
                <div class="an-pane" data-pane="notes" hidden=move || pane.get() != "notes">
                <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.annotation")}</div>
                <div class="ann-editor">
                    <input
                        type="text"
                        placeholder=move || i18n::t(&language.get(), "analysis.comment_ph")
                        prop:value=move || ann_text.get()
                        on:input=move |ev| ann_text.set(event_target_value(&ev))
                    />
                    <select
                        prop:value=move || ann_nag.get().to_string()
                        on:change=move |ev| ann_nag.set(event_target_value(&ev).parse().unwrap_or(0))
                    >
                        <option value="0">"—"</option>
                        <option value="1">"!"</option>
                        <option value="2">"?"</option>
                        <option value="3">"!!"</option>
                        <option value="4">"??"</option>
                        <option value="5">"!?"</option>
                        <option value="6">"?!"</option>
                    </select>
                    <button on:click=save_annotation>{move || i18n::t(&language.get(), "common.save")}</button>
                </div>
                </div>
                </div>
            </aside>
            {move || {
                let kind = dock.get();
                if kind.is_empty() {
                    return None;
                }
                let ai = view! {
                    <div class="dock-body">
                        <div class="chat-messages" aria-live="polite">
                            {move || {
                                chat_messages
                                    .get()
                                    .into_iter()
                                    .map(|(role, text)| {
                                        view! {
                                            <div class=format!("chat-msg {role}")>{text}</div>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </div>
                        {move || {
                            let tools = chat_tools.get();
                            (!tools.is_empty()).then(|| view! {
                                <div class="chat-tools">
                                    {tools
                                        .into_iter()
                                        .map(|tool| view! { <span class="tool-chip">{tool}</span> })
                                        .collect_view()}
                                </div>
                            })
                        }}
                        <div class="row-btns">
                            <button on:click=move |_| {
                                chat_text.set(i18n::t(&language.get(), "analysis.prompt_analyse").into());
                                send_chat();
                            }>{move || i18n::t(&language.get(), "analysis.analyse")}</button>
                            <button on:click=move |_| {
                                chat_text.set(i18n::t(&language.get(), "analysis.prompt_plan").into());
                                send_chat();
                            }>{move || i18n::t(&language.get(), "analysis.explain")}</button>
                            <button on:click=move |_| ai_shapes.set(Vec::new())>{move || i18n::t(&language.get(), "analysis.clear_arrows")}</button>
                        </div>
                        <div class="chat-input">
                            <textarea
                                placeholder=move || i18n::t(&language.get(), "analysis.ask_hint")
                                prop:value=move || chat_text.get()
                                on:input=move |ev| chat_text.set(event_target_value(&ev))
                            ></textarea>
                            <button on:click=move |_| send_chat()>{move || i18n::t(&language.get(), "analysis.send")}</button>
                        </div>
                    </div>
                }
                .into_any();
                let console = view! {
                    <div class="dock-body">
                        <div class="engine-fields">
                            <label>
                                {move || i18n::t(&language.get(), "settings.engine")}
                                <select
                                    prop:value=move || console_path.get()
                                    on:change=move |ev| console_path.set(event_target_value(&ev))
                                >
                                    {move || {
                                        engines
                                            .get()
                                            .into_iter()
                                            .map(|engine| {
                                                view! {
                                                    <option value=engine.path.clone()>
                                                        {format!("{} — {}", engine.name, engine.path)}
                                                    </option>
                                                }
                                            })
                                            .collect_view()
                                    }}
                                </select>
                            </label>
                            <div class="row-btns">
                                <button on:click=console_start disabled=move || console_running.get()>
                                    {move || i18n::t(&language.get(), "common.start")}
                                </button>
                                <button on:click=console_stop disabled=move || !console_running.get()>
                                    {move || i18n::t(&language.get(), "practice.stop")}
                                </button>
                                <span class="status">
                                    {move || {
                                        if console_running.get() {
                                            console_name.get()
                                        } else {
                                            "stopped".to_owned()
                                        }
                                    }}
                                </span>
                            </div>
                        </div>
                        <pre class="console-log">{move || console_log.get().join("\n")}</pre>
                        <div class="chat-input">
                            <input
                                type="text"
                                placeholder=move || i18n::t(&language.get(), "analysis.uci_hint")
                                prop:value=move || console_cmd.get()
                                on:input=move |ev| console_cmd.set(event_target_value(&ev))
                                on:keydown=move |ev| {
                                    if ev.key() == "Enter" {
                                        console_send();
                                    }
                                }
                            />
                            <button on:click=move |_| console_send() disabled=move || console_busy.get()>
                                {move || i18n::t(&language.get(), "analysis.send")}
                            </button>
                        </div>
                    </div>
                }
                .into_any();
                Some(view! {
                    <div class="engine-dock">
                        <div class="dock-head">
                            <div class="dock-tabs">
                                <button
                                    class=if kind == "ai" { "dock-tab active" } else { "dock-tab" }
                                    on:click=move |_| dock.set("ai".into())
                                >
                                    {move || i18n::t(&language.get(), "analysis.ai")}
                                </button>
                                <button
                                    class=if kind == "console" { "dock-tab active" } else { "dock-tab" }
                                    on:click=move |_| dock.set("console".into())
                                >
                                    {move || i18n::t(&language.get(), "analysis.console")}
                                </button>
                            </div>
                            <button
                                class="dock-close"
                                aria-label={move || i18n::t(&language.get(), "analysis.close_panel")}
                                on:click=move |_| dock.set(String::new())
                            >
                                "×"
                            </button>
                        </div>
                        {if kind == "ai" { ai } else { console }}
                    </div>
                })
            }}
        </section>
    }
    .into_any()
}

/// The move tree: the main line and its variations, each a button that
/// selects its node.
fn tree_nodes(s: AppState) -> impl Fn() -> AnyView + Copy + 'static {
    let AnalysisState {
        ann_ply,
        annotations,
        game_detail,
        goto_sig,
        report,
        selected_moves,
        selected_pgn,
        tree_current,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let SettingsState { language, .. } = s.settings;
    let select_node = crate::handlers::select_node(s);
    move || {
        let detail = game_detail.get();
        let start_fen = detail.as_ref().map(|d| d.fen.clone()).unwrap_or_default();
        let mut items = detail
            .as_ref()
            .and_then(|d| d.movetext.as_deref())
            .map(|json| tree_items(&api::parse_movetext(json)))
            .unwrap_or_default();
        if items.is_empty() {
            items = plain_items(&selected_moves.get());
        }
        let current = tree_current.get();
        let labels: std::collections::BTreeMap<usize, api::MoveLabel> = report
            .get()
            .map(|r| r.moves.iter().map(|m| (m.ply, m.lichess)).collect())
            .unwrap_or_default();
        let anns = annotations.get();
        let start_cls = if current.is_empty() {
            "tnode current"
        } else {
            "tnode"
        };
        let rows = items
            .into_iter()
            .map(|item| {
                let label = if item.depth == 0 {
                    labels.get(&item.ply).copied().unwrap_or_default()
                } else {
                    api::MoveLabel::default()
                };
                let ann = find_annotation(&anns, &item.path, item.ply as i64);
                let marked = ann
                    .map(|a| {
                        a.comment.is_some()
                            || a.nag.unwrap_or(0) != 0
                            || a.shapes.as_deref().map(|s| s.len() > 2).unwrap_or(false)
                    })
                    .unwrap_or(false);
                let cls = format!(
                    "tnode {}{}{}",
                    if current == item.path { "current " } else { "" },
                    label,
                    if item.depth > 0 { " variation" } else { "" },
                );
                let prefix = format!("{} ", crate::review::move_number(item.ply, &start_fen));
                let text = if marked {
                    format!("{prefix}{} •", item.san)
                } else {
                    format!("{prefix}{}", item.san)
                };
                let clock = item.clock.clone();
                let style = if item.depth > 0 {
                    Some(format!("margin-left:{}px", 10 + item.depth * 14))
                } else {
                    None
                };
                let clicked = item.clone();
                view! {
                    <button class=cls style=style on:click=move |_| select_node(clicked.clone())>
                        {text}
                        {clock.map(|c| view! { <span class="clock">{c}</span> })}
                    </button>
                }
            })
            .collect_view();
        view! {
            <div class="tree">
                <button
                    class=start_cls
                    on:click=move |_| {
                        tree_current.set(String::new());
                        ann_ply.set(0);
                        tree_ply.set(0);
                        if variant_only.get_untracked() {
                            return;
                        }
                        let full = game_detail
                            .with_untracked(|d| d.as_ref().map(crate::model::game_pgn))
                            .unwrap_or_default();
                        if !full.is_empty() {
                            selected_pgn.set(full);
                        }
                        goto_sig.set(Some(0));
                    }
                >
                    {move || i18n::t(&language.get(), "common.start")}
                </button>
                {rows}
            </div>
        }
        .into_any()
    }
}
