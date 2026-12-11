//! Analysis handlers: engine lines, the move tree, annotations, repertoire, editor, tablebase.

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::model::*;
use crate::views::AppState;
use crate::{api, i18n};
use leptos::ev::MouseEvent;

pub(crate) fn run_analysis(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        analysis,
        analyzing,
        evals,
        settings_depth,
        status,
        ..
    } = s;
    move |_| {
        let position = analysis_position.get_untracked();
        if position.fen.is_empty() || analyzing.get_untracked() {
            return;
        }
        analyzing.set(true);
        spawn_local(async move {
            let depth = settings_depth.get_untracked();
            match api::analyze(&position.fen, depth, &position.variant).await {
                Ok(a) if analysis_position.get_untracked() == position => {
                    let ply = position.ply as i64;
                    let row = api::EvalRow {
                        ply,
                        depth: a.depth,
                        cp: a.score_cp,
                        mate: a.mate,
                    };
                    evals.update(|v| match v.iter_mut().find(|r| r.ply == ply) {
                        Some(slot) => *slot = row,
                        None => {
                            v.push(row);
                            v.sort_by_key(|r| r.ply);
                        }
                    });
                    analysis.set(Some(a));
                }
                Err(e) if analysis_position.get_untracked() == position => status.set(e),
                _ => {}
            }
            analyzing.set(false);
        });
    }
}

pub(crate) fn add_line_to_repertoire(
    s: AppState,
) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        analysis_rep,
        game_detail,
        language,
        reps,
        status,
        tree_current,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        let Some(repertoire) = Some(analysis_rep.get()).filter(|id| *id > 0) else {
            status.set(i18n::t(&language.get(), "status.m03").into());
            return;
        };
        let Some(detail) = game_detail.get() else {
            return;
        };
        let path = tree_current.get();
        let items = detail
            .movetext
            .as_deref()
            .map(|json| tree_items(&api::parse_movetext(json)))
            .unwrap_or_default();
        let line = if path.is_empty() {
            Vec::new()
        } else {
            items
                .into_iter()
                .find(|item| item.path == path)
                .map(|item| item.line)
                .unwrap_or_default()
        };
        if line.is_empty() {
            status.set(i18n::t(&language.get(), "status.m25").into());
            return;
        }
        let pgn = line_pgn(
            &detail.fen,
            &line,
            detail.variant.as_deref().unwrap_or("standard"),
        );
        spawn_local(async move {
            match api::import_repertoire_pgn(repertoire, &pgn).await {
                Ok(n) => {
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d11",
                        &[("n", n.to_string())],
                    ));
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn adopt_detail(s: AppState) -> impl Fn(api::GameDetail) + Copy + 'static {
    let AppState {
        ann_ply,
        annotations,
        edit_moves_open,
        evals,
        game_detail,
        goto_seq,
        goto_sig,
        load_fen_sig,
        play_uci,
        selected_moves,
        selected_pgn,
        selected_title,
        selected_game_id,
        tree_current,
        tree_ply,
        ..
    } = s;
    move |d: api::GameDetail| {
        // A tree edit's answer for a game you have since left is not this
        // game's tree: adopting it would show A's moves on B and send B's id
        // with A's paths on the next edit.
        if selected_game_id.get_untracked() != Some(d.id) {
            return;
        }
        let sans: Vec<String> = d.moves.split_whitespace().map(str::to_owned).collect();
        selected_pgn.set(line_pgn(
            &d.fen,
            &sans,
            d.variant.as_deref().unwrap_or("standard"),
        ));
        selected_moves.set(sans);
        selected_title.set(format!("{} vs {} · {}", d.white, d.black, d.result));
        game_detail.set(Some(d));
        evals.set(Vec::new());
        annotations.set(Vec::new());
        tree_current.set(String::new());
        tree_ply.set(0);
        ann_ply.set(0);
        load_fen_sig.set(None);
        play_uci.set(None);
        let seq = goto_seq.get_untracked() + 1;
        goto_seq.set(seq);
        goto_sig.set(Some((seq, 0)));
        edit_moves_open.set(false);
    }
}

pub(crate) fn apply_moves(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        language,
        moves_text,
        selected_game_id,
        status,
        ..
    } = s;
    let adopt_detail = crate::handlers::adopt_detail(s);
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let pgn = moves_text.get();
        spawn_local(async move {
            match api::update_tree(id, &pgn).await {
                Ok(d) => {
                    adopt_detail(d);
                    status.set(i18n::t(&language.get(), "status.m29").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn delete_tree_from_here(
    s: AppState,
) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        language,
        selected_game_id,
        status,
        tree_current,
        ..
    } = s;
    let adopt_detail = crate::handlers::adopt_detail(s);
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let path = tree_current.get();
        if path.is_empty() {
            status.set(i18n::t(&language.get(), "status.m24").into());
            return;
        }
        spawn_local(async move {
            match api::delete_tree_node(id, &path).await {
                Ok(d) => {
                    adopt_detail(d);
                    status.set(i18n::t(&language.get(), "status.m12").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn promote_selected(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        language,
        selected_game_id,
        status,
        tree_current,
        ..
    } = s;
    let adopt_detail = crate::handlers::adopt_detail(s);
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let path = tree_current.get();
        if !path.contains('~') {
            status.set(i18n::t(&language.get(), "status.m26").into());
            return;
        }
        spawn_local(async move {
            match api::promote_variation(id, &path).await {
                Ok(d) => {
                    adopt_detail(d);
                    status.set(i18n::t(&language.get(), "status.m31").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn truncate_moves(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        language,
        selected_game_id,
        status,
        tree_ply,
        ..
    } = s;
    let adopt_detail = crate::handlers::adopt_detail(s);
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let ply = tree_ply.get();
        spawn_local(async move {
            match api::truncate_moves(id, ply).await {
                Ok(d) => {
                    adopt_detail(d);
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d12",
                        &[("ply", ply.to_string())],
                    ));
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn add_game_to_repertoire(
    s: AppState,
) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        analysis_rep,
        language,
        reps,
        selected_game_id,
        status,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        let Some(repertoire) = Some(analysis_rep.get()).filter(|id| *id > 0) else {
            status.set(i18n::t(&language.get(), "status.m03").into());
            return;
        };
        let Some(game) = selected_game_id.get() else {
            return;
        };
        spawn_local(async move {
            match api::import_repertoire_game(repertoire, game).await {
                Ok(n) => {
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d13",
                        &[("n", n.to_string())],
                    ));
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn fetch_lines(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        lines,
        settings_depth,
        status,
        ..
    } = s;
    move |_| {
        let position = analysis_position.get_untracked();
        if position.fen.is_empty() {
            return;
        }
        spawn_local(async move {
            let depth = settings_depth.get_untracked();
            match api::engine_lines(&position.fen, depth, 3, &position.variant).await {
                Ok(l) if analysis_position.get_untracked() == position => lines.set(l),
                Err(e) if analysis_position.get_untracked() == position => status.set(e),
                _ => {}
            }
        });
    }
}

pub(crate) fn fetch_engine_lines(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        engine_results,
        settings_depth,
        status,
        ..
    } = s;
    move |_| {
        let position = analysis_position.get_untracked();
        if position.fen.is_empty() {
            return;
        }
        engine_results.set(Vec::new());
        spawn_local(async move {
            let depth = settings_depth.get_untracked();
            match api::analyze_engines(&position.fen, depth, 3, &position.variant).await {
                Ok(list) if analysis_position.get_untracked() == position => {
                    engine_results.set(list)
                }
                Err(e) if analysis_position.get_untracked() == position => status.set(e),
                _ => {}
            }
        });
    }
}

pub(crate) fn save_annotation(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        ann_nag,
        ann_ply,
        ann_text,
        annotations,
        language,
        selected_game_id,
        shapes,
        status,
        tree_current,
        ..
    } = s;
    move |_| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let path = tree_current.get();
        let ply = ann_ply.get();
        let text = ann_text.get();
        let nag = ann_nag.get();
        let shapes_json = {
            let list = shapes.get();
            if list.is_empty() {
                None
            } else {
                serde_json::to_string(&list).ok()
            }
        };
        spawn_local(async move {
            let comment = if text.trim().is_empty() {
                None
            } else {
                Some(text)
            };
            let nag = if nag == 0 { None } else { Some(nag) };
            match api::add_annotation(id, ply, Some(path), comment, nag, shapes_json).await {
                Ok(()) => {
                    status.set(i18n::t(&language.get(), "status.m01").into());
                    if let Ok(a) = api::annotations(id).await
                        && selected_game_id.get_untracked() == Some(id)
                    {
                        annotations.set(a);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn select_node(s: AppState) -> impl Fn(TreeItem) + Copy + 'static {
    let AppState {
        ann_ply,
        clock_active,
        game_detail,
        goto_seq,
        goto_sig,
        language,
        selected_pgn,
        status,
        tree_current,
        tree_ply,
        variant_only,
        ..
    } = s;
    move |item: TreeItem| {
        tree_current.set(item.path.clone());
        ann_ply.set(item.ply as i64);
        tree_ply.set(item.ply);
        if variant_only.get_untracked() {
            status.set(i18n::t(&language.get(), "status.m30").into());
            return;
        }
        clock_active.set(false);
        if item.depth == 0 {
            let full = game_detail
                .get()
                .map(|d| {
                    let sans: Vec<String> = d.moves.split_whitespace().map(str::to_owned).collect();
                    line_pgn(&d.fen, &sans, d.variant.as_deref().unwrap_or("standard"))
                })
                .unwrap_or_default();
            if !full.is_empty() && full != selected_pgn.get_untracked() {
                selected_pgn.set(full);
            }
            let seq = goto_seq.get_untracked() + 1;
            goto_seq.set(seq);
            goto_sig.set(Some((seq, item.ply + 1)));
        } else {
            let fen = game_detail.get().map(|d| d.fen).unwrap_or_else(|| {
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into()
            });
            selected_pgn.set(line_pgn(
                &fen,
                &item.line,
                game_detail
                    .get()
                    .and_then(|d| d.variant)
                    .as_deref()
                    .unwrap_or("standard"),
            ));
            let seq = goto_seq.get_untracked() + 1;
            goto_seq.set(seq);
            goto_sig.set(Some((seq, item.line.len())));
        }
    }
}

pub(crate) fn tree_nodes(s: AppState) -> impl Fn() -> AnyView + Copy + 'static {
    let AppState {
        ann_ply,
        annotations,
        game_detail,
        goto_seq,
        goto_sig,
        language,
        report,
        selected_moves,
        selected_pgn,
        tree_current,
        tree_ply,
        variant_only,
        ..
    } = s;
    let select_node = crate::handlers::select_node(s);
    move || {
        let detail = game_detail.get();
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
                let number = item.ply / 2 + 1;
                let prefix = if item.ply % 2 == 0 {
                    format!("{number}. ")
                } else {
                    format!("{number}… ")
                };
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
                            .get()
                            .map(|d| {
                                let sans: Vec<String> = d
                                    .moves
                                    .split_whitespace()
                                    .map(str::to_owned)
                                    .collect();
                                line_pgn(&d.fen, &sans, d.variant.as_deref().unwrap_or("standard"))
                            })
                            .unwrap_or_default();
                        if !full.is_empty() {
                            selected_pgn.set(full);
                        }
                        let seq = goto_seq.get_untracked() + 1;
                        goto_seq.set(seq);
                        goto_sig.set(Some((seq, 0)));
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

pub(crate) fn open_editor(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        board_variant,
        editor_castling,
        editor_ep,
        editor_open,
        editor_pieces,
        editor_turn,
        editor_variant,
        fen,
        ..
    } = s;
    move |_| {
        if editor_open.get_untracked() {
            editor_open.set(false);
            return;
        }
        let position = fen.get_untracked();
        let fields: Vec<&str> = position.split_whitespace().collect();
        editor_pieces.set(pieces_from_fen(&position));
        editor_turn.set(fields.get(1).copied().unwrap_or("w").to_owned());
        editor_castling.set(fields.get(2).copied().unwrap_or("KQkq").to_owned());
        editor_ep.set(fields.get(3).copied().unwrap_or("-").to_owned());
        editor_variant.set(board_variant.get_untracked());
        editor_open.set(true);
    }
}

pub(crate) fn apply_editor(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        editor_castling,
        editor_ep,
        editor_open,
        editor_pieces,
        editor_turn,
        editor_variant,
        load_fen_sig,
        load_seq,
        play_uci,
        thinking,
        vision_msg,
        vs_engine,
        ..
    } = s;
    move |_| {
        let position = fen_from_editor(
            &editor_pieces.get_untracked(),
            &editor_turn.get_untracked(),
            &editor_castling.get_untracked(),
            &editor_ep.get_untracked(),
        );
        let variant = editor_variant.get_untracked();
        let mut candidate = brick_chess::Widget::new();
        let mut events = candidate.apply(brick_chess::Command::SetVariant {
            variant: variant.clone(),
        });
        events.extend(candidate.apply(brick_chess::Command::LoadFen {
            fen: position.clone(),
        }));
        if let Some(brick_chess::Event::Error { detail, .. }) = events
            .iter()
            .find(|event| matches!(event, brick_chess::Event::Error { .. }))
        {
            vision_msg.set(detail.clone());
            return;
        }
        let seq = load_seq.get_untracked() + 1;
        load_seq.set(seq);
        load_fen_sig.set(Some((seq, position, variant)));
        vs_engine.set(false);
        play_uci.set(None);
        thinking.set(false);
        editor_open.set(false);
    }
}

pub(crate) fn probe_tablebase(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        language,
        tb_result,
        tb_status,
        ..
    } = s;
    move |_| {
        let position = analysis_position.get_untracked();
        if position.fen.is_empty() {
            return;
        }
        tb_status.set(i18n::t(&language.get(), "status.m20").into());
        tb_result.set(None);
        spawn_local(async move {
            match api::tablebase(&position.fen, &position.variant).await {
                Ok(t) if analysis_position.get_untracked() == position => {
                    tb_status.set(String::new());
                    tb_result.set(Some(t));
                }
                Err(e) if analysis_position.get_untracked() == position => tb_status.set(e),
                _ => {}
            }
        });
    }
}

pub(crate) fn fetch_cloud(
    s: AppState,
    analysis_position: Memo<AnalysisPosition>,
) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        cloud,
        language,
        status,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        let position = analysis_position.get_untracked();
        if position.fen.trim().is_empty() {
            status.set(i18n::t(&language.get(), "status.m14").into());
            return;
        }
        status.set(i18n::t(&language.get(), "status.m02").into());
        spawn_local(async move {
            match api::cloud_eval(&position.fen).await {
                Ok(result) if analysis_position.get_untracked() == position => {
                    if result.available {
                        status.set(i18n::tf(
                            &language.get(),
                            "status.d14",
                            &[("depth", result.depth.unwrap_or(0).to_string())],
                        ));
                    } else {
                        status.set(i18n::t(&language.get(), "status.m13").into());
                    }
                    cloud.set(Some(result));
                }
                Err(error) if analysis_position.get_untracked() == position => status.set(error),
                _ => {}
            }
        });
    }
}
