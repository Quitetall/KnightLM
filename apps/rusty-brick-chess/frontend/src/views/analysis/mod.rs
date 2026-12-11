//! The Analysis page: the board column, then a panel with a simple and a
//! detailed layout (tabs for the engine, the explorer, tools and notes), and
//! the dock.

mod board;
mod dock;
mod editor;
mod engine;
mod explorer;
mod notes;
mod preview;
mod tools;
mod tree;

use crate::i18n;
use crate::latest::Tasks;
use crate::model::*;
use crate::views::{AnalysisState, AppState};
use leptos::prelude::*;
use preview::Preview;

/// The tabs of the detailed layout.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Engine,
    Explorer,
    Notes,
    Tools,
}

impl Pane {
    /// Its `data-pane` and `data-pane-tab`, which the browser suites read.
    fn key(self) -> &'static str {
        match self {
            Pane::Engine => "engine",
            Pane::Explorer => "explorer",
            Pane::Notes => "notes",
            Pane::Tools => "tools",
        }
    }
}

pub fn analysis(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let language = ctx.settings.language;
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
    let preview = Preview::new(ctx);
    let shown = RwSignal::new(Pane::Engine);
    view! {
        <section class="analysis" data-analysis-mode=move || if is_detailed(ctx) { "detailed" } else { "simple" }>
            {board::column(ctx, preview)}
            <aside class="engine-pane">
                <div class="row-btns analysis-mode" role="group" aria-label=move || i18n::t(&language.get(), "analysis.mode")>
                    <button data-analysis-view="simple" aria-pressed=move || if is_detailed(ctx) { "false" } else { "true" }
                        on:click=move |_| select_mode(false)>{move || i18n::t(&language.get(), "analysis.simple")}</button>
                    <button data-analysis-view="detailed" aria-pressed=move || if is_detailed(ctx) { "true" } else { "false" }
                        on:click=move |_| select_mode(true)>{move || i18n::t(&language.get(), "analysis.detailed")}</button>
                </div>
                {simple(ctx)}
                <div class="detailed-analysis" hidden=move || !is_detailed(ctx)>
                    {tabs(ctx, shown)}
                    {pane(shown, Pane::Engine, engine::engine(ctx, preview))}
                    {pane(shown, Pane::Explorer, explorer::explorer(ctx, tasks, shown))}
                    {pane(shown, Pane::Tools, tools::tools(ctx))}
                    {pane(shown, Pane::Notes, notes::notes(ctx))}
                </div>
            </aside>
            {dock::dock(ctx)}
        </section>
    }
    .into_any()
}

fn tabs(ctx: AppState, shown: RwSignal<Pane>) -> impl IntoView {
    let language = ctx.settings.language;
    let tab = move |which: Pane, key: &'static str| {
        view! {
            <button type="button" role="tab" class="an-tab" data-pane-tab=which.key()
                aria-selected=move || if shown.get() == which { "true" } else { "false" }
                on:click=move |_| shown.set(which)>
                {move || i18n::t(&language.get(), key)}
            </button>
        }
    };
    view! {
        <div class="an-tabs" role="tablist" aria-label=move || i18n::t(&language.get(), "analysis.panes")>
            {tab(Pane::Engine, "settings.engine")}
            {tab(Pane::Explorer, "openings.explorer")}
            {tab(Pane::Notes, "analysis.notes")}
            {tab(Pane::Tools, "analysis.tools")}
        </div>
    }
}

/// A tab's pane. Hidden panes stay in the page: each part is built once,
/// with the page, and the browser suites use controls without opening their
/// tab.
fn pane(shown: RwSignal<Pane>, which: Pane, body: impl IntoView + 'static) -> impl IntoView {
    view! {
        <div class="an-pane" data-pane=which.key() hidden=move || shown.get() != which>
            {body}
        </div>
    }
}

/// Whether the board in front shows the detailed layout.
fn is_detailed(ctx: AppState) -> bool {
    ctx.analysis
        .detailed_workspaces
        .with(|set| set.contains(&ctx.shell.active_ws.get()))
}

/// The simple layout: the score, the best move, and the buttons to analyse
/// and to review the game.
fn simple(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        analysis,
        analyzing,
        variant_only,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let run_analysis = crate::handlers::run_analysis(ctx);
    let score = move || {
        analysis
            .get()
            .map(|a| score_text(a.score_cp, a.mate))
            .unwrap_or_else(|| "—".to_owned())
    };
    view! {
        <div class="simple-analysis" hidden=move || is_detailed(ctx)>
            <div class="eval-score">{score}</div>
            {move || analysis.get().map(|result| view! {
                <p>{i18n::tf(&language.get(), "analysis.best_suggestion", &[("move", result.best_move)])}</p>
            })}
            <button on:click=run_analysis disabled=move || analyzing.get() || variant_only.get()>
                {move || i18n::t(&language.get(), if analyzing.get() { "analysis.analyzing" } else { "analysis.analyze" })}
            </button>
            {review_button(ctx)}
        </div>
    }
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
