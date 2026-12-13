//! The selected tournament: Run, Pause and Step, every round's pairings (each
//! opens its game in Play), the standings and what the actions did.

use std::collections::HashMap;

use leptos::prelude::*;
use rbc_wire::TournamentDetail;

use super::{Page, competitor_name, seat_name, status_key};
use crate::latest::spawn_detached;
use crate::model::Tab;
use crate::{ai_api, api, i18n};

/// How a tournament game ended, in words, when the app knows the ending.
fn ending_key(termination: &str) -> Option<&'static str> {
    Some(match termination {
        "checkmate" => "play.by_checkmate",
        "stalemate" => "play.by_stalemate",
        "insufficient material" => "play.by_material",
        "fifty-move rule" => "play.by_fifty",
        "max plies" => "play.by_move_limit",
        "resignation" => "play.by_resignation",
        "agreement" => "play.by_agreement",
        "illegal move" => "tour.by_illegal_move",
        "provider failure" => "tour.by_provider_failure",
        _ => return None,
    })
}

/// Each entrant's name, by the id pairings and standings use.
fn names(detail: &TournamentDetail, providers: &[rbc_wire::Provider]) -> HashMap<String, String> {
    detail
        .tournament
        .schedule
        .entrants
        .iter()
        .map(|entrant| {
            let name = entrant.seat.as_ref().map_or_else(
                || competitor_name(&entrant.id, providers),
                |seat| seat_name(seat, providers),
            );
            (entrant.id.clone(), name)
        })
        .collect()
}

pub(super) fn controls(page: Page) -> impl IntoView {
    let t = move |key: &'static str| page.tr(key);
    let status = move || {
        page.detail
            .with(|detail| detail.as_ref().map(|d| d.tournament.status.clone()))
    };
    let spent = move || {
        page.detail.with(|detail| {
            detail.as_ref().is_some_and(|d| {
                let budget = d.tournament.budget;
                budget
                    .max_tokens
                    .is_some_and(|cap| budget.spent_tokens >= cap)
            })
        })
    };
    let act = move |action: &'static str| {
        if page.busy.get_untracked() {
            return;
        }
        let Some(id) = page.selected.get_untracked() else {
            return;
        };
        page.busy.set(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let response = ai_api::tournament_action(&id, action).await;
            let lang = page.language.get_untracked();
            if page.selected.try_get_untracked().flatten().as_deref() == Some(&id) {
                match response {
                    Ok(done) => {
                        // Until the follow below lands, the buttons go by
                        // the status the action left.
                        page.detail.update(|detail| {
                            if let Some(detail) = detail {
                                detail.tournament = done.tournament;
                            }
                        });
                        let line = match action {
                            "step" => i18n::tf(
                                &lang,
                                "tour.log_step",
                                &[
                                    ("started", done.started.len().to_string()),
                                    ("advanced", done.advanced.to_string()),
                                    ("completed", done.completed.to_string()),
                                ],
                            ),
                            "pause" => i18n::t(&lang, "tour.log_paused").to_string(),
                            _ => i18n::t(&lang, "tour.log_running").to_string(),
                        };
                        page.message.set(if done.errors.is_empty() {
                            line.clone()
                        } else {
                            done.errors.join(" · ")
                        });
                        page.log.update(|lines| {
                            lines.push(line);
                            lines.extend(done.errors);
                        });
                        page.follow(id);
                    }
                    Err(error) => page.message.set(error),
                }
            }
            page.busy.set(false);
        });
    };
    let cap = RwSignal::new(String::new());
    let save_cap = move |_| {
        if page.busy.get_untracked() {
            return;
        }
        let Some(id) = page.selected.get_untracked() else {
            return;
        };
        let max_tokens = cap.get_untracked().trim().parse().ok();
        page.busy.set(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let saved = api::set_token_cap(&id, max_tokens).await;
            if page.selected.try_get_untracked().flatten().as_deref() == Some(&id) {
                match saved {
                    Ok(tournament) => {
                        page.detail.update(|detail| {
                            if let Some(detail) = detail {
                                detail.tournament = tournament;
                            }
                        });
                        cap.set(String::new());
                        let lang = page.language.get_untracked();
                        page.message
                            .set(i18n::t(&lang, "tour.cap_saved").to_string());
                    }
                    Err(error) => page.message.set(error),
                }
            }
            page.busy.set(false);
        });
    };
    let export = move |_| {
        let Some(id) = page.selected.get_untracked() else {
            return;
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::tournament_pgn(&id).await {
                Ok(pgn) => crate::model::download("match.pgn", &pgn),
                Err(error) => page.message.set(error),
            }
        });
    };

    view! {
        <div class="tournament-actions">
            <button
                class="tournament-resume"
                disabled=move || page.busy.get() || spent() || status().is_none_or(|s| s != "Paused")
                on:click=move |_| act("resume")
            >
                {move || {
                    let fresh = page.detail.with(|detail| {
                        detail.as_ref().is_some_and(|d| d.tournament.schedule.rounds.is_empty())
                    });
                    i18n::t(&page.language.get(), if fresh { "tour.run" } else { "play.resume" })
                }}
            </button>
            <button
                class="tournament-pause"
                disabled=move || page.busy.get() || status().as_deref() != Some("Running")
                on:click=move |_| act("pause")
            >
                {t("common.pause")}
            </button>
            <button
                class="tournament-step"
                disabled=move || page.busy.get() || spent() || status().as_deref() != Some("Paused")
                on:click=move |_| act("step")
            >
                {t("play.step")}
            </button>
            <label class="tournament-budget">
                {t("tour.cap")}
                <input
                    type="number"
                    min="1"
                    class="tournament-cap-edit"
                    placeholder=t("tour.no_cap")
                    prop:value=move || cap.get()
                    on:input=move |event| cap.set(event_target_value(&event))
                />
            </label>
            <button
                class="tournament-cap-save"
                disabled=move || page.busy.get() || status().is_none_or(|s| s == "Finished")
                on:click=save_cap
            >
                {t("tour.set_cap")}
            </button>
            <button
                class="tournament-export"
                disabled=move || page.selected.with(Option::is_none)
                on:click=export
            >
                {t("play.export")}
            </button>
        </div>
        {move || {
            page.detail.get().map(|detail| {
                let lang = page.language.get();
                let tournament = detail.tournament;
                let budget = tournament.budget;
                let tokens = match budget.max_tokens {
                    Some(cap) => i18n::tf(
                        &lang,
                        "tour.tokens_of_cap",
                        &[("spent", budget.spent_tokens.to_string()), ("cap", cap.to_string())],
                    ),
                    None => i18n::tf(
                        &lang,
                        "tour.tokens_spent",
                        &[("spent", budget.spent_tokens.to_string())],
                    ),
                };
                let status = i18n::t(&lang, status_key(&tournament.status));
                view! {
                    <p class="tournament-status">
                        {i18n::tf(&lang, "tour.status", &[("status", status.to_string())])}
                        " · "
                        <span class="tournament-tokens">{tokens}</span>
                    </p>
                    {tournament.last_error.map(|error| view! {
                        <p class="tournament-error error" role="alert">
                            {i18n::tf(&lang, "tour.stopped", &[("error", error)])}
                        </p>
                    })}
                }
            })
        }}
    }
}

pub(super) fn list(page: Page) -> impl IntoView {
    view! {
        <ul class="tournament-list">
            {move || {
                let Some(list) = page.list.get() else {
                    return ().into_any();
                };
                let lang = page.language.get();
                if list.is_empty() {
                    return view! {
                        <li class="muted">{i18n::t(&lang, "play.no_tournaments")}</li>
                    }
                    .into_any();
                }
                list.into_iter()
                    .map(|row| {
                        let rbc_wire::TournamentRow { id, name, status } = row;
                        let chosen = id.clone();
                        let active = move || page.selected.get().as_deref() == Some(chosen.as_str());
                        let pressed = active.clone();
                        view! {
                            <li>
                                <button
                                    class=move || if active() { "tournament-row active" } else { "tournament-row" }
                                    aria-pressed=move || pressed().to_string()
                                    on:click=move |_| page.selected.set(Some(id.clone()))
                                >
                                    <span>{name}</span>
                                    " "
                                    <span class="muted">{i18n::t(&lang, status_key(&status))}</span>
                                </button>
                            </li>
                        }
                    })
                    .collect_view()
                    .into_any()
            }}
        </ul>
    }
}

pub(super) fn rounds(page: Page) -> impl IntoView {
    move || {
        page.detail.get().map(|detail| {
            let lang = page.language.get();
            let names = names(&detail, &page.providers.get());
            let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_owned());
            let open_hint = i18n::t(&lang, "tour.open_game");
            detail
                .tournament
                .schedule
                .rounds
                .iter()
                .enumerate()
                .map(|(r, round)| {
                    let games = round
                        .games
                        .iter()
                        .enumerate()
                        .map(|(board, game)| {
                            let played = detail
                                .matches
                                .get(r)
                                .and_then(|boards| boards.get(board))
                                .cloned()
                                .flatten();
                            let result = match game.outcome {
                                Some(ai_api::Outcome::White) => "1-0",
                                Some(ai_api::Outcome::Black) => "0-1",
                                Some(ai_api::Outcome::Draw) => "½-½",
                                None => "·",
                            };
                            let ending = played
                                .as_ref()
                                .and_then(|game| game.termination.as_deref())
                                .map(|why| {
                                    let why = ending_key(why).map_or(why, |key| i18n::t(&lang, key));
                                    format!(" · {why}")
                                })
                                .unwrap_or_default();
                            let text = format!(
                                "{} — {}  {result}{ending}",
                                name(&game.white),
                                name(&game.black)
                            );
                            match played {
                                Some(played) => view! {
                                    <li class="pairing">
                                        <button
                                            class="pairing-open"
                                            title=open_hint
                                            on:click=move |_| {
                                                page.ctx.shell.play_match_id.set(Some(played.id.clone()));
                                                crate::handlers::switch_tab(page.ctx)(Tab::Play);
                                            }
                                        >
                                            {text}
                                        </button>
                                    </li>
                                }
                                .into_any(),
                                None => view! { <li class="pairing">{text}</li> }.into_any(),
                            }
                        })
                        .collect_view();
                    let bye = round.bye.as_deref().map(|bye| {
                        view! {
                            <li class="pairing-bye muted">
                                {i18n::tf(&lang, "tour.bye", &[("name", name(bye))])}
                            </li>
                        }
                    });
                    view! {
                        <section class="tournament-round">
                            <h4>{i18n::tf(&lang, "tour.round", &[("n", round.number.to_string())])}</h4>
                            <ol class="pairings">{games}{bye}</ol>
                        </section>
                    }
                })
                .collect_view()
        })
    }
}

pub(super) fn log(page: Page) -> impl IntoView {
    move || {
        let lines = page.log.get();
        (!lines.is_empty()).then(|| {
            view! {
                <ul class="tournament-log" aria-live="polite">
                    {lines.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                </ul>
            }
        })
    }
}

pub(super) fn standings(page: Page) -> impl IntoView {
    let t = move |key: &'static str| page.tr(key);
    move || {
        page.detail.get().map(|detail| {
            let names = names(&detail, &page.providers.get());
            view! {
                <table class="standings-table">
                    <thead>
                        <tr>
                            <th>{t("play.competitor")}</th>
                            <th>{t("tour.points")}</th>
                            <th>{t("play.wins")}</th>
                            <th>{t("tour.buchholz")}</th>
                            <th>{t("tour.sonneborn_berger")}</th>
                        </tr>
                    </thead>
                    <tbody>
                        {detail
                            .standings
                            .into_iter()
                            .map(|row| {
                                let name = names
                                    .get(&row.competitor)
                                    .cloned()
                                    .unwrap_or_else(|| row.competitor.clone());
                                view! {
                                    <tr>
                                        <td>{name}</td>
                                        <td>{row.points.to_string()}</td>
                                        <td>{row.wins}</td>
                                        <td>{format!("{:.1}", row.buchholz)}</td>
                                        <td>{format!("{:.2}", row.sonneborn_berger)}</td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                </table>
            }
        })
    }
}
