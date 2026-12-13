//! The Explorer pane: the moves played from the board's position in your
//! games, fetched while the pane is open.

use super::Pane;
use crate::api;
use crate::i18n;
use crate::latest::{Latest, Tasks};
use crate::views::AppState;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;

/// The answers for positions already explored, newest last.
#[derive(Default)]
struct Seen {
    order: std::collections::VecDeque<String>,
    answers: std::collections::HashMap<String, api::Explorer>,
}

impl Seen {
    const KEEP: usize = 256;

    fn get(&mut self, fen: &str) -> Option<api::Explorer> {
        let answer = self.answers.get(fen)?.clone();
        self.order.retain(|seen| seen != fen);
        self.order.push_back(fen.to_owned());
        Some(answer)
    }

    fn put(&mut self, fen: String, answer: api::Explorer) {
        self.order.retain(|seen| *seen != fen);
        self.order.push_back(fen.clone());
        self.answers.insert(fen, answer);
        if self.order.len() > Self::KEEP
            && let Some(oldest) = self.order.pop_front()
        {
            self.answers.remove(&oldest);
        }
    }
}

/// Whether what is shown can stay, dimmed, while the next position loads.
/// Only a table can: an empty answer or an error would read as the new
/// position's.
fn dims(shown: &Option<Result<api::Explorer, String>>) -> bool {
    matches!(shown, Some(Ok(answer)) if !answer.continuations.is_empty())
}

pub(super) fn explorer(ctx: AppState, tasks: Tasks, shown: RwSignal<Pane>) -> impl IntoView {
    let play_uci = ctx.analysis.play_uci;
    let language = ctx.settings.language;
    let explored = RwSignal::new(None::<Result<api::Explorer, String>>);
    // The table on screen is the previous position's while the next one loads.
    let pending = RwSignal::new(false);
    let seen = StoredValue::new(Seen::default());
    let explore = Latest::new();
    // Recorded moves and imported games change the counts of positions seen.
    Effect::new(move |_| {
        ctx.analysis.game_detail.track();
        ctx.library.games.track();
        seen.set_value(Seen::default());
    });
    Effect::new(move |_| {
        let ticket = explore.ticket();
        if shown.get() != Pane::Explorer {
            return;
        }
        let fen = ctx
            .analysis
            .analysis_position
            .with(|position| position.fen.clone());
        if let Some(answer) = seen.try_update_value(|seen| seen.get(&fen)).flatten() {
            explored.set(Some(Ok(answer)));
            pending.set(false);
            return;
        }
        pending.set(true);
        if !explored.with_untracked(dims) {
            explored.set(None);
        }
        tasks.spawn(async move {
            // A position stepped past at once is never asked about.
            TimeoutFuture::new(150).await;
            if !ticket.current() {
                return;
            }
            let result = api::explore(&fen, None).await;
            if ticket.current() {
                if let Ok(answer) = &result {
                    seen.update_value(|seen| seen.put(fen, answer.clone()));
                }
                explored.set(Some(result));
                pending.set(false);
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
                <table
                    class="explorer-table"
                    style=move || pending.get().then_some("opacity:.45")
                    aria-busy=move || pending.get().to_string()
                >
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
                                            disabled=move || pending.get()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(name: &str) -> api::Explorer {
        api::Explorer {
            eco: None,
            name: Some(name.into()),
            continuations: Vec::new(),
        }
    }

    #[test]
    fn the_least_recently_seen_position_is_dropped_first() {
        let mut seen = Seen::default();
        for n in 0..Seen::KEEP {
            seen.put(n.to_string(), answer(&n.to_string()));
        }
        // Seen again: no longer the oldest.
        assert_eq!(seen.get("0").and_then(|a| a.name), Some("0".into()));
        seen.put("new".into(), answer("new"));
        assert!(seen.get("1").is_none());
        assert!(seen.get("0").is_some() && seen.get("new").is_some());
        assert_eq!(seen.answers.len(), Seen::KEEP);
        assert_eq!(seen.order.len(), Seen::KEEP);
    }

    #[test]
    fn only_a_table_stays_on_screen_while_the_next_position_loads() {
        let mut table = answer("table");
        table.continuations.push(rbc_wire::Continuation {
            uci: "e2e4".into(),
            san: "e4".into(),
            games: 1,
            white: 1,
            draw: 0,
            black: 0,
        });
        assert!(dims(&Some(Ok(table))));
        assert!(!dims(&Some(Ok(answer("empty")))));
        assert!(!dims(&Some(Err("offline".into()))));
        assert!(!dims(&None));
    }
}
