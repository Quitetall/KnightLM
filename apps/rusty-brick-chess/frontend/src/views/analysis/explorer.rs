//! The Explorer pane: the moves played from the board's position in your
//! games, fetched while the pane is open.

use crate::api;
use crate::i18n;
use crate::latest::{Latest, Tasks};
use crate::views::AppState;
use leptos::prelude::*;

pub(super) fn explorer(
    ctx: AppState,
    tasks: Tasks,
    shown: RwSignal<&'static str>,
) -> impl IntoView {
    let play_uci = ctx.analysis.play_uci;
    let language = ctx.settings.language;
    let explored = RwSignal::new(None::<Result<api::Explorer, String>>);
    let explore = Latest::new();
    Effect::new(move |_| {
        let ticket = explore.ticket();
        if shown.get() != "explorer" {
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
    move || match explored.get() {
        None => {
            view! { <p class="muted">{i18n::t(&language.get(), "analysis.explorer_loading")}</p> }
                .into_any()
        }
        Some(Err(e)) => view! { <p class="muted">{e}</p> }.into_any(),
        Some(Ok(ex)) if ex.continuations.is_empty() => view! {
            <p>{i18n::t(&language.get(), "analysis.explorer_empty")}</p>
            <p class="muted">{i18n::t(&language.get(), "analysis.explorer_empty_hint")}</p>
        }
        .into_any(),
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
    }
}
