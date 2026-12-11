//! The New tab page of a blank tab: choose what the tab becomes, or reopen a
//! recent game. Choosing converts this tab in place, as En Croissant does.

use leptos::prelude::*;

use crate::i18n;
use crate::model::{Tab, WorkspaceKind};
use crate::views::AppState;
use crate::views::LibraryState;
use crate::views::SettingsState;
use crate::views::icons::icon;

pub fn new_tab(ctx: AppState) -> impl IntoView {
    let LibraryState { home_recent, .. } = ctx.library;
    let SettingsState { language, .. } = ctx.settings;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    let cards = [
        (
            WorkspaceKind::Analysis,
            "newtab.analysis",
            "newtab.analysis_sub",
        ),
        (WorkspaceKind::Review, "newtab.review", "newtab.review_sub"),
        (WorkspaceKind::Database, "nav.library", "newtab.library_sub"),
        (
            WorkspaceKind::Openings,
            "nav.openings",
            "newtab.openings_sub",
        ),
        (WorkspaceKind::Puzzles, "nav.puzzles", "newtab.puzzles_sub"),
    ];
    view! {
        <section class="newtab" aria-labelledby="newtab-h">
            <h1 id="newtab-h">{move || tr("ws.new_tab")}</h1>
            <p class="newtab-lede">{move || tr("newtab.lede")}</p>
            <div class="newtab-cards">
                {cards
                    .into_iter()
                    .map(|(kind, title, sub)| {
                        view! {
                            <button
                                class="newtab-card"
                                data-newtab=kind.as_str()
                                on:click=move |_| {
                                    match kind {
                                        WorkspaceKind::Analysis => crate::handlers::new_workspace(ctx)(),
                                        WorkspaceKind::Review => crate::handlers::switch_tab(ctx)(Tab::Review),
                                        kind => crate::handlers::open_page_tab(ctx)(kind),
                                    }
                                }
                            >
                                {icon(kind.as_str())}
                                <span class="newtab-title">{move || tr(title)}</span>
                                <span class="newtab-sub">{move || tr(sub)}</span>
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            <h2>{move || tr("home.recent")}</h2>
            <ul class="newtab-recent">
                {move || {
                    let games = home_recent.get();
                    if games.is_empty() {
                        return view! { <li class="muted">{move || tr("home.no_games")}</li> }.into_any();
                    }
                    games
                        .into_iter()
                        .map(|g| {
                            let summary = g.clone();
                            view! {
                                <li>
                                    <button
                                        class="newtab-game"
                                        data-game-id=g.id.to_string()
                                        on:click=move |_| crate::handlers::open_game(ctx)(summary.clone())
                                    >
                                        <span class="players">{format!("{} – {}", g.white, g.black)}</span>
                                        <span class="result">{g.result.clone()}</span>
                                        <span class="muted">{g.event.clone().unwrap_or_default()}</span>
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </ul>
        </section>
    }
}
