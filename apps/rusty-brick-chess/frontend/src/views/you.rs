//! "Your chess", the top of Home: the game you left, how you have been playing,
//! puzzles made from your own mistakes, the openings you get and the study you
//! are in. The server works the numbers out (`/api/you`); this is the page.

use crate::latest::Tasks;
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::JsCast;

use crate::ai_api;
use crate::api::{self, LabelCounts, You, YourGame, YourMistake};
use crate::board::Board;
use crate::i18n;
use crate::model::Tab;
use crate::views::mistakes::{Solved, Solver, fetch_you, played, read_solved, unsolved};
use crate::views::play::seats::{is_local, orientation, seat_name, your_color};
use crate::views::{AppCtx, review::review_title};

/// Puzzles shown at a time.
const PUZZLES: usize = 3;
/// Unfinished games looked at before giving up on finding one to resume.
const LOOK_AT: usize = 3;

/// The study you last changed, and the chapter you were on.
#[derive(Clone)]
struct InStudy {
    id: String,
    title: String,
    chapter: String,
    at: usize,
    of: usize,
}

#[derive(Clone, Copy)]
struct Page {
    ctx: AppCtx,
    tasks: Tasks,
    you: RwSignal<Option<Result<You, String>>>,
    /// An unfinished game, as the match API gives it.
    live: RwSignal<Option<Value>>,
    study: RwSignal<Option<InStudy>>,
    solved: RwSignal<Solved>,
    /// The mistake open in the solver, if any.
    solver: Solver,
}

impl Page {
    fn tr(self, key: &'static str) -> &'static str {
        i18n::t(&self.ctx.state.language.get(), key)
    }

    fn tf(self, key: &'static str, args: &[(&str, String)]) -> String {
        i18n::tf(&self.ctx.state.language.get(), key, args)
    }

    fn with_you<T>(self, f: impl FnOnce(&You) -> T) -> Option<T> {
        self.you.with(|you| match you {
            Some(Ok(you)) => Some(f(you)),
            _ => None,
        })
    }

    fn review(self, id: i64, white: &str, black: &str) {
        let lang = self.ctx.state.language.get_untracked();
        crate::handlers::open_review(self.ctx.state)((id, review_title(&lang, white, black)));
    }

    fn load_live(self) {
        self.tasks.spawn(async move {
            let Ok(rows) = ai_api::list_ai_matches().await else {
                return;
            };
            let human = |row: &Value, key: &str| {
                row[key]
                    .as_str()
                    .and_then(|json| serde_json::from_str::<Value>(json).ok())
                    .is_some_and(|seat| seat["kind"] == "human")
            };
            let open = rows.iter().filter(|row| {
                row["ended"].is_null() && (human(row, "white_json") || human(row, "black_json"))
            });
            for id in open.filter_map(|row| row["id"].as_str()).take(LOOK_AT) {
                let Ok(game) = ai_api::get_ai_match(id).await else {
                    continue;
                };
                let begun = game["moves"].as_array().is_some_and(|m| !m.is_empty());
                let playable = game["tournament"] != true && game["result"].is_null();
                if begun && playable {
                    self.live.set(Some(game));
                    return;
                }
            }
        });
    }

    fn load_study(self) {
        self.tasks.spawn(async move {
            let Ok(studies) = api::list_studies().await else {
                return;
            };
            let Some(study) = studies.into_iter().max_by_key(|s| s.updated) else {
                return;
            };
            let chapters = api::list_chapters(&study.id).await.unwrap_or_default();
            let at = api::last_chapter(&study.id)
                .and_then(|id| chapters.iter().position(|c| c.id == id))
                .unwrap_or(0);
            let Some(chapter) = chapters.get(at) else {
                return;
            };
            self.study.set(Some(InStudy {
                id: study.id,
                title: study.title,
                chapter: chapter.title.clone(),
                at: at + 1,
                of: chapters.len(),
            }));
        });
    }
}

pub fn your_chess(ctx: AppCtx) -> impl IntoView {
    let tasks = Tasks::new();
    let solved = RwSignal::new(read_solved());
    let page = Page {
        ctx,
        tasks,
        you: RwSignal::new(None),
        live: RwSignal::new(None),
        study: RwSignal::new(None),
        solved,
        solver: Solver::new(ctx, tasks, solved, RwSignal::new(None)),
    };
    page.load_live();
    page.load_study();
    fetch_you(ctx, tasks, page.you);
    // The lead card follows your last game, not every reload of the page's data:
    // rebuilding it (and its board) on an unchanged reload would loop.
    let last = Memo::new(move |_| {
        page.you.with(|you| {
            you.as_ref()
                .and_then(|you| you.as_ref().ok())
                .and_then(|you| you.recent.first().cloned())
        })
    });
    view! {
        <h1 class="home-title">{move || page.tr("you.title")}</h1>
        {move || hero(page, last.get())}
        {move || match page.you.get() {
            None => ().into_any(),
            Some(Err(error)) => view! { <p class="home-card" role="alert">{error}</p> }.into_any(),
            Some(Ok(you)) => match you.recent.first().cloned() {
                None => nobody(page).into_any(),
                Some(last) => cards(page, last, you).into_any(),
            },
        }}
        {puzzles(page)}
        {move || openings(page)}
    }
}

/// The game you left, or a way into a new one.
fn hero(page: Page, last: Option<YourGame>) -> AnyView {
    let ctx = page.ctx;
    let Some(game) = page.live.get() else {
        // No game to resume: the last one you played, as the mockup's lead card.
        if let Some(last) = last.filter(|game| game.fen.is_some()) {
            return last_hero(page, last).into_any();
        }
        return view! {
            <div class="home-card home-start">
                <h2>{move || page.tr("you.start")}</h2>
                <div class="home-actions">
                    <button class="btn primary" data-home="play" on:click=move |_| crate::handlers::switch_tab(ctx.state)(Tab::Play)>
                        {move || page.tr("you.play")}
                    </button>
                    <button class="btn" data-home="puzzles" on:click=move |_| crate::handlers::switch_tab(ctx.state)(Tab::Puzzles)>
                        {move || page.tr("home.solve")}
                    </button>
                </div>
            </div>
        }
        .into_any();
    };
    let id = game["id"].as_str().unwrap_or("").to_owned();
    let title = format!(
        "{} – {}",
        seat_name(&game["white"]),
        seat_name(&game["black"])
    );
    let number = (game["moves"].as_array().map_or(0, Vec::len) / 2 + 1).to_string();
    let turn = match (your_color(&game), game["turn"].as_str()) {
        (Some(you), Some(turn)) if you == turn => "you.move_yours",
        (Some(_), _) => "you.move_theirs",
        (None, Some("black")) => "you.move_black",
        _ => "you.move_white",
    };
    debug_assert!(is_local(&game) || your_color(&game).is_some());
    view! {
        <div class="home-card home-hero-game">
            {still_board(
                game["fen"].as_str().unwrap_or_default().to_owned(),
                orientation(&game, false),
            )}
            <div>
                <p class="muted">{move || page.tr("you.unfinished")}</p>
                <h2>{title}</h2>
                <p>{move || page.tf(turn, &[("n", number.clone())])}</p>
                <div class="home-actions">
                    <button
                        class="btn primary"
                        data-home="resume"
                        on:click=move |_| {
                            ctx.state.play_match_id.set(Some(id.clone()));
                            crate::handlers::switch_tab(ctx.state)(Tab::Play);
                        }
                    >
                        {move || page.tr("you.resume")}
                    </button>
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// The lead card without a game to resume: your last game's final position,
/// a way to review it and a way into a new one.
fn last_hero(page: Page, game: YourGame) -> impl IntoView {
    let ctx = page.ctx;
    let (outcome, them) = result_of(&game);
    let names = [("white", game.white.clone()), ("black", game.black.clone())];
    let title = move || page.tf("db.vs", &names);
    let opening = game.opening.clone();
    let YourGame {
        id,
        white,
        black,
        fen,
        as_white,
        ..
    } = game;
    view! {
        <div class="home-card home-hero-game" data-home="last-hero">
            {still_board(fen.unwrap_or_default(), side(as_white))}
            <div>
                <p class="muted">{move || page.tr("you.last")}</p>
                <h2>{title}</h2>
                <p>
                    {move || page.tf(outcome, &[("name", them.clone())])}
                    {opening.map(|name| format!(" {name}."))}
                </p>
                <div class="home-actions">
                    <button class="btn primary" data-home="play" on:click=move |_| crate::handlers::switch_tab(ctx.state)(Tab::Play)>
                        {move || page.tr("you.play")}
                    </button>
                    <button class="btn" data-home="review-last" on:click=move |_| page.review(id, &white, &black)>
                        {move || page.tr("you.review_last")}
                    </button>
                </div>
            </div>
        </div>
    }
}

/// The key that says how your game went, and the other player's name.
fn result_of(game: &YourGame) -> (&'static str, String) {
    let them = if game.as_white {
        &game.black
    } else {
        &game.white
    };
    let key = match game.outcome.as_str() {
        "won" => "you.won_against",
        "lost" => "you.lost_to",
        "drawn" => "you.drew_with",
        _ => "you.unfinished_with",
    };
    (key, them.clone())
}

/// "3 best moves, 1 inaccuracy, 0 mistakes, 0 blunders" for your moves.
fn counts_line(page: Page, counts: &LabelCounts) -> String {
    let lang = page.ctx.state.language.get();
    [
        (counts.best, "you.n_best_1", "you.n_best"),
        (counts.inaccuracy, "you.n_inaccuracy_1", "you.n_inaccuracy"),
        (counts.mistake, "you.n_mistake_1", "you.n_mistake"),
        (counts.blunder, "you.n_blunder_1", "you.n_blunder"),
    ]
    .map(|(n, one, many)| i18n::tn(&lang, n, one, many, &[]))
    .join(", ")
}

/// A picture of a position: not a control, so nothing in it takes focus.
fn still_board(fen: String, side: &'static str) -> impl IntoView {
    view! {
        <div class="home-still" aria-hidden="true" prop:inert=true>
            <Board
                pgn=Signal::derive(String::new)
                load_fen=Signal::derive(move || Some((fen.clone(), "standard".to_owned())))
                orientation=Signal::derive(move || side.to_owned())
                board_only=true
                read_only=true
            />
        </div>
    }
}

/// None of the games are yours yet.
fn nobody(page: Page) -> impl IntoView {
    view! {
        <div class="home-card" data-home="nobody">
            <h2>{move || page.tr("you.nobody")}</h2>
            <p class="muted">{move || page.tr("you.nobody_sub")}</p>
            <div class="home-actions">
                <button
                    class="btn"
                    on:click=move |_| {
                        let found = document().query_selector(".home details").ok().flatten();
                        if let Some(details) = found
                            && let Some(details) = details.dyn_ref::<web_sys::Element>()
                        {
                            let _ = details.set_attribute("open", "");
                            details.scroll_into_view();
                        }
                    }
                >
                    {move || page.tr("you.who")}
                </button>
            </div>
        </div>
    }
}

fn cards(page: Page, last: YourGame, you: You) -> impl IntoView {
    let study = move || page.study.get().map(|s| study_card(page, s));
    view! {
        <div class="home-cards">
            {last_game(page, last)}
            {form(page, &you)}
            {study}
        </div>
    }
}

fn last_game(page: Page, game: YourGame) -> impl IntoView {
    let (outcome, them) = result_of(&game);
    let opponent = them.clone();
    let opening = game.opening.clone();
    let numbers = game.accuracy.zip(game.their_accuracy);
    let counts = game.counts.as_ref().map(|c| counts_line(page, c));
    let YourGame {
        id, white, black, ..
    } = game;
    view! {
        <article class="home-card" data-home="last">
            <h2>{move || page.tr("you.last")}</h2>
            <p>{move || page.tf(outcome, &[("name", opponent.clone())])}</p>
            {opening.map(|name| view! { <p class="muted">{name}</p> })}
            {match numbers {
                Some((mine, theirs)) => view! {
                    <dl class="home-acc">
                        <div><dt>{move || page.tr("you.you")}</dt><dd>{format!("{mine:.0}")}</dd></div>
                        <div><dt>{them}</dt><dd>{format!("{theirs:.0}")}</dd></div>
                    </dl>
                    <p class="muted">{move || page.tr("you.accuracy")}</p>
                    {counts.clone().map(|line| view! { <p class="home-counts">{line}</p> })}
                }
                .into_any(),
                None => view! { <p class="muted">{move || page.tr("you.unreviewed")}</p> }.into_any(),
            }}
            <div class="home-actions">
                <button class="btn" data-home="review" on:click=move |_| page.review(id, &white, &black)>
                    {move || page.tr("review.open")}
                </button>
            </div>
        </article>
    }
}

const CHART: (f64, f64) = (260.0, 56.0);

/// The points of the accuracy line, oldest first, scaled to fill the chart.
fn chart_points(values: &[f64]) -> Vec<(f64, f64)> {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (high - low).max(1.0);
    let step = CHART.0 / (values.len().max(2) - 1) as f64;
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = CHART.1 - 4.0 - (v - low) / span * (CHART.1 - 8.0);
            (i as f64 * step, y)
        })
        .collect()
}

fn form(page: Page, you: &You) -> impl IntoView + use<> {
    let count = |n: usize, label: &'static str| view! { <span><b>{n}</b>" "{move || page.tr(label)}</span> };
    let accuracy: Vec<f64> = you.recent.iter().rev().filter_map(|g| g.accuracy).collect();
    let chart = (accuracy.len() > 1).then(|| {
        let mean = accuracy.iter().sum::<f64>() / accuracy.len() as f64;
        let points = chart_points(&accuracy)
            .iter()
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect::<Vec<_>>()
            .join(" ");
        let args = [
            ("n", accuracy.len().to_string()),
            ("mean", format!("{mean:.0}")),
        ];
        view! {
            <svg
                class="home-chart"
                viewBox=format!("-3 0 {} {}", CHART.0 + 6.0, CHART.1)
                preserveAspectRatio="none"
                aria-hidden="true"
            >
                <polyline points=points fill="none" vector-effect="non-scaling-stroke"></polyline>
            </svg>
            <p class="muted">{move || page.tf("you.chart", &args)}</p>
        }
    });
    let missing = chart
        .is_none()
        .then(|| view! { <p class="muted">{move || page.tr("you.chart_none")}</p> });
    view! {
        <article class="home-card" data-home="form">
            <h2>{move || page.tr("you.form")}</h2>
            <p class="home-record">
                {count(you.wins, "you.won")}
                {count(you.draws, "you.drawn")}
                {count(you.losses, "you.lost")}
            </p>
            {chart}
            {missing}
        </article>
    }
}

fn study_card(page: Page, study: InStudy) -> impl IntoView {
    let place = [
        ("at", study.at.to_string()),
        ("of", study.of.to_string()),
        ("chapter", study.chapter),
    ];
    let id = study.id;
    // How far through the study you are, as the mockup's bar.
    let done = format!("width: {}%", study.at * 100 / study.of.max(1));
    view! {
        <article class="home-card" data-home="study">
            <h2>{move || page.tr("you.study")}</h2>
            <p>{study.title}</p>
            <p class="muted">{move || page.tf("you.chapter", &place)}</p>
            <div class="home-progress" aria-hidden="true"><div style=done></div></div>
            <div class="home-actions">
                <button
                    class="btn"
                    on:click=move |_| {
                        crate::views::study::open_next(&id);
                        crate::handlers::switch_tab(page.ctx.state)(Tab::Study);
                    }
                >
                    {move || page.tr("you.study_open")}
                </button>
            </div>
        </article>
    }
}

/// Your mistakes as puzzles, unsolved ones first met.
fn puzzles(page: Page) -> impl IntoView {
    let left = Memo::new(move |_| {
        page.you
            .with(|you| page.solved.with(|solved| unsolved(you, solved)))
    });
    let any = Memo::new(move |_| {
        page.solver.current.with(Option::is_some) || left.with(|left| !left.is_empty())
    });
    view! {
        <Show when=move || any.get()>
            <section class="home-puzzles" aria-labelledby="home-puzzles-h">
                <h2 id="home-puzzles-h">{move || page.tr("you.puzzles")}</h2>
                {move || match page.solver.current.get() {
                    Some(mistake) => solver(page, mistake, left).into_any(),
                    None => view! {
                        <div class="home-cards">
                            {left.get().into_iter().take(PUZZLES).map(|m| puzzle_card(page, m)).collect_view()}
                        </div>
                    }
                    .into_any(),
                }}
            </section>
        </Show>
    }
}

pub(crate) fn side(as_white: bool) -> &'static str {
    if as_white { "white" } else { "black" }
}

fn puzzle_card(page: Page, mistake: YourMistake) -> impl IntoView {
    let name = mistake.opponent.clone();
    let shown = played(&mistake);
    let fen = mistake.fen.clone();
    let as_white = mistake.as_white;
    view! {
        <article class="home-card home-puzzle">
            {still_board(fen, side(as_white))}
            <h3>{move || page.tf("you.puzzle_from", &[("name", name.clone())])}</h3>
            <p class="muted">{move || page.tf("you.puzzle_ask", &[("move", shown.clone())])}</p>
            <div class="home-actions">
                <button class="btn" data-home="solve" on:click=move |_| page.solver.start(mistake.clone())>
                    {move || page.tr("you.solve")}
                </button>
            </div>
        </article>
    }
}

fn solver(page: Page, mistake: YourMistake, left: Memo<Vec<YourMistake>>) -> impl IntoView {
    let solver = page.solver;
    let shown = played(&mistake);
    let key = (mistake.game_id, mistake.ply);
    let next = move || left.get().into_iter().find(|m| (m.game_id, m.ply) != key);
    let face = side(mistake.as_white);
    let opponent = mistake.opponent.clone();
    let id = mistake.game_id;
    view! {
        <div class="home-card home-hero-game home-solver" data-state=move || solver.state.get().as_str()>
            <div class="home-solver-board">
                <Board
                    pgn=Signal::derive(String::new)
                    load_fen=Signal::derive(move || Some((solver.load.get(), "standard".to_owned())))
                    orientation=Signal::derive(move || face.to_owned())
                    board_only=true
                    interaction_disabled=Signal::derive(move || solver.done())
                    shapes=Signal::derive(move || solver.shapes(false))
                    on_move=Callback::new(move |(_, san, after): (String, String, String)| solver.on_move(san, after))
                />
            </div>
            <div>
                <h3>{move || page.tf("you.puzzle_from", &[("name", opponent.clone())])}</h3>
                <p role="status">{move || solver.said(&shown)}</p>
                <div class="home-actions">
                    <Show when=move || !solver.done()>
                        <button class="btn" data-home="show" on:click=move |_| solver.show()>
                            {move || page.tr("you.show")}
                        </button>
                    </Show>
                    <Show when=move || solver.done() && next().is_some()>
                        <button class="btn primary" data-home="next" on:click=move |_| {
                            if let Some(m) = next() {
                                solver.start(m);
                            }
                        }>
                            {move || page.tr("puzzles.next")}
                        </button>
                    </Show>
                    <button class="btn" on:click={
                        let opponent = mistake.opponent.clone();
                        move |_| {
                            let you = i18n::t(&page.ctx.state.language.get_untracked(), "you.you").to_owned();
                            let (white, black) = if mistake.as_white {
                                (you, opponent.clone())
                            } else {
                                (opponent.clone(), you)
                            };
                            page.review(id, &white, &black);
                        }
                    }>
                        {move || page.tr("review.open")}
                    </button>
                    <button class="btn" data-home="close" on:click=move |_| solver.close()>
                        {move || page.tr("common.close")}
                    </button>
                </div>
            </div>
        </div>
    }
}

fn openings(page: Page) -> Option<impl IntoView> {
    let rows = page.with_you(|you| you.openings.clone())?;
    if rows.is_empty() {
        return None;
    }
    Some(view! {
        <section class="home-card" data-home="openings">
            <h2>{move || page.tr("you.openings")}</h2>
            <div class="home-scroll">
                <table class="home-table">
                    <thead>
                        <tr>
                            <th scope="col">{move || page.tr("you.opening")}</th>
                            <th scope="col">{move || page.tr("you.as")}</th>
                            <th scope="col" class="r">{move || page.tr("you.games")}</th>
                            <th scope="col" class="r">{move || page.tr("you.score")}</th>
                            <th scope="col">{move || page.tr("you.results")}</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rows.into_iter().map(|o| {
                            let n = o.wins + o.draws + o.losses;
                            let score = (o.wins as f64 + o.draws as f64 / 2.0) / n.max(1) as f64 * 100.0;
                            let words = [
                                ("w", o.wins.to_string()),
                                ("d", o.draws.to_string()),
                                ("l", o.losses.to_string()),
                            ];
                            let bar = [("w", o.wins), ("d", o.draws), ("l", o.losses)]
                                .into_iter()
                                .filter(|(_, n)| *n > 0)
                                .map(|(class, n)| view! { <i class=class style=format!("flex-grow:{n}")>{n}</i> })
                                .collect_view();
                            view! {
                                <tr>
                                    <th scope="row">{o.name}</th>
                                    <td>{move || i18n::side(&page.ctx.state.language.get(), o.as_white)}</td>
                                    <td class="r">{n}</td>
                                    <td class="r">{format!("{score:.0}%")}</td>
                                    <td>
                                        <span class="home-wdl" role="img" aria-label=move || page.tf("you.wdl", &words)>{bar}</span>
                                    </td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
        </section>
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chart_fills_its_box_oldest_to_newest() {
        let points = chart_points(&[60.0, 90.0, 75.0]);
        assert_eq!(points[0], (0.0, CHART.1 - 4.0));
        assert_eq!(points[1], (CHART.0 / 2.0, 4.0));
        assert_eq!(points[2].0, CHART.0);
        // Two equal games draw a flat line rather than dividing by nothing.
        assert!(
            chart_points(&[80.0, 80.0])
                .iter()
                .all(|(_, y)| y.is_finite())
        );
    }
}
