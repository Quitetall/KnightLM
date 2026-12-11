//! Analysis handlers: engine lines, the move tree, annotations, repertoire, editor, tablebase.

use crate::latest::spawn_detached;
use leptos::prelude::*;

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
        spawn_detached(async move {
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
        let pgn = line_pgn(&detail.fen, &line, detail.variant_name());
        spawn_detached(async move {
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
        edit_moves_for,
        evals,
        game_detail,
        goto_sig,
        load_fen_sig,
        play_uci,
        selected_moves,
        selected_pgn,
        selected_game_id,
        tree_current,
        tree_ply,
        ..
    } = s;
    move |d: api::GameDetail| {
        // A tree edit's answer for a game you have since left is not this
        // game's tree: adopting it would show A's moves on B and send B's id
        // with A's paths on the next edit.
        let id = d.id;
        if selected_game_id.get_untracked() != Some(id) {
            return;
        }
        selected_pgn.set(crate::model::game_pgn(&d));
        selected_moves.set(d.sans());
        game_detail.set(Some(d));
        evals.set(Vec::new());
        annotations.set(Vec::new());
        tree_current.set(String::new());
        tree_ply.set(0);
        ann_ply.set(0);
        load_fen_sig.set(None);
        play_uci.set(None);
        goto_sig.set(Some(0));
        edit_moves_for.set(None);
        // The server keeps the notes on the moves an edit left in place.
        spawn_detached(async move {
            if let Ok(list) = api::annotations(id).await
                && selected_game_id.get_untracked() == Some(id)
            {
                annotations.set(list);
            }
        });
    }
}

/// One move-tree edit of the open game: adopt the answer, say `done`, and
/// refresh the Library list.
fn tree_edit(
    s: AppState,
    edit: impl std::future::Future<Output = Result<api::GameDetail, String>> + 'static,
    done: impl FnOnce(&str) -> String + 'static,
) {
    let AppState {
        language, status, ..
    } = s;
    let adopt_detail = adopt_detail(s);
    let reload = crate::handlers::reload(s);
    spawn_detached(async move {
        match edit.await {
            Ok(d) => {
                adopt_detail(d);
                status.set(done(&language.get_untracked()));
                reload();
            }
            Err(e) => status.set(e),
        }
    });
}

pub(crate) fn apply_moves(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        edit_moves_for,
        moves_text,
        selected_game_id,
        ..
    } = s;
    move |_| {
        // The box holds the moves of the game it was opened for, and only
        // that game's.
        let Some(id) = selected_game_id
            .get_untracked()
            .filter(|id| edit_moves_for.get_untracked() == Some(*id))
        else {
            return;
        };
        let pgn = moves_text.get_untracked();
        tree_edit(s, async move { api::update_tree(id, &pgn).await }, |lang| {
            i18n::t(lang, "status.m29").into()
        });
    }
}

pub(crate) fn delete_tree_from_here(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        language,
        selected_game_id,
        status,
        tree_current,
        ..
    } = s;
    move |_| {
        let Some(id) = selected_game_id.get_untracked() else {
            return;
        };
        let path = tree_current.get_untracked();
        if path.is_empty() {
            status.set(i18n::t(&language.get_untracked(), "status.m24").into());
            return;
        }
        tree_edit(
            s,
            async move { api::delete_tree_node(id, &path).await },
            |lang| i18n::t(lang, "status.m12").into(),
        );
    }
}

pub(crate) fn promote_selected(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        language,
        selected_game_id,
        status,
        tree_current,
        ..
    } = s;
    move |_| {
        let Some(id) = selected_game_id.get_untracked() else {
            return;
        };
        let path = tree_current.get_untracked();
        if !path.contains('~') {
            status.set(i18n::t(&language.get_untracked(), "status.m26").into());
            return;
        }
        tree_edit(
            s,
            async move { api::promote_variation(id, &path).await },
            |lang| i18n::t(lang, "status.m31").into(),
        );
    }
}

pub(crate) fn truncate_moves(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        selected_game_id,
        tree_current,
        tree_ply,
        ..
    } = s;
    move |_| {
        let Some(id) = selected_game_id.get_untracked() else {
            return;
        };
        // Inside a variation the board's ply counts along that line, so it
        // names no move of the main line.
        if tree_current.get_untracked().contains('~') {
            return;
        }
        let ply = tree_ply.get_untracked();
        tree_edit(s, api::truncate_moves(id, ply), move |lang| {
            i18n::tf(lang, "status.d12", &[("ply", ply.to_string())])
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
        spawn_detached(async move {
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
        spawn_detached(async move {
            let body = api::AnalyzeBody {
                fen: position.fen.clone(),
                variant: Some(position.variant.clone()),
                depth: Some(settings_depth.get_untracked()),
                lines: Some(3),
                engines: api::Engines::Default,
            };
            let reply = api::ask_engines(&body).await;
            match reply.and_then(api::AnalyzeReply::lines) {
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
        spawn_detached(async move {
            let body = api::AnalyzeBody {
                fen: position.fen.clone(),
                variant: Some(position.variant.clone()),
                depth: Some(settings_depth.get_untracked()),
                lines: Some(3),
                engines: api::Engines::All,
            };
            let reply = api::ask_engines(&body).await;
            match reply.and_then(api::AnalyzeReply::answers) {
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
        spawn_detached(async move {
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
                .with_untracked(|d| d.as_ref().map(crate::model::game_pgn))
                .unwrap_or_default();
            if !full.is_empty() && full != selected_pgn.get_untracked() {
                selected_pgn.set(full);
            }
            goto_sig.set(Some(item.ply + 1));
        } else {
            let (fen, variant) = game_detail
                .with_untracked(|d| {
                    d.as_ref()
                        .map(|d| (d.fen.clone(), d.variant_name().to_owned()))
                })
                .unwrap_or_else(|| (START_FEN.into(), "standard".into()));
            selected_pgn.set(line_pgn(&fen, &item.line, &variant));
            goto_sig.set(Some(item.line.len()));
        }
    }
}

pub(crate) fn tree_nodes(s: AppState) -> impl Fn() -> AnyView + Copy + 'static {
    let AppState {
        ann_ply,
        annotations,
        game_detail,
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
        load_fen_sig.set(Some((position, variant)));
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
        spawn_detached(async move {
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
        spawn_detached(async move {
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
