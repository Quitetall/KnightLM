//! The Engine pane: a game against the engine, the evaluation and lines of
//! the board's position from your engines and the cloud, and the endgame
//! tablebase.

use super::preview::Preview;
use crate::i18n;
use crate::model::*;
use crate::views::{AnalysisState, AppState};
use leptos::prelude::*;

pub(super) fn engine(ctx: AppState, preview: Preview) -> impl IntoView {
    let AnalysisState {
        analysis,
        analyzing,
        cloud,
        engine_results,
        fen,
        lines,
        play_as,
        tb_result,
        tb_status,
        thinking,
        variant_only,
        vs_engine,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let choose_side = crate::handlers::choose_side(ctx);
    let fetch_cloud = crate::handlers::fetch_cloud(ctx);
    let fetch_engine_lines = crate::handlers::fetch_engine_lines(ctx);
    let fetch_lines = crate::handlers::fetch_lines(ctx);
    let probe_tablebase = crate::handlers::probe_tablebase(ctx);
    let run_analysis = crate::handlers::run_analysis(ctx);
    let toggle_vs_engine = crate::handlers::toggle_vs_engine(ctx);
    view! {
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
                            <div class="eval-score">{score_text(a.score_cp, a.mate)}</div>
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
                            {preview.button(c.pv)}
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
                                                            {preview.button(l.pv)}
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
                                    {preview.button(l.pv)}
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
                            {preview.button(a.pv)}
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
    }
}
