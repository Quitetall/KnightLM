//! The New tab page of a blank tab: choose what the tab becomes, or reopen a
//! recent game. Choosing converts this tab in place, as En Croissant does.

use leptos::prelude::*;

use crate::i18n;
use crate::views::AppCtx;
use crate::views::AppState;
use crate::views::icons::icon;

pub fn new_tab(ctx: AppCtx) -> impl IntoView {
    let AppState {
        home_recent,
        language,
        ..
    } = ctx.state;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    let cards: [(&'static str, &'static str, &'static str, &'static str); 5] = [
        (
            "analysis",
            "analysis",
            "newtab.analysis",
            "newtab.analysis_sub",
        ),
        ("review", "review", "newtab.review", "newtab.review_sub"),
        ("database", "database", "nav.library", "newtab.library_sub"),
        (
            "openings",
            "openings",
            "nav.openings",
            "newtab.openings_sub",
        ),
        ("puzzles", "puzzles", "nav.puzzles", "newtab.puzzles_sub"),
    ];
    view! {
        <section class="newtab" aria-labelledby="newtab-h">
            <h1 id="newtab-h">{move || tr("ws.new_tab")}</h1>
            <p class="newtab-lede">{move || tr("newtab.lede")}</p>
            <div class="newtab-cards">
                {cards
                    .into_iter()
                    .map(|(kind, ico, title, sub)| {
                        view! {
                            <button
                                class="newtab-card"
                                data-newtab=kind
                                on:click=move |_| {
                                    if kind == "analysis" {
                                        ctx.new_workspace.run(());
                                    } else if kind == "review" {
                                        ctx.switch_tab.run(crate::model::Tab::Review);
                                    } else {
                                        ctx.open_page_tab.run(kind.to_string());
                                    }
                                }
                            >
                                {icon(ico)}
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
                                        on:click=move |_| ctx.open_game.run(summary.clone())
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
