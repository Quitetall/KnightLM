//! "Your chess", the top of Home: the game you left, how you have been playing,
//! puzzles made from your own mistakes, the openings you get and the study you
//! are in. The server works the numbers out (`/api/you`); this is the page.

use std::collections::BTreeSet;

use crate::latest::spawn_in_view;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::JsCast;

use crate::ai_api;
use crate::api::{self, LabelCounts, You, YourGame, YourMistake};
use crate::board::Board;
use crate::i18n;
use crate::model::Tab;
use crate::review;
use crate::views::play::seats::{is_local, orientation, seat_name, your_color};
use crate::views::{AppCtx, review::review_title};

/// Mistakes you have since found the answer to, remembered on this device.
const SOLVED_KEY: &str = "rbc.home.solved";
/// Puzzles shown at a time.
const PUZZLES: usize = 3;
/// Unfinished games looked at before giving up on finding one to resume.
const LOOK_AT: usize = 3;

pub(crate) type Solved = BTreeSet<(i64, usize)>;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

pub(crate) fn read_solved() -> Solved {
    storage()
        .and_then(|s| s.get_item(SOLVED_KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Remembers the solved set on this device; Home and Puzzles share it.
pub(crate) fn save_solved(solved: &Solved) {
    if let Some(storage) = storage()
        && let Ok(raw) = serde_json::to_string(solved)
    {
        let _ = storage.set_item(SOLVED_KEY, &raw);
    }
}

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
    you: RwSignal<Option<Result<You, String>>>,
    /// An unfinished game, as the match API gives it.
    live: RwSignal<Option<Value>>,
    study: RwSignal<Option<InStudy>>,
    solved: RwSignal<Solved>,
    solving: RwSignal<Option<YourMistake>>,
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
        self.ctx
            .open_review
            .run((id, review_title(&lang, white, black)));
    }

    fn load_live(self) {
        spawn_in_view(async move {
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
                    let _ = self.live.try_set(Some(game));
                    return;
                }
            }
        });
    }

    fn load_study(self) {
        // Outlives the view: a write is finished even if the view closes.
        spawn_local(async move {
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
            let _ = self.study.try_set(Some(InStudy {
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
    let page = Page {
        ctx,
        you: RwSignal::new(None),
        live: RwSignal::new(None),
        study: RwSignal::new(None),
        solved: RwSignal::new(read_solved()),
        solving: RwSignal::new(None),
    };
    page.load_live();
    page.load_study();
    // Again when games come in or you change who you are.
    let asked = StoredValue::new(0u32);
    Effect::new(move |_| {
        ctx.state.home_refresh.track();
        ctx.state.accounts.track();
        let player = ctx.state.profile_player.get();
        asked.update_value(|n| *n += 1);
        let request = asked.get_value();
        spawn_in_view(async move {
            let you = api::you(player.trim()).await;
            if asked.try_get_value() == Some(request) {
                let _ = page.you.try_set(Some(you));
            }
        });
    });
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
            Some(Ok(you)) if you.recent.is_empty() => nobody(page).into_any(),
            Some(Ok(you)) => cards(page, you).into_any(),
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
                    <button class="btn primary" data-home="play" on:click=move |_| ctx.switch_tab.run(Tab::Play)>
                        {move || page.tr("you.play")}
                    </button>
                    <button class="btn" data-home="puzzles" on:click=move |_| ctx.switch_tab.run(Tab::Puzzles)>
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
                page,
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
                            ctx.switch_tab.run(Tab::Play);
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
    let them = if game.as_white {
        &game.black
    } else {
        &game.white
    }
    .clone();
    let outcome = match game.outcome.as_str() {
        "won" => "you.won_against",
        "lost" => "you.lost_to",
        "drawn" => "you.drew_with",
        _ => "you.unfinished_with",
    };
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
            {still_board(page, fen.unwrap_or_default(), side(as_white))}
            <div>
                <p class="muted">{move || page.tr("you.last")}</p>
                <h2>{title}</h2>
                <p>
                    {move || page.tf(outcome, &[("name", them.clone())])}
                    {opening.map(|name| format!(" {name}."))}
                </p>
                <div class="home-actions">
                    <button class="btn primary" data-home="play" on:click=move |_| ctx.switch_tab.run(Tab::Play)>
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

/// "3 best moves, 1 inaccuracy, 0 mistakes, 0 blunders" for your moves.
fn counts_line(page: Page, counts: &LabelCounts) -> String {
    let part = |n: usize, one: &'static str, many: &'static str| {
        page.tf(if n == 1 { one } else { many }, &[("n", n.to_string())])
    };
    [
        part(counts.best, "you.n_best_1", "you.n_best"),
        part(counts.inaccuracy, "you.n_inaccuracy_1", "you.n_inaccuracy"),
        part(counts.mistake, "you.n_mistake_1", "you.n_mistake"),
        part(counts.blunder, "you.n_blunder_1", "you.n_blunder"),
    ]
    .join(", ")
}

/// A picture of a position: not a control, so nothing in it takes focus.
fn still_board(page: Page, fen: String, side: &'static str) -> impl IntoView {
    view! {
        <div class="home-still" aria-hidden="true" prop:inert=true>
            <Board
                pgn=Signal::derive(String::new)
                load_fen=Signal::derive(move || Some((0, fen.clone(), "standard".to_owned())))
                orientation=Signal::derive(move || side.to_owned())
                board_only=true
                read_only=true
                lang=page.ctx.state.language.into()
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

fn cards(page: Page, you: You) -> impl IntoView {
    let last = you.recent[0].clone();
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
    let them = if game.as_white {
        &game.black
    } else {
        &game.white
    }
    .clone();
    let outcome = match game.outcome.as_str() {
        "won" => "you.won_against",
        "lost" => "you.lost_to",
        "drawn" => "you.drew_with",
        _ => "you.unfinished_with",
    };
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
                        page.ctx.switch_tab.run(Tab::Study);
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
        page.with_you(|you| {
            page.solved.with(|solved| {
                you.mistakes
                    .iter()
                    .filter(|m| !solved.contains(&(m.game_id, m.ply)))
                    .cloned()
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_default()
    });
    let any = Memo::new(move |_| {
        page.solving.with(Option::is_some) || left.with(|left| !left.is_empty())
    });
    view! {
        <Show when=move || any.get()>
            <section class="home-puzzles" aria-labelledby="home-puzzles-h">
                <h2 id="home-puzzles-h">{move || page.tr("you.puzzles")}</h2>
                {move || match page.solving.get() {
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

/// "18.Rh6" for the move you played.
pub(crate) fn played(m: &YourMistake) -> String {
    format!("{}{}", number(&m.fen), m.played)
}

/// The number of the move about to be made in a position: "18." or "18…".
pub(crate) fn number(fen: &str) -> String {
    let n = fen.split_whitespace().nth(5).unwrap_or("1");
    let dots = if crate::model::white_to_move(fen) {
        "."
    } else {
        "…"
    };
    format!("{n}{dots}")
}

fn puzzle_card(page: Page, mistake: YourMistake) -> impl IntoView {
    let name = mistake.opponent.clone();
    let shown = played(&mistake);
    let fen = mistake.fen.clone();
    let as_white = mistake.as_white;
    view! {
        <article class="home-card home-puzzle">
            {still_board(page, fen, side(as_white))}
            <h3>{move || page.tf("you.puzzle_from", &[("name", name.clone())])}</h3>
            <p class="muted">{move || page.tf("you.puzzle_ask", &[("move", shown.clone())])}</p>
            <div class="home-actions">
                <button class="btn" data-home="solve" on:click=move |_| page.solving.set(Some(mistake.clone()))>
                    {move || page.tr("you.solve")}
                </button>
            </div>
        </article>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Try {
    Waiting,
    Wrong,
    Found,
    Shown,
}

fn solver(page: Page, mistake: YourMistake, left: Memo<Vec<YourMistake>>) -> impl IntoView {
    let state = RwSignal::new(Try::Waiting);
    // Loading the position again takes a wrong move back.
    let load = RwSignal::new((0u32, mistake.fen.clone()));
    let best = review::san_of(&mistake.fen, &mistake.best, "standard").unwrap_or_default();
    let answer = format!("{}{best}", number(&mistake.fen));
    let shown = played(&mistake);
    let (fen, uci) = (mistake.fen.clone(), mistake.best.clone());
    let key = (mistake.game_id, mistake.ply);
    let done = move || matches!(state.get(), Try::Found | Try::Shown);
    let on_move = move |(_, san, after): (String, String, String)| {
        if state.get_untracked() == Try::Found || state.get_untracked() == Try::Shown {
            return;
        }
        // The check and mate marks may differ between the two spellings.
        let plain = |s: &str| s.trim_end_matches(['+', '#']).to_owned();
        if plain(&san) == plain(&best) {
            load.update(|l| l.1 = after);
            state.set(Try::Found);
            page.solved.update(|solved| {
                solved.insert(key);
            });
            page.solved.with_untracked(save_solved);
        } else {
            state.set(Try::Wrong);
            let fen = fen.clone();
            set_timeout(
                move || {
                    if state.try_get_untracked() == Some(Try::Wrong) {
                        load.set((load.get_untracked().0 + 1, fen));
                    }
                },
                std::time::Duration::from_millis(500),
            );
        }
    };
    let arrow = Signal::derive(move || {
        if state.get() != Try::Shown {
            return Vec::new();
        }
        vec![brick_chess::Shape::Arrow {
            from: uci[0..2].to_owned(),
            to: uci[2..4].to_owned(),
            color: "green".into(),
        }]
    });
    let said = move || match state.get() {
        Try::Waiting => page.tf("you.puzzle_ask", &[("move", shown.clone())]),
        Try::Wrong => page.tr("you.wrong").to_owned(),
        Try::Found => page.tf("you.found", &[("move", answer.clone())]),
        Try::Shown => page.tf("you.shown", &[("move", answer.clone())]),
    };
    let next = move || left.get().into_iter().find(|m| (m.game_id, m.ply) != key);
    let face = side(mistake.as_white);
    let opponent = mistake.opponent.clone();
    let (white, black) = if mistake.as_white {
        ("You".to_owned(), mistake.opponent.clone())
    } else {
        (mistake.opponent.clone(), "You".to_owned())
    };
    let id = mistake.game_id;
    view! {
        <div class="home-card home-hero-game home-solver" data-state=move || match state.get() {
            Try::Waiting => "waiting",
            Try::Wrong => "wrong",
            Try::Found => "found",
            Try::Shown => "shown",
        }>
            <div class="home-solver-board">
                <Board
                    pgn=Signal::derive(String::new)
                    load_fen=Signal::derive(move || {
                        let (n, fen) = load.get();
                        Some((n, fen, "standard".to_owned()))
                    })
                    orientation=Signal::derive(move || face.to_owned())
                    board_only=true
                    interaction_disabled=Signal::derive(done)
                    shapes=arrow
                    on_move=Callback::new(on_move)
                    lang=page.ctx.state.language.into()
                />
            </div>
            <div>
                <h3>{move || page.tf("you.puzzle_from", &[("name", opponent.clone())])}</h3>
                <p role="status">{said}</p>
                <div class="home-actions">
                    <Show when=move || !done()>
                        <button class="btn" data-home="show" on:click=move |_| {
                            load.update(|l| l.0 += 1);
                            state.set(Try::Shown);
                        }>{move || page.tr("you.show")}</button>
                    </Show>
                    <Show when=move || done() && next().is_some()>
                        <button class="btn primary" data-home="next" on:click=move |_| page.solving.set(next())>
                            {move || page.tr("you.next")}
                        </button>
                    </Show>
                    <button class="btn" on:click=move |_| page.review(id, &white, &black)>
                        {move || page.tr("review.open")}
                    </button>
                    <button class="btn" data-home="close" on:click=move |_| page.solving.set(None)>
                        {move || page.tr("you.close")}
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
                                    <td>{move || page.tr(if o.as_white { "review.white" } else { "review.black" })}</td>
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

    #[test]
    fn a_mistake_is_named_with_its_move_number() {
        let fen = |turn: &str| format!("8/8/8/8/8/8/8/K1k5 {turn} - - 0 18");
        assert_eq!(number(&fen("w")), "18.");
        assert_eq!(number(&fen("b")), "18…");
    }
}
