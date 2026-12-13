//! The Tools pane: the game report, the move tree, the coach and the
//! console, the position editor, the moves as text, and repertoires.

use super::{editor, review_button, tree, white_first};
use crate::api;
use crate::i18n;
use crate::latest::spawn_detached;
use crate::model::Dock;
use crate::views::{AnalysisState, AppState, LibraryState, OpeningState};
use leptos::prelude::*;

pub(super) fn tools(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        analysis_rep,
        annotating,
        report,
        reporting,
        variant_only,
        ..
    } = ctx.analysis;
    let LibraryState {
        add_collection,
        collections,
        ..
    } = ctx.library;
    let OpeningState { reps, .. } = ctx.openings;
    let dock = ctx.dock.dock;
    let language = ctx.settings.language;
    let add_game_to_collection = crate::handlers::add_game_to_collection(ctx);
    let add_game_to_repertoire = crate::handlers::add_game_to_repertoire(ctx);
    let add_line_to_repertoire = crate::handlers::add_line_to_repertoire(ctx);
    let annotate_game = crate::handlers::annotate_game(ctx);
    let classify = crate::handlers::classify(ctx);
    let delete_current = crate::handlers::delete_current(ctx);
    let export_report = crate::handlers::export_report(ctx);
    view! {
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.move_classification")}</div>
        <div class="row-btns">
            {review_button(ctx)}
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
            {save_pgn(ctx)}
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
        {game_report(ctx)}
        {tree::tree(ctx)}
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.assistant")}</div>
        <div class="row-btns">
            <button on:click=move |_| dock.set(Some(Dock::Chat))>{move || i18n::t(&language.get(), "analysis.ai_chat")}</button>
            <button on:click=move |_| dock.set(Some(Dock::Console))>{move || i18n::t(&language.get(), "analysis.engine_console")}</button>
        </div>
        <div class="muted">
            {move || i18n::t(&language.get(), "analysis.assistant_hint")}
        </div>
        {editor::editor(ctx)}
        {editor::chess960(ctx)}
        {edit_moves(ctx)}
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
    }
}

/// Save PGN: a Library game is saved as the server writes it, with its whole
/// tree; any other line as the board holds it, with its variant and start.
fn save_pgn(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        selected_game_id,
        selected_moves,
        selected_pgn,
        selected_title,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let file_name = move || {
        let name: String = selected_title
            .get()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        format!(
            "{}.pgn",
            if name.is_empty() {
                "line".to_owned()
            } else {
                name
            }
        )
    };
    let nothing_to_save = move || {
        selected_moves.with(Vec::is_empty)
            && selected_pgn.with(|pgn| !pgn.contains("[FEN ") && !pgn.contains("[Variant "))
    };
    move || {
        match selected_game_id.get() {
        Some(id) => view! {
            <a class="link" href=api::game_pgn_url(id) download=file_name target="_blank" rel="noopener">
                {move || i18n::t(&language.get(), "db.save_pgn")}
            </a>
        }
        .into_any(),
        None => view! {
            <button
                class="save-line-pgn"
                disabled=nothing_to_save
                on:click=move |_| {
                    crate::model::download(&file_name(), &selected_pgn.get_untracked());
                }
            >
                {move || i18n::t(&language.get(), "db.save_pgn")}
            </button>
        }
        .into_any(),
    }
    }
}

/// The classified game: accuracy, error counts and White's chances move by
/// move.
fn game_report(ctx: AppState) -> impl IntoView {
    let report = ctx.analysis.report;
    move || {
        report.get().map(|r| {
            let n = r.moves.len().max(2) as f64;
            // White's chances after each move, so the line reads one way.
            let points = crate::review::white_series(&r, white_first(ctx))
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
    }
}

/// The selected game's moves as PGN text, to edit and save, and the cut
/// after the board's move.
fn edit_moves(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        edit_moves_for,
        moves_text,
        selected_game_id,
        tree_current,
        variant_only,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let apply_moves = crate::handlers::apply_moves(ctx);
    let truncate_moves = crate::handlers::truncate_moves(ctx);
    let moves_box_open = move || {
        let open = edit_moves_for.get();
        open.is_some() && open == selected_game_id.get()
    };
    view! {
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
    }
}
