//! The leaderboard: every rated competitor with what its games cost and how
//! clean its moves were, the models that have played without a rating, and
//! both as CSV or JSON.

use leptos::prelude::*;
use rbc_wire::{LeaderboardRow, ModelMetrics, Provider};
use serde::Serialize;

use super::{Page, competitor_name, seat_of};
use crate::{ai_api, api, i18n};

/// The ratings and the usage the leaderboard shows.
#[derive(Clone, Copy)]
pub(super) struct Board {
    page: Page,
    ratings: RwSignal<Vec<LeaderboardRow>>,
    metrics: RwSignal<Vec<ModelMetrics>>,
    filter: RwSignal<String>,
}

impl Board {
    pub(super) fn new(page: Page) -> Self {
        let board = Self {
            page,
            ratings: RwSignal::new(Vec::new()),
            metrics: RwSignal::new(Vec::new()),
            filter: RwSignal::new(String::new()),
        };
        board.reload();
        board
    }

    /// Ratings, usage, and the providers that name the rated seats.
    pub(super) fn reload(self) {
        self.page.reload_providers();
        self.page.tasks.spawn(async move {
            match ai_api::leaderboard().await {
                Ok(rows) => self.ratings.set(rows),
                Err(error) => self.page.message.set(error),
            }
            match ai_api::metrics().await {
                Ok(rows) => self.metrics.set(rows),
                Err(error) => self.page.message.set(error),
            }
        });
    }
}

/// One line of the leaderboard or of the unrated models, as shown and
/// exported. The rating fields are empty for a model without a rating.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Line {
    name: String,
    competitor: Option<String>,
    model: String,
    rating: Option<f64>,
    deviation: Option<f64>,
    conservative: Option<f64>,
    last_change: Option<f64>,
    games: Option<i64>,
    legal_rate: Option<f64>,
    moves: i64,
    retried: i64,
    errors: i64,
    average_latency_ms: f64,
    duration_ms: i64,
    turns: i64,
    tokens: i64,
}

impl Line {
    fn new(name: String, model: String, metrics: Option<&ModelMetrics>) -> Self {
        let usage = |read: fn(&ModelMetrics) -> i64| metrics.map_or(0, read);
        Self {
            name,
            competitor: None,
            model,
            rating: None,
            deviation: None,
            conservative: None,
            last_change: None,
            games: None,
            legal_rate: metrics.and_then(|m| m.legal_rate),
            moves: usage(|m| m.plies),
            retried: usage(|m| m.plies - m.clean_plies),
            errors: usage(|m| m.errors),
            average_latency_ms: metrics.map_or(0.0, |m| m.average_latency_ms),
            duration_ms: usage(|m| m.duration_ms),
            turns: usage(|m| m.turns),
            tokens: usage(|m| m.tokens_in + m.tokens_out),
        }
    }
}

/// Every rated competitor with its model's usage, then every model with usage
/// and no rating. A competitor's model is matched by its exact name.
fn lines(
    ratings: &[LeaderboardRow],
    metrics: &[ModelMetrics],
    providers: &[Provider],
) -> Vec<Line> {
    let mut lines: Vec<Line> = ratings
        .iter()
        .map(|row| {
            let model =
                seat_of(&row.competitor).map_or_else(|| row.competitor.clone(), |s| s.model);
            let usage = metrics.iter().find(|m| m.model == model);
            Line {
                competitor: Some(row.competitor.clone()),
                rating: Some(row.rating),
                deviation: Some(row.deviation),
                conservative: Some(row.conservative),
                last_change: row.last_change,
                games: Some(row.games),
                ..Line::new(competitor_name(&row.competitor, providers), model, usage)
            }
        })
        .collect();
    let unrated: Vec<Line> = metrics
        .iter()
        .filter(|m| !m.model.is_empty() && !lines.iter().any(|line| line.model == m.model))
        .map(|m| Line::new(m.model.clone(), m.model.clone(), Some(m)))
        .collect();
    lines.extend(unrated);
    lines
}

/// The lines as CSV, one header row first.
fn csv(lines: &[Line]) -> String {
    let field = |text: String| {
        if text.contains([',', '"', '\n']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let number = |value: Option<f64>| value.map_or_else(String::new, |v| v.to_string());
    let mut out = String::from(
        "name,competitor,model,rating,deviation,conservative,last_change,games,legal_rate,moves,retried,errors,average_latency_ms,duration_ms,turns,tokens\n",
    );
    for line in lines {
        let row = [
            field(line.name.clone()),
            field(line.competitor.clone().unwrap_or_default()),
            field(line.model.clone()),
            number(line.rating),
            number(line.deviation),
            number(line.conservative),
            number(line.last_change),
            line.games.map_or_else(String::new, |g| g.to_string()),
            number(line.legal_rate),
            line.moves.to_string(),
            line.retried.to_string(),
            line.errors.to_string(),
            line.average_latency_ms.to_string(),
            line.duration_ms.to_string(),
            line.turns.to_string(),
            line.tokens.to_string(),
        ];
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

fn percent(rate: Option<f64>) -> String {
    rate.map_or_else(|| "—".into(), |rate| format!("{:.0}%", rate * 100.0))
}

fn latency(line: &Line) -> String {
    if line.turns == 0 {
        "—".into()
    } else {
        format!("{:.0} ms", line.average_latency_ms)
    }
}

fn duration(ms: i64) -> String {
    match ms {
        0 => "—".into(),
        ms if ms < 60_000 => format!("{:.1} s", ms as f64 / 1000.0),
        ms => format!("{} min", ms / 60_000),
    }
}

fn change(change: Option<f64>) -> String {
    change.map_or_else(|| "—".into(), |change| format!("{change:+.0}"))
}

pub(super) fn leaderboard(page: Page, board: Board) -> impl IntoView {
    let t = move |key: &'static str| page.tr(key);
    let shown = move || {
        let filter = board.filter.get().to_lowercase();
        let all = lines(
            &board.ratings.get(),
            &board.metrics.get(),
            &page.providers.get(),
        );
        all.into_iter()
            .filter(|line| {
                filter.is_empty()
                    || line.name.to_lowercase().contains(&filter)
                    || line
                        .competitor
                        .as_ref()
                        .is_some_and(|id| id.to_lowercase().contains(&filter))
            })
            .collect::<Vec<_>>()
    };
    let export = move |json: bool| {
        let all = lines(
            &board.ratings.get_untracked(),
            &board.metrics.get_untracked(),
            &page.providers.get_untracked(),
        );
        if json {
            match serde_json::to_string_pretty(&all) {
                Ok(text) => crate::model::download("leaderboard.json", &text),
                Err(error) => page.message.set(error.to_string()),
            }
        } else {
            crate::model::download("leaderboard.csv", &csv(&all));
        }
    };
    let rebuild = move |_| {
        page.tasks.spawn(async move {
            match api::rebuild_ratings().await {
                Ok(rows) => {
                    board.ratings.set(rows);
                    page.message
                        .set(i18n::t(&page.language.get_untracked(), "tour.rebuilt").to_string());
                }
                Err(error) => page.message.set(error),
            }
        });
    };

    view! {
        <section class="leaderboard">
            <h3>{t("play.leaderboard")}</h3>
            <div class="leaderboard-tools">
                <input
                    class="board-filter"
                    aria-label=t("play.filter")
                    placeholder=t("play.filter")
                    prop:value=move || board.filter.get()
                    on:input=move |event| board.filter.set(event_target_value(&event))
                />
                <button class="leaderboard-csv" on:click=move |_| export(false)>
                    {t("tour.export_csv")}
                </button>
                <button class="leaderboard-json" on:click=move |_| export(true)>
                    {t("tour.export_json")}
                </button>
                <button class="leaderboard-rebuild" on:click=rebuild>
                    {t("tour.rebuild")}
                </button>
            </div>
            <table class="leaderboard-table">
                <thead>
                    <tr>
                        <th>{t("play.competitor")}</th>
                        <th>{t("play.rating")}</th>
                        <th>{t("tour.rd")}</th>
                        <th>{t("play.conservative")}</th>
                        <th>{t("tour.change")}</th>
                        <th>{t("play.games")}</th>
                        <th>{t("play.legal")}</th>
                        <th>{t("tour.retried")}</th>
                        <th>{t("tour.errors")}</th>
                        <th>{t("tour.latency")}</th>
                        <th>{t("tour.time")}</th>
                        <th>{t("play.turns")}</th>
                        <th>{t("play.tokens")}</th>
                    </tr>
                </thead>
                <tbody>
                    {move || {
                        shown()
                            .into_iter()
                            .filter(|line| line.rating.is_some())
                            .map(|line| {
                                let latency = latency(&line);
                                view! {
                                    <tr>
                                        <td title=line.competitor.clone().unwrap_or_default()>{line.name}</td>
                                        <td>{format!("{:.0}", line.rating.unwrap_or_default())}</td>
                                        <td>{format!("{:.0}", line.deviation.unwrap_or_default())}</td>
                                        <td>{format!("{:.0}", line.conservative.unwrap_or_default())}</td>
                                        <td>{change(line.last_change)}</td>
                                        <td>{line.games.unwrap_or_default()}</td>
                                        <td>{percent(line.legal_rate)}</td>
                                        <td>{line.retried}</td>
                                        <td>{line.errors}</td>
                                        <td>{latency}</td>
                                        <td>{duration(line.duration_ms)}</td>
                                        <td>{line.turns}</td>
                                        <td>{line.tokens}</td>
                                    </tr>
                                }
                            })
                            .collect_view()
                    }}
                </tbody>
            </table>
            {move || {
                board.ratings.with(Vec::is_empty).then(|| view! {
                    <p class="muted leaderboard-empty">{t("tour.no_ratings")}</p>
                })
            }}
            {move || {
                let unrated: Vec<Line> = shown().into_iter().filter(|line| line.rating.is_none()).collect();
                (!unrated.is_empty()).then(|| view! {
                    <h4>{t("tour.unrated")}</h4>
                    <table class="unrated-table">
                        <thead>
                            <tr>
                                <th>{t("tour.model")}</th>
                                <th>{t("play.legal")}</th>
                                <th>{t("tour.moves")}</th>
                                <th>{t("tour.retried")}</th>
                                <th>{t("tour.errors")}</th>
                                <th>{t("tour.latency")}</th>
                                <th>{t("tour.time")}</th>
                                <th>{t("play.turns")}</th>
                                <th>{t("play.tokens")}</th>
                            </tr>
                        </thead>
                        <tbody>
                            {unrated.into_iter().map(|line| {
                                let latency = latency(&line);
                                view! {
                                    <tr>
                                        <td>{line.name}</td>
                                        <td>{percent(line.legal_rate)}</td>
                                        <td>{line.moves}</td>
                                        <td>{line.retried}</td>
                                        <td>{line.errors}</td>
                                        <td>{latency}</td>
                                        <td>{duration(line.duration_ms)}</td>
                                        <td>{line.turns}</td>
                                        <td>{line.tokens}</td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                })
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rating(competitor: &str) -> LeaderboardRow {
        serde_json::from_value(serde_json::json!({
            "competitor": competitor, "rating": 1600.0, "deviation": 100.0, "volatility": 0.06,
            "conservative": 1400.0, "games": 3, "last_change": 12.0,
        }))
        .unwrap()
    }

    fn usage(model: &str, plies: i64, clean: i64) -> ModelMetrics {
        serde_json::from_value(serde_json::json!({
            "model": model, "turns": 2, "tokens_in": 30, "tokens_out": 10, "errors": 1,
            "average_latency_ms": 250.0, "duration_ms": 500, "plies": plies,
            "clean_plies": clean, "legal_rate": (clean as f64) / (plies as f64),
        }))
        .unwrap()
    }

    #[test]
    fn a_rated_model_takes_its_own_usage_and_the_rest_are_unrated() {
        let all = lines(
            &[rating("llm:fixture:Quartz")],
            &[usage("Quartz", 4, 3), usage("Quartzite", 2, 2)],
            &[],
        );
        assert_eq!(all.len(), 2);
        assert_eq!(
            (all[0].name.as_str(), all[0].retried, all[0].tokens),
            ("Quartz (fixture)", 1, 40),
            "matched by the exact model name"
        );
        assert_eq!(all[1].model, "Quartzite");
        assert_eq!(all[1].rating, None);
    }

    #[test]
    fn the_csv_has_a_row_per_line_and_quotes_what_needs_it() {
        let all = lines(&[rating("llm:local:a,b")], &[], &[]);
        let text = csv(&all);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].starts_with("name,competitor,model,rating"));
        assert!(
            rows[1].starts_with("\"a,b\",\"llm:local:a,b\",\"a,b\",1600,"),
            "{}",
            rows[1]
        );
    }
}
