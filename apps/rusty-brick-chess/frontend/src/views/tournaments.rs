//! The Tournaments page: model tournaments, their pairings and standings, and the
//! leaderboard across every rated game.

use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::ai_api;
use crate::i18n;
use crate::views::AppState;

pub fn tournaments(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let language = ctx.settings.language;
    let message = ctx.shell.status;
    let board_rows = RwSignal::new(Vec::<ai_api::LeaderboardRow>::new());
    let board_metrics = RwSignal::new(Vec::<ai_api::ModelMetrics>::new());
    let board_filter = RwSignal::new(String::new());
    // None until the list has loaded once, so a failed load is not shown as "none yet".
    let tournaments = RwSignal::new(None::<Vec<ai_api::TournamentRow>>);
    let tournament_id = RwSignal::new(None::<String>);
    let tournament_detail = RwSignal::new(None::<ai_api::TournamentDetail>);
    let tour_name = RwSignal::new(String::new());
    let tour_format = RwSignal::new("double-round-robin".to_string());
    let tour_competitors = RwSignal::new(String::new());
    let tour_log = RwSignal::new(Vec::<String>::new());
    let tour_busy = RwSignal::new(false);

    let reload_board = move || {
        tasks.spawn(async move {
            match ai_api::leaderboard().await {
                Ok(rows) => board_rows.set(rows),
                Err(error) => message.set(error),
            }
            match ai_api::metrics().await {
                Ok(rows) => board_metrics.set(rows),
                Err(error) => message.set(error),
            }
        });
    };
    let tournaments_load = Latest::new();
    let reload_tournaments = move || {
        let ticket = tournaments_load.ticket();
        tasks.spawn(async move {
            let list = ai_api::list_tournaments().await;
            if !ticket.current() {
                return;
            }
            match list {
                Ok(list) => tournaments.set(Some(list)),
                Err(error) => message.set(error),
            }
        });
    };

    let load_tournament = move |id: String| {
        tasks.spawn(async move {
            let detail = ai_api::tournament_detail(&id).await;
            if tournament_id.get_untracked().as_deref() == Some(&id) {
                match detail {
                    Ok(detail) => tournament_detail.set(Some(detail)),
                    Err(error) => message.set(error),
                }
            }
        });
    };
    let act = move |action: &'static str| {
        if tour_busy.get_untracked() {
            return;
        }
        let Some(id) = tournament_id.get_untracked() else {
            return;
        };
        tour_busy.set(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let response = ai_api::tournament_action(&id, action).await;
            if tournament_id.try_get_untracked().flatten().as_deref() == Some(&id) {
                match response {
                    Ok(done) => {
                        let line = if action == "step" {
                            format!(
                                "step: started {} game(s), advanced {}, completed {}",
                                done.started.len(),
                                done.advanced,
                                done.completed
                            )
                        } else {
                            format!("{action}: {}", done.status)
                        };
                        message.set(if done.errors.is_empty() {
                            line.clone()
                        } else {
                            done.errors.join(" · ")
                        });
                        tour_log.update(|lines| {
                            lines.push(line);
                            lines.extend(done.errors);
                        });
                        load_tournament(id);
                    }
                    Err(error) => message.set(error),
                }
            }
            reload_tournaments();
            tour_busy.set(false);
        });
    };

    Effect::new(move |_| reload_board());
    Effect::new(move |_| reload_tournaments());
    Effect::new(move |_| {
        if let Some(id) = tournament_id.get() {
            tournament_detail.set(None);
            load_tournament(id);
        }
    });

    view! {
        <section class="panel competition-view">
            <div class="panel-head">
                <h2>{move || i18n::t(&language.get(), "play.tournaments")}</h2>
                <button on:click=move |_| {
                    reload_board();
                    reload_tournaments();
                }>{move || i18n::t(&language.get(), "approvals.refresh")}</button>
            </div>
                <div class="match-panel">
                    <section class="leaderboard">
                        <h3>{move || i18n::t(&language.get(), "play.leaderboard")}</h3>
                        <input
                            class="board-filter"
                            placeholder=move || i18n::t(&language.get(), "play.filter")
                            prop:value=move || board_filter.get()
                            on:input=move |event| board_filter.set(event_target_value(&event))
                        />
                        <table class="leaderboard-table">
                            <thead>
                                <tr>
                                    <th>{move || i18n::t(&language.get(), "play.competitor")}</th>
                                    <th>{move || i18n::t(&language.get(), "play.rating")}</th>
                                    <th>"RD"</th>
                                    <th>{move || i18n::t(&language.get(), "play.conservative")}</th>
                                    <th>{move || i18n::t(&language.get(), "play.games")}</th>
                                    <th>{move || i18n::t(&language.get(), "play.legal")}</th>
                                    <th>{move || i18n::t(&language.get(), "play.turns")}</th>
                                    <th>{move || i18n::t(&language.get(), "play.tokens")}</th>
                                </tr>
                            </thead>
                            <tbody>
                                {move || {
                                    let filter = board_filter.get().to_lowercase();
                                    let metrics = board_metrics.get();
                                    board_rows.get()
                                        .into_iter()
                                        .filter(|row| filter.is_empty() || row.competitor.to_lowercase().contains(&filter))
                                        .map(|row| {
                                            let matched = metrics.iter().find(|m| row.competitor.contains(&m.model));
                                            let legal = matched
                                                .and_then(|m| m.legal_rate)
                                                .map(|rate| format!("{:.0}%", rate * 100.0))
                                                .unwrap_or_else(|| "—".to_string());
                                            let turns = matched.map(|m| m.turns).unwrap_or(0);
                                            let tokens = matched
                                                .map(|m| m.tokens_in + m.tokens_out)
                                                .unwrap_or(0);
                                            view! {
                                                <tr>
                                                    <td>{row.competitor.clone()}</td>
                                                    <td>{format!("{:.0}", row.rating)}</td>
                                                    <td>{format!("{:.0}", row.deviation)}</td>
                                                    <td>{format!("{:.0}", row.conservative)}</td>
                                                    <td>{row.games}</td>
                                                    <td>{legal}</td>
                                                    <td>{turns}</td>
                                                    <td>{tokens}</td>
                                                </tr>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </tbody>
                        </table>
                    </section>

                    <section class="tournaments">
                        <h3>{move || i18n::t(&language.get(), "play.tournaments")}</h3>
                        <div class="tournament-form">
                            <input
                                class="tournament-name"
                                placeholder=move || i18n::t(&language.get(), "play.tournament_name")
                                prop:value=move || tour_name.get()
                                on:input=move |event| tour_name.set(event_target_value(&event))
                            />
                            <select
                                class="tournament-format"
                                aria-label=move || i18n::t(&language.get(), "play.format")
                                on:change=move |event| tour_format.set(event_target_value(&event))
                            >
                                <option value="double-round-robin">{move || i18n::t(&language.get(), "play.format_rr")}</option>
                                <option value="swiss">{move || i18n::t(&language.get(), "play.format_swiss")}</option>
                                <option value="knockout">{move || i18n::t(&language.get(), "play.format_knockout")}</option>
                            </select>
                            <input
                                class="tournament-competitors"
                                placeholder=move || i18n::t(&language.get(), "play.competitors_hint")
                                prop:value=move || tour_competitors.get()
                                on:input=move |event| tour_competitors.set(event_target_value(&event))
                            />
                        </div>
                        <div class="tournament-actions">
                            <button
                                class="tournament-create"
                                on:click=move |_| {
                                    let name = tour_name.get_untracked();
                                    let name = if name.trim().is_empty() { "Tournament".to_string() } else { name };
                                    let format = tour_format.get_untracked();
                                    let competitors: Vec<rbc_wire::SeatRef> = tour_competitors
                                        .get_untracked()
                                        .split(',')
                                        .map(str::trim)
                                        .filter(|c| !c.is_empty())
                                        .map(|c| {
                                            let (provider, model) = c.rsplit_once('/').unwrap_or(("local", c));
                                            rbc_wire::SeatRef { provider: provider.into(), model: model.into() }
                                        })
                                        .collect();
                                    let log = tour_log;
                                    let body = rbc_wire::CreateTournament {
                                        name: name.clone(),
                                        format: format.clone(),
                                        rounds: None,
                                        competitors,
                                        concurrency: None,
                                        max_tokens: None,
                                    };
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        match ai_api::create_tournament(&body).await {
                                            Ok(created) => {
                                                reload_tournaments();
                                                tournament_id.set(Some(created.id));
                                                log.update(|lines| lines.push(format!("created {name} ({format})")));
                                            }
                                            Err(error) => message.set(error),
                                        }
                                    });
                                }
                            >
                                {move || i18n::t(&language.get(), "play.new_tournament")}
                            </button>
                            <button class="tournament-step"
                                disabled=move || tour_busy.get() || tournament_id.get().is_none()
                                on:click=move |_| act("step")>
                                {move || i18n::t(&language.get(), "play.step")}
                            </button>
                            <button class="tournament-pause"
                                disabled=move || tour_busy.get() || tournament_id.get().is_none()
                                on:click=move |_| act("pause")>
                                {move || i18n::t(&language.get(), "common.pause")}
                            </button>
                            <button class="tournament-export" on:click=move |_| {
                                if let Some(id) = tournament_id.get_untracked() {
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        match ai_api::tournament_pgn(&id).await {
                                            Ok(pgn) => crate::model::download("match.pgn", &pgn),
                                            Err(error) => message.set(error),
                                        }
                                    });
                                }
                            }>
                                {move || i18n::t(&language.get(), "play.export")}
                            </button>
                            <button class="tournament-resume"
                                disabled=move || tour_busy.get() || tournament_id.get().is_none()
                                on:click=move |_| act("resume")>
                                {move || i18n::t(&language.get(), "play.resume")}
                            </button>
                        </div>
                        <ul class="tournament-list">
                            {move || {
                                let Some(list) = tournaments.get() else {
                                    return ().into_any();
                                };
                                if list.is_empty() {
                                    return view! { <li class="muted">{move || i18n::t(&language.get(), "play.no_tournaments")}</li> }.into_any();
                                }
                                list.into_iter().map(|row| {
                                    let ai_api::TournamentRow { id, name, status } = row;
                                    let id_click = id.clone();
                                    view! {
                                        <li>
                                            <button
                                                class=move || if tournament_id.get().as_deref() == Some(id.as_str()) {
                                                    "tournament-row active"
                                                } else {
                                                    "tournament-row"
                                                }
                                                on:click=move |_| tournament_id.set(Some(id_click.clone()))
                                            >
                                                <span>{name}</span>
                                                <span class="muted">{status}</span>
                                            </button>
                                        </li>
                                    }
                                }).collect_view().into_any()
                            }}
                        </ul>
                        {move || tournament_detail.get().map(|mut detail| {
                            let pairings = detail.tournament.schedule.rounds.pop().map(|round| round.games).unwrap_or_default();
                            view! {
                                <ol class="pairings">
                                    {pairings.into_iter().map(|game| {
                                        let outcome = match game.outcome {
                                            Some(ai_api::Outcome::White) => "1-0",
                                            Some(ai_api::Outcome::Black) => "0-1",
                                            Some(ai_api::Outcome::Draw) => "½-½",
                                            None => "·",
                                        };
                                        view! { <li class="pairing">{format!("{} — {}  {outcome}", game.white, game.black)}</li> }
                                    }).collect_view()}
                                </ol>
                            }.into_any()
                        })}
                        {move || {
                            let lines = tour_log.get();
                            (!lines.is_empty()).then(|| view! {
                                <ul class="tournament-log">
                                    {lines.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                                </ul>
                            })
                        }}
                        {move || tournament_detail.get().map(|detail| {
                            view! {
                                <table class="standings-table">
                                    <thead>
                                        <tr>
                                            <th>{move || i18n::t(&language.get(), "play.competitor")}</th>
                                            <th>"P"</th>
                                            <th>{move || i18n::t(&language.get(), "play.wins")}</th>
                                            <th>"Buchholz"</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {detail.standings.into_iter().map(|row| {
                                            view! {
                                                <tr>
                                                    <td>{row.competitor}</td>
                                                    <td>{format!("{}", row.points)}</td>
                                                    <td>{row.wins}</td>
                                                    <td>{format!("{:.1}", row.buchholz)}</td>
                                                </tr>
                                            }
                                        }).collect_view()}
                                    </tbody>
                                </table>
                            }.into_any()
                        })}
                    </section>
                </div>
        </section>
    }
}
