//! The Tournaments page: model tournaments, their pairings and standings, and the
//! leaderboard across every rated game.

use crate::latest::spawn_in_view;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::ai_api;
use crate::i18n;
use crate::views::AppCtx;

pub fn tournaments(ctx: AppCtx) -> impl IntoView {
    let language = ctx.language;
    let message = ctx.status;
    let board_rows = RwSignal::new(Vec::<ai_api::LeaderboardRow>::new());
    let board_metrics = RwSignal::new(Vec::<ai_api::ModelMetrics>::new());
    let board_filter = RwSignal::new(String::new());
    let tournaments = RwSignal::new(Vec::<serde_json::Value>::new());
    let tournament_id = RwSignal::new(None::<String>);
    let tournament_detail = RwSignal::new(None::<serde_json::Value>);
    let tour_name = RwSignal::new(String::new());
    let tour_format = RwSignal::new("double-round-robin".to_string());
    let tour_competitors = RwSignal::new(String::new());
    let tour_log = RwSignal::new(Vec::<String>::new());
    let tour_busy = RwSignal::new(false);

    let reload_board = move || {
        spawn_in_view(async move {
            if let Ok(rows) = ai_api::leaderboard().await {
                board_rows.set(rows);
            }
            if let Ok(rows) = ai_api::metrics().await {
                board_metrics.set(rows);
            }
        });
    };
    let reload_tournaments = move || {
        spawn_in_view(async move {
            if let Ok(list) = ai_api::list_tournaments().await {
                tournaments.set(list);
            }
        });
    };

    let load_tournament = move |id: String| {
        spawn_in_view(async move {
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
        spawn_local(async move {
            let response = ai_api::tournament_action(&id, action).await;
            if tournament_id.try_get_untracked().flatten().as_deref() == Some(&id) {
                match response {
                    Ok(value) => {
                        let status = value["status"].as_str().unwrap_or_default();
                        let line = if action == "step" {
                            let started = value["started"].as_array().map_or(0, Vec::len);
                            let advanced = value["advanced"].as_u64().unwrap_or_default();
                            let completed = value["completed"].as_u64().unwrap_or_default();
                            format!(
                                "step: started {started} game(s), advanced {advanced}, completed {completed}"
                            )
                        } else {
                            format!("{action}: {status}")
                        };
                        let errors: Vec<_> = value["errors"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .collect();
                        message.set(if errors.is_empty() {
                            line.clone()
                        } else {
                            errors.join(" · ")
                        });
                        tour_log.update(|lines| {
                            lines.push(line);
                            lines.extend(errors.into_iter().map(str::to_owned));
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
                                            let legal = metrics
                                                .iter()
                                                .find(|m| row.competitor.contains(&m.model))
                                                .and_then(|m| m.legal_rate)
                                                .map(|rate| format!("{:.0}%", rate * 100.0))
                                                .unwrap_or_else(|| "—".to_string());
                                            let matched = metrics.iter().find(|m| row.competitor.contains(&m.model));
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
                                    let competitors: Vec<String> = tour_competitors
                                        .get_untracked()
                                        .split(',')
                                        .map(str::trim)
                                        .filter(|c| !c.is_empty())
                                        .map(str::to_string)
                                        .collect();
                                    let log = tour_log;
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_local(async move {
                                        match ai_api::create_tournament(&name, &format, &competitors).await {
                                            Ok(value) => {
                                                reload_tournaments();
                                                if let Some(id) = value.get("id").and_then(|id| id.as_str()) {
                                                    tournament_id.set(Some(id.to_string()));
                                                    log.update(|lines| lines.push(format!("created {name} ({format})")));
                                                }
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
                                {move || i18n::t(&language.get(), "play.pause")}
                            </button>
                            <button class="tournament-export" on:click=move |_| {
                                if let Some(id) = tournament_id.get_untracked() {
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_local(async move {
                                        match ai_api::tournament_pgn(&id).await {
                                            Ok(pgn) => crate::model::download_pgn("match.pgn", &pgn),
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
                                let list = tournaments.get();
                                if list.is_empty() {
                                    return view! { <li class="muted">{move || i18n::t(&language.get(), "play.no_tournaments")}</li> }.into_any();
                                }
                                list.into_iter().map(|row| {
                                    let id = row.get("id").and_then(|id| id.as_str()).unwrap_or("").to_string();
                                    let id_click = id.clone();
                                    let name = row.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                                    let status = row.get("status").and_then(|s| s.as_str()).unwrap_or("").to_string();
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
                        {move || tournament_detail.get().map(|detail| {
                            let rounds = detail
                                .get("tournament")
                                .and_then(|t| t.get("schedule"))
                                .and_then(|s| s.get("rounds"))
                                .and_then(|r| r.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let last = rounds.last().cloned().unwrap_or(serde_json::Value::Null);
                            let pairings = last
                                .get("games")
                                .and_then(|g| g.as_array())
                                .cloned()
                                .unwrap_or_default();
                            view! {
                                <ol class="pairings">
                                    {pairings.into_iter().map(|game| {
                                        let white = game.get("white").and_then(|w| w.as_str()).unwrap_or("").to_string();
                                        let black = game.get("black").and_then(|b| b.as_str()).unwrap_or("").to_string();
                                        let outcome = match game.get("outcome").and_then(|o| o.as_str()) {
                                            Some("White") => "1-0",
                                            Some("Black") => "0-1",
                                            Some("Draw") => "½-½",
                                            _ => "·",
                                        };
                                        view! { <li class="pairing">{format!("{white} — {black}  {outcome}")}</li> }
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
                            let rows = detail.get("standings").and_then(|s| s.as_array()).cloned().unwrap_or_default();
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
                                        {rows.into_iter().map(|row| {
                                            let name = row.get("competitor").and_then(|c| c.as_str()).unwrap_or("").to_string();
                                            let points = row.get("points").and_then(|p| p.as_f64()).unwrap_or(0.0);
                                            let wins = row.get("wins").and_then(|w| w.as_i64()).unwrap_or(0);
                                            let buchholz = row.get("buchholz").and_then(|b| b.as_f64()).unwrap_or(0.0);
                                            view! {
                                                <tr>
                                                    <td>{name}</td>
                                                    <td>{format!("{points}")}</td>
                                                    <td>{wins}</td>
                                                    <td>{format!("{buchholz:.1}")}</td>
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
