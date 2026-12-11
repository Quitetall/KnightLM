//! Game Review: step through a game with the engine's verdict on every move,
//! laid out like Chess.com's review with Lichess's numbers. The coach's
//! summary and the moves that mattered are on top, then the move on the board,
//! the winning-chances graph, both sides' accuracy and the scoresheet. Moving a
//! piece tries your own line from there; stepping on returns to the game.
//!
//! What it shows is worked out in `crate::review`; this is the page.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::latest::spawn_in_view;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, EvalRow, GameReport, MoveLabel};
use crate::board::Board;
use crate::i18n;
use crate::model::{Tab, WorkspaceKind, eval_bar, white_to_move};
use crate::review::{self, Step};
use crate::views::icons::icon;
use crate::views::{AppCtx, AppState};

type Verdict = (GameReport, Vec<EvalRow>);

thread_local! {
    /// Reviews already done this session, by game and depth: coming back to a
    /// review tab does not run the engine over the game again while its moves
    /// are unchanged.
    static DONE: RefCell<HashMap<(i64, u32), Verdict>> = RefCell::new(HashMap::new());
}

/// The game under review, replayed.
#[derive(Clone)]
struct Game {
    white: String,
    black: String,
    result: String,
    event: String,
    start_fen: String,
    variant: String,
    white_first: bool,
    steps: Vec<Step>,
}

impl Game {
    /// Moves in the game.
    fn plies(&self) -> usize {
        self.steps.len() - 1
    }

    /// The player of a colour, or the colour when the game does not say.
    fn name(&self, white: bool, lang: &str) -> String {
        let name = if white { &self.white } else { &self.black };
        if name.trim().is_empty() || name == "?" {
            i18n::t(
                lang,
                if white {
                    "review.white"
                } else {
                    "review.black"
                },
            )
            .to_string()
        } else {
            name.clone()
        }
    }

    /// The SAN of the move at `ply` (0 = the first move); empty past the
    /// replayed moves.
    fn san(&self, ply: usize) -> String {
        self.steps
            .get(ply + 1)
            .and_then(|step| step.played.as_ref())
            .map_or_else(String::new, |played| played.san.clone())
    }

    /// The move at `ply` (0 = the first move) as "12…Qxb2".
    fn named(&self, ply: usize) -> String {
        format!(
            "{}{}",
            review::move_number(ply, &self.start_fen),
            self.san(ply)
        )
    }
}

/// Whether a verdict was made for these moves: Analysis edits a game in place
/// (Edit moves, promoting a variation) under the same id.
fn made_for(report: &GameReport, moves: &[String]) -> bool {
    report
        .moves
        .iter()
        .map(|m| m.san.as_str())
        .eq(moves.iter().map(String::as_str))
}

/// The Review page: the open review tab's game, or a choice of games.
pub fn review(ctx: AppCtx) -> impl IntoView {
    let AppState {
        active_ws,
        workspaces,
        ..
    } = ctx.state;
    let game = Memo::new(move |_| {
        let active = active_ws.get();
        workspaces.with(|list| {
            list.iter()
                .find(|w| w.key == active && w.kind == WorkspaceKind::Review)
                .and_then(|w| w.game_id)
        })
    });
    move || match game.get() {
        Some(id) => review_game(ctx, id).into_any(),
        None => choose(ctx).into_any(),
    }
}

/// No game yet: recent games, or the Library.
fn choose(ctx: AppCtx) -> impl IntoView {
    let AppState {
        home_recent,
        language,
        ..
    } = ctx.state;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    view! {
        <section class="newtab review-choose" aria-labelledby="review-choose-h">
            <h1 id="review-choose-h">{move || tr("review.pick")}</h1>
            <p class="newtab-lede">{move || tr("review.pick_sub")}</p>
            <ul class="newtab-recent">
                {move || {
                    home_recent
                        .get()
                        .into_iter()
                        .map(|g| {
                            let label = format!("{} – {}", g.white, g.black);
                            let title = review_title(&language.get_untracked(), &g.white, &g.black);
                            view! {
                                <li>
                                    <button
                                        class="newtab-game"
                                        data-review-game=g.id.to_string()
                                        on:click=move |_| ctx.open_review.run((g.id, title.clone()))
                                    >
                                        <span class="players">{label}</span>
                                        <span class="result">{g.result.clone()}</span>
                                        <span class="muted">{g.event.clone().unwrap_or_default()}</span>
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()
                }}
            </ul>
            <button class="btn" on:click=move |_| ctx.switch_tab.run(Tab::Database)>
                {move || tr("review.library")}
            </button>
        </section>
    }
}

/// The name of a review tab.
pub fn review_title(lang: &str, white: &str, black: &str) -> String {
    i18n::tf(
        lang,
        "review.tab",
        &[("white", white.to_owned()), ("black", black.to_owned())],
    )
}

/// What the review knows, and where you are in it.
#[derive(Clone, Copy)]
struct Review {
    ctx: AppCtx,
    id: i64,
    game: RwSignal<Option<Result<Game, String>>>,
    /// `Ok(None)` while the engine works.
    verdict: RwSignal<Result<Option<Verdict>, String>>,
    /// The position shown: 0 is the start, `n` follows the `n`th move.
    pos: RwSignal<usize>,
    /// Your own line from `pos`: the moves and the positions after them.
    line: RwSignal<Vec<(String, String)>>,
    line_eval: RwSignal<Option<(f64, String)>>,
    flipped: RwSignal<bool>,
    marks: RwSignal<Vec<brick_chess::Shape>>,
}

impl Review {
    fn lang(self) -> String {
        self.ctx.state.language.get()
    }

    fn with_game<T>(self, f: impl FnOnce(&Game) -> T) -> Option<T> {
        self.game.with(|g| match g {
            Some(Ok(game)) => Some(f(game)),
            _ => None,
        })
    }

    fn with_report<T>(self, f: impl FnOnce(&Verdict) -> T) -> Option<T> {
        self.verdict.with(|v| match v {
            Ok(Some(verdict)) => Some(f(verdict)),
            _ => None,
        })
    }

    /// Show a position of the game, leaving any line of your own.
    fn go(self, to: usize) {
        let last = self
            .game
            .with_untracked(|g| g.as_ref().and_then(|g| g.as_ref().ok()).map(Game::plies))
            .unwrap_or(0);
        self.line.set(Vec::new());
        self.line_eval.set(None);
        self.marks.set(Vec::new());
        self.pos.set(to.min(last));
    }

    /// Load the game, then have the engine go over it (or reuse an earlier review).
    fn load(self) {
        let depth = self.ctx.state.settings_depth.get_untracked().clamp(1, 20);
        self.verdict.set(Ok(None));
        spawn_in_view(async move {
            let (game, sans) = match api::get_game(self.id).await {
                Ok(d) => {
                    let sans = d.sans();
                    let game = Game {
                        white: d.white.clone(),
                        black: d.black.clone(),
                        result: d.result.clone(),
                        event: d.event.clone().unwrap_or_default(),
                        white_first: white_to_move(&d.fen),
                        steps: review::replay(&d.fen, &sans, d.variant_name()),
                        start_fen: d.fen.clone(),
                        variant: d.variant_name().to_owned(),
                    };
                    (game, sans)
                }
                Err(error) => {
                    let _ = self.game.try_set(Some(Err(error)));
                    return;
                }
            };
            let plies = game.plies();
            let _ = self.game.try_set(Some(Ok(game)));
            if plies == 0 {
                return;
            }
            let key = (self.id, depth);
            let done = DONE.with(|d| d.borrow().get(&key).cloned());
            if let Some(done) = done.filter(|(report, _)| made_for(report, &sans[..plies])) {
                let _ = self.verdict.try_set(Ok(Some(done)));
                return;
            }
            let verdict = match api::game_report(self.id, depth).await {
                Ok(mut report) => {
                    // The server replays the moves with its own parser: keep the
                    // moves this board could replay, so each one has a position.
                    report.moves.truncate(plies);
                    match api::evals(self.id, Some(depth)).await {
                        Ok(evals) => {
                            let verdict = (report, evals);
                            DONE.with(|d| d.borrow_mut().insert(key, verdict.clone()));
                            Ok(Some(verdict))
                        }
                        // Shown without the eval bar but not kept, so the next
                        // open tries again instead of keeping an empty bar.
                        Err(_) => Ok(Some((report, Vec::new()))),
                    }
                }
                Err(error) => Err(error),
            };
            let _ = self.verdict.try_set(verdict);
        });
    }

    /// A move made on the board: the game's own next move steps on, anything
    /// else starts or extends your line.
    fn played(self, uci: &str, san: String, fen: String) {
        self.marks.set(Vec::new());
        let pos = self.pos.get_untracked();
        let next = self
            .with_game(|g| g.steps.get(pos + 1).and_then(|s| s.played.clone()))
            .flatten();
        if self.line.with_untracked(Vec::is_empty) && next.is_some_and(|p| p.uci == uci) {
            self.go(pos + 1);
            return;
        }
        self.line.update(|line| line.push((san, fen.clone())));
        self.line_eval.set(None);
        let Some(variant) = self.with_game(|g| g.variant.clone()) else {
            return;
        };
        let moves = self.line.with_untracked(Vec::len);
        spawn_in_view(async move {
            if let Ok(a) = api::analyze(&fen, 14, &variant).await
                && self.line.try_with_untracked(Vec::len) == Some(moves)
            {
                self.line_eval
                    .set(eval_bar(a.score_cp, a.mate, white_to_move(&fen)));
            }
        });
    }
}

fn review_game(ctx: AppCtx, id: i64) -> impl IntoView {
    let rv = Review {
        ctx,
        id,
        game: RwSignal::new(None),
        verdict: RwSignal::new(Ok(None)),
        pos: RwSignal::new(0),
        line: RwSignal::new(Vec::new()),
        line_eval: RwSignal::new(None),
        flipped: RwSignal::new(false),
        marks: RwSignal::new(Vec::new()),
    };
    rv.load();
    keys(rv);
    let language = ctx.state.language;
    view! {
        <section class="review">
            {move || match rv.game.get() {
                None => view! { <p class="muted review-wait" role="status">{move || i18n::t(&language.get(), "review.opening")}</p> }.into_any(),
                Some(Err(error)) => view! { <p class="review-wait" role="alert">{error}</p> }.into_any(),
                Some(Ok(_)) => view! {
                    <div class="review-stage">{stage(rv)}{graph(rv)}</div>
                    {side(rv)}
                }
                .into_any(),
            }}
        </section>
    }
}

/// The side pane: the move on the board stays on top; below it, tabs keep the
/// pane no taller than the board. Hidden panes stay mounted, so a question
/// to the coach survives a look at the moves.
fn side(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let pane = RwSignal::new("overview");
    let has_ai = move || !rv.ctx.state.settings_model.get().trim().is_empty();
    let tab = move |id: &'static str, key: &'static str| {
        view! {
            <button
                type="button"
                role="tab"
                class="review-tab"
                id=format!("review-tab-{id}")
                data-review-tab=id
                aria-controls=format!("review-pane-{id}")
                aria-selected=move || (pane.get() == id).to_string()
                on:click=move |_| pane.set(id)
            >
                {move || i18n::t(&language.get(), key)}
            </button>
        }
    };
    let panel = move |id: &'static str| {
        (
            format!("review-pane-{id}"),
            format!("review-tab-{id}"),
            move || pane.get() != id,
        )
    };
    let (overview_id, overview_by, overview_hidden) = panel("overview");
    let (moves_id, moves_by, moves_hidden) = panel("moves");
    let (ask_id, ask_by, ask_hidden) = panel("ask");
    // Leaving Ask when the model is switched off.
    Effect::new(move |_| {
        if !has_ai() && pane.get_untracked() == "ask" {
            pane.set("overview");
        }
    });
    view! {
        <aside class="review-side">
            {now(rv)}
            <div class="review-tabs" role="tablist" aria-label=move || i18n::t(&language.get(), "review.side")>
                {tab("overview", "review.tab_overview")}
                {tab("moves", "review.moves")}
                {move || has_ai().then(|| tab("ask", "review.tab_ask"))}
            </div>
            <div class="review-pane" role="tabpanel" id=overview_id aria-labelledby=overview_by hidden=overview_hidden>
                {coach(rv)}
                {numbers(rv)}
            </div>
            <div class="review-pane" role="tabpanel" id=moves_id aria-labelledby=moves_by hidden=moves_hidden>
                {sheet(rv)}
            </div>
            {move || has_ai().then(|| view! {
                <div class="review-pane review-ask panel" role="tabpanel" id=ask_id.clone() aria-labelledby=ask_by.clone() hidden=ask_hidden>
                    <h2>{move || i18n::t(&language.get(), "review.ai_title")}</h2>
                    {ai(rv)}
                </div>
            })}
        </aside>
    }
}

/// ← → Home End step through the game (your keybinds), Esc leaves your own
/// line, the flip key turns the board. Keys typed into a field are text.
fn keys(rv: Review) {
    use wasm_bindgen::JsCast;
    let keybinds = rv.ctx.state.keybinds;
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.default_prevented() || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| {
                matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
                    || el.closest("[contenteditable]").ok().flatten().is_some()
            });
        if typing {
            return;
        }
        let key = ev.key();
        let bound = keybinds.get_untracked();
        let pos = rv.pos.get_untracked();
        let in_line = !rv.line.with_untracked(Vec::is_empty);
        if key == "Escape" && in_line {
            rv.go(pos);
        } else if key == bound.previous {
            // Out of your own line first, then back through the game.
            rv.go(if in_line { pos } else { pos.saturating_sub(1) });
        } else if key == bound.next {
            rv.go(pos + 1);
        } else if key == bound.start {
            rv.go(0);
        } else if key == bound.end {
            rv.go(usize::MAX);
        } else if key == bound.flip {
            rv.flipped.update(|f| *f = !*f);
        } else {
            return;
        }
        ev.prevent_default();
    });
    on_cleanup(move || handle.remove());
}

/// The board with its players, eval bar and the buttons that step through.
fn stage(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let shown = Memo::new(move |_| {
        rv.line
            .with(|l| l.last().map(|(_, fen)| fen.clone()))
            .or_else(|| rv.with_game(|g| g.steps[rv.pos.get().min(g.plies())].fen.clone()))
    });
    let eval = Signal::derive(move || {
        if !rv.line.with(Vec::is_empty) {
            return rv.line_eval.get();
        }
        let pos = rv.pos.get();
        let white = rv.with_game(|g| white_to_move(&g.steps[pos.min(g.plies())].fen))?;
        rv.with_report(|(_, evals)| {
            let row = evals.iter().find(|row| row.ply as usize == pos)?;
            eval_bar(row.cp, row.mate, white)
        })
        .flatten()
    });
    let shapes = Signal::derive(move || {
        let pos = rv.pos.get();
        let mut shapes = Vec::new();
        let in_line = !rv.line.with(Vec::is_empty);
        let played = rv
            .with_game(|g| g.steps[pos.min(g.plies())].played.clone())
            .flatten();
        if let (false, Some(played)) = (in_line, played) {
            let squares = |uci: &str| {
                (uci.len() >= 4).then(|| (uci[0..2].to_string(), uci[2..4].to_string()))
            };
            if let Some((from, to)) = squares(&played.uci) {
                shapes.push(brick_chess::Shape::Highlight {
                    squares: vec![from, to],
                    color: "last".into(),
                });
            }
            // What the engine would have played instead.
            let better = rv
                .with_report(|(r, _)| {
                    r.moves
                        .get(pos - 1)
                        .filter(|m| m.lichess != MoveLabel::Best)
                        .and_then(|m| m.best_move.clone())
                })
                .flatten();
            if let Some((from, to)) = better.as_deref().and_then(squares) {
                shapes.push(brick_chess::Shape::Arrow {
                    from,
                    to,
                    color: "green".into(),
                });
            }
        }
        shapes.extend(rv.marks.get());
        shapes
    });
    let player = move |white: bool| {
        view! {
            <div class="review-player">
                <span class=if white { "review-seat white" } else { "review-seat black" } aria-hidden="true"></span>
                <b>{move || rv.with_game(|g| g.name(white, &rv.lang()))}</b>
            </div>
        }
    };
    let step = move |name: &'static str, label: &'static str, to: fn(usize) -> usize| {
        view! {
            <button
                type="button"
                class="btn sm"
                data-review-go=name
                aria-label=move || i18n::t(&language.get(), label)
                title=move || i18n::t(&language.get(), label)
                on:click=move |_| rv.go(to(rv.pos.get_untracked()))
            >
                {icon(name)}
            </button>
        }
    };
    view! {
        {move || player(rv.flipped.get())}
        <Board
            pgn=Signal::derive(String::new)
            load_fen=Signal::derive(move || {
                shown.get().map(|fen| {
                    (fen, rv.with_game(|g| g.variant.clone()).unwrap_or_default())
                })
            })
            orientation=Signal::derive(move || {
                if rv.flipped.get() { "black".to_string() } else { "white".to_string() }
            })
            board_only=true
            resize_key="review"
            eval=eval
            shapes=shapes
            on_shape=Callback::new(move |shape: brick_chess::Shape| {
                rv.marks.update(|marks| match marks.iter().position(|m| *m == shape) {
                    Some(at) => {
                        marks.remove(at);
                    }
                    None => marks.push(shape),
                });
            })
            on_move=Callback::new(move |(uci, san, fen): (String, String, String)| {
                rv.played(&uci, san, fen);
            })
            lang=language.into()
        />
        {move || player(!rv.flipped.get())}
        <div class="review-steps">
            {step("first", "review.first", |_| 0)}
            {step("prev", "review.prev", |p| p.saturating_sub(1))}
            {step("next", "review.next", |p| p + 1)}
            {step("last", "review.last", |_| usize::MAX)}
            <button
                type="button"
                class="btn sm quiet"
                data-review-go="flip"
                on:click=move |_| rv.flipped.update(|f| *f = !*f)
            >
                {icon("flip")}
                <span>{move || i18n::t(&language.get(), "review.flip")}</span>
            </button>
        </div>
    }
}

/// The coach: what happened, in a few sentences, and the moves to look at.
fn coach(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let tr = move |key: &'static str| move || i18n::t(&language.get(), key);
    view! {
        <details class="panel review-coach" open>
            <summary><h2>{tr("review.coach")}</h2></summary>
            {move || match rv.verdict.get() {
                Err(error) => view! {
                    <div class="review-failed" role="alert">
                        <p>{tr("review.failed")}" "{error}</p>
                        <div class="row">
                            <button type="button" class="btn primary sm" on:click=move |_| rv.load()>{tr("review.retry")}</button>
                            <button type="button" class="btn sm" on:click=move |_| rv.ctx.switch_tab.run(Tab::Settings)>{tr("review.settings")}</button>
                        </div>
                    </div>
                }.into_any(),
                Ok(None) if rv.with_game(Game::plies) == Some(0) => {
                    view! { <p class="muted">{tr("review.empty")}</p> }.into_any()
                }
                Ok(None) => view! {
                    <p class="review-wait" role="status">
                        {move || i18n::tf(&language.get(), "review.loading", &[("depth", rv.ctx.state.settings_depth.get().clamp(1, 20).to_string())])}
                    </p>
                    <div class="review-busy" aria-hidden="true"></div>
                }.into_any(),
                Ok(Some((report, _))) => {
                    let words = rv.with_game(|g| summary(&report, g, &rv.lang())).unwrap_or_default();
                    let moments = review::key_moments(&report, 6);
                    view! {
                        {words.into_iter().map(|s| view! { <p>{s}</p> }).collect_view()}
                        {(!moments.is_empty()).then(|| view! {
                            <h3>{tr("review.moments")}</h3>
                            <div class="review-moments">
                                {moments.into_iter().map(|ply| {
                                    let label = report.moves[ply].lichess;
                                    let name = rv.with_game(|g| g.named(ply)).unwrap_or_default();
                                    view! {
                                        <button
                                            type="button"
                                            class=format!("btn sm review-moment {label}")
                                            data-moment=ply.to_string()
                                            on:click=move |_| rv.go(ply + 1)
                                        >
                                            {name}<span class="review-glyph">{review::glyph(label)}</span>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        })}
                    }.into_any()
                }
            }}
        </details>
    }
}

/// The prompt behind "Explain this move", from the engine's verdict on it.
fn explain_prompt(rv: Review, ply: usize) -> Option<(String, String, String)> {
    let lang = rv.lang();
    let report = rv.verdict.with(|v| {
        v.as_ref()
            .ok()
            .and_then(|v| v.as_ref().map(|(r, _)| r.clone()))
    })?;
    let mv = report.moves.get(ply)?.clone();
    rv.with_game(|g| {
        let before = g.steps.get(ply)?.fen.clone();
        let named = g.named(ply);
        let side = g.name(white_to_move(&before), &lang);
        let best = mv
            .best_move
            .as_deref()
            .filter(|best| *best != mv.uci)
            .and_then(|best| review::san_of(&before, best, &g.variant));
        let label = i18n::t(&lang, review::label_key(mv.lichess)).to_owned();
        let mut prompt = i18n::tf(
            &lang,
            "review.ai_explain_prompt",
            &[
                ("move", named.clone()),
                ("side", side),
                ("label", label),
                ("before", format!("{:.0}", mv.win_before)),
                ("after", format!("{:.0}", mv.win_after)),
            ],
        );
        if let Some(best) = best {
            prompt.push(' ');
            prompt.push_str(&i18n::tf(
                &lang,
                "review.ai_explain_best",
                &[("best", best)],
            ));
        }
        let shown = i18n::tf(&lang, "review.ai_explain_shown", &[("move", named)]);
        Some((prompt, shown, before))
    })
    .flatten()
}

/// The answer of an assistant turn once it is stored: its text, or its error.
/// Gives up after two minutes.
async fn finished_turn(session: &str, turn: &str) -> Result<String, String> {
    for _ in 0..240 {
        gloo_timers::future::TimeoutFuture::new(500).await;
        let turns = crate::ai_api::list_ai_turns(session).await?;
        if let Some(found) = turns.into_iter().find(|t| t.id == turn) {
            if let Some(error) = found
                .error_json
                .filter(|e| !e.trim().is_empty() && e != "null")
            {
                return Err(error);
            }
            if !found.content.trim().is_empty() {
                return Ok(found.content);
            }
        }
    }
    Err("no answer after two minutes".into())
}

/// Ask the model about this game: "Explain this move" and questions of your
/// own, through the assistant's provider, in one assistant session per review.
/// Shown only when a model is set up in Settings.
fn ai(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let tr = move |key: &'static str| move || i18n::t(&language.get(), key);
    let session = StoredValue::new(None::<String>);
    let turns = RwSignal::new(Vec::<(bool, String)>::new());
    let busy = RwSignal::new(false);
    let question = RwSignal::new(String::new());
    let ask = move |prompt: String, shown: String, fen: String| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        turns.update(|t| t.push((true, shown)));
        // Outlives the view: a write is finished even if the view closes.
        spawn_local(async move {
            let id = match session.get_value() {
                Some(id) => Ok(id),
                None => {
                    let title = rv
                        .with_game(|g| {
                            format!("Review: {} – {}", g.name(true, "en"), g.name(false, "en"))
                        })
                        .unwrap_or_else(|| "Review".into());
                    crate::ai_api::create_ai_session(&title, "chat")
                        .await
                        .map(|s| {
                            session.set_value(Some(s.id.clone()));
                            s.id
                        })
                }
            };
            let answer = match id {
                Ok(id) => {
                    match crate::ai_api::send_ai_message(&id, &prompt, Some(&fen), None, None).await
                    {
                        Ok(reply) => {
                            match (reply.reply, reply.error, reply.assistant_turn) {
                                (Some(text), _, _) if !text.trim().is_empty() => Ok(text),
                                (_, Some(error), _) => Err(error),
                                // The turn runs on: wait for it to be stored.
                                (_, _, Some(turn)) => finished_turn(&id, &turn.id).await,
                                _ => Err(i18n::t(&language.get_untracked(), "review.ai_empty")
                                    .to_owned()),
                            }
                        }
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            };
            let text = match answer {
                Ok(text) => text,
                Err(error) => i18n::tf(
                    &language.get_untracked(),
                    "review.ai_failed",
                    &[("error", error)],
                ),
            };
            turns.update(|t| t.push((false, text)));
            busy.set(false);
        });
    };
    let can_explain = move || {
        rv.pos.get() > 0 && rv.line.with(Vec::is_empty) && matches!(rv.verdict.get(), Ok(Some(_)))
    };
    view! {
        <section class="review-ai">
            <ol class="review-ai-turns" aria-live="polite">
                {move || turns.get().into_iter().map(|(you, text)| view! {
                    <li class=if you { "review-ai-you" } else { "review-ai-coach" } inner_html=crate::markdown::render(&text)></li>
                }).collect_view()}
                {move || busy.get().then(|| view! { <li class="review-ai-coach review-ai-busy" role="status">{tr("review.ai_thinking")}</li> })}
            </ol>
            <form
                class="review-ai-ask"
                on:submit=move |ev| {
                    ev.prevent_default();
                    let text = question.get_untracked();
                    if text.trim().is_empty() {
                        return;
                    }
                    question.set(String::new());
                    let fen = rv.with_game(|g| g.steps.get(rv.pos.get_untracked().min(g.plies())).map(|s| s.fen.clone())).flatten().unwrap_or_default();
                    let lang = language.get_untracked();
                    let context = rv.with_game(|g| {
                        let pos = rv.pos.get_untracked().min(g.plies());
                        let moves: Vec<String> = g.steps[1..=pos].iter().filter_map(|s| s.played.as_ref().map(|p| p.san.clone())).collect();
                        i18n::tf(&lang, "review.ai_context", &[
                            ("white", g.name(true, &lang)),
                            ("black", g.name(false, &lang)),
                            ("moves", moves.join(" ")),
                        ])
                    }).unwrap_or_default();
                    ask(format!("{context}\n\n{}", text.trim()), text.trim().to_owned(), fen);
                }
            >
                <button
                    type="button"
                    class="btn primary sm"
                    data-review-ai="explain"
                    disabled=move || !can_explain() || busy.get()
                    on:click=move |_| {
                        if let Some((prompt, shown, fen)) = explain_prompt(rv, rv.pos.get_untracked() - 1) {
                            ask(prompt, shown, fen);
                        }
                    }
                >
                    {move || match rv.with_game(|g| rv.pos.get().checked_sub(1).map(|p| g.named(p.min(g.plies().saturating_sub(1))))).flatten() {
                        Some(name) if can_explain() => i18n::tf(&language.get(), "review.ai_explain", &[("move", name)]),
                        _ => i18n::t(&language.get(), "review.ai_explain_pick").to_owned(),
                    }}
                </button>
                <label class="sr-only" for="review-ai-question">{tr("review.ai_ask_label")}</label>
                <input
                    id="review-ai-question"
                    type="text"
                    placeholder=tr("review.ai_ask_placeholder")
                    prop:value=move || question.get()
                    on:input=move |ev| question.set(event_target_value(&ev))
                />
                <button type="submit" class="btn sm" disabled=move || busy.get()>{tr("review.ai_ask")}</button>
            </form>
        </section>
    }
}

/// The coach's sentences about the whole game.
fn summary(report: &GameReport, game: &Game, lang: &str) -> Vec<String> {
    let mut out = Vec::new();
    match review::turning_point(report) {
        Some(ply) => {
            let m = &report.moves[ply];
            let side = game.name(review::is_white(ply, game.white_first), lang);
            out.push(i18n::tf(
                lang,
                "review.turned",
                &[
                    ("move", game.named(ply)),
                    ("side", side),
                    ("from", review::pct(m.win_before)),
                    ("to", review::pct(m.win_after)),
                ],
            ));
        }
        None => out.push(i18n::t(lang, "review.no_errors").to_string()),
    }
    if let (Some(w), Some(b)) = (report.white_accuracy, report.black_accuracy) {
        let (first, second, key) = if (w - b).abs() < 3.0 {
            (w, b, "review.even")
        } else if w > b {
            (w, b, "review.more_accurate")
        } else {
            (b, w, "review.more_accurate")
        };
        out.push(i18n::tf(
            lang,
            key,
            &[
                ("side", game.name(w > b, lang)),
                ("a", review::pct(first)),
                ("b", review::pct(second)),
            ],
        ));
    }
    out
}

/// The move on the board: its badge, the engine's verdict and your own line.
fn now(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    view! {
        <section class="panel review-now" aria-live="polite">
            {move || {
                let lang = rv.lang();
                let pos = rv.pos.get();
                if pos == 0 {
                    return view! { <p class="review-move"><b>{i18n::t(&lang, "review.start")}</b></p> }.into_any();
                }
                let ply = pos - 1;
                let Some((name, side, fen)) = rv.with_game(|g| {
                    let ply = ply.min(g.plies().saturating_sub(1));
                    (g.named(ply), g.name(review::is_white(ply, g.white_first), &lang), g.steps[ply].fen.clone())
                }) else {
                    return ().into_any();
                };
                let verdict = rv.with_report(|(r, _)| r.moves.get(ply).cloned()).flatten();
                let Some(m) = verdict else {
                    return view! { <p class="review-move"><b>{name}</b></p> }.into_any();
                };
                let better = m.best_move.as_deref()
                    .filter(|_| m.lichess != MoveLabel::Best)
                    .and_then(|uci| rv.with_game(|g| review::san_of(&fen, uci, &g.variant)).flatten());
                let words = match m.lichess {
                    MoveLabel::Best => i18n::t(&lang, "review.engine_choice").to_string(),
                    label if label.is_error() => i18n::tf(&lang, "review.fell", &[
                        ("side", side),
                        ("from", review::pct(m.win_before)),
                        ("to", review::pct(m.win_after)),
                    ]),
                    _ => i18n::tf(&lang, "review.kept", &[("side", side), ("to", review::pct(m.win_after))]),
                };
                let label = m.lichess;
                view! {
                    <p class="review-move">
                        <b>{name}</b>
                        <span class=format!("review-badge {label}")>
                            {review::glyph(label)}" "{i18n::t(&lang, review::label_key(label))}
                        </span>
                    </p>
                    <p>
                        {words}
                        {better.map(|san| format!(" {}", i18n::tf(&lang, "review.best_was", &[("san", san)])))}
                    </p>
                }.into_any()
            }}
            {move || {
                let line = rv.line.get();
                if line.is_empty() {
                    return view! { <p class="muted review-try">{move || i18n::t(&language.get(), "review.try")}</p> }.into_any();
                }
                let moves = line.iter().map(|(san, _)| san.clone()).collect::<Vec<_>>().join(" ");
                view! {
                    <div class="review-line">
                        <span>{move || i18n::tf(&language.get(), "review.your_line", &[("moves", moves.clone())])}</span>
                        <button type="button" class="btn sm" data-review-go="back" on:click=move |_| rv.go(rv.pos.get_untracked())>
                            {move || i18n::t(&language.get(), "review.back")}
                        </button>
                    </div>
                }.into_any()
            }}
        </section>
    }
}

/// The winning-chances graph, both accuracies and the count of each label.
/// The win-chance graph under the board; a click jumps to that move.
fn graph(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let tr = move |key: &'static str| move || i18n::t(&language.get(), key);
    move || {
        let (report, _) = rv.verdict.get().ok().flatten()?;
        let white_first = rv.with_game(|g| g.white_first)?;
        let series = review::white_series(&report, white_first);
        let n = series.len().saturating_sub(1).max(1) as f64;
        let x = move |i: usize| i as f64 / n * 100.0;
        let points = series
            .iter()
            .enumerate()
            .map(|(i, w)| format!("{:.2},{:.2}", x(i), 100.0 - w))
            .collect::<Vec<_>>()
            .join(" ");
        let dots = report
            .moves
            .iter()
            .enumerate()
            .filter(|(_, m)| m.lichess.is_error())
            .map(|(ply, m)| {
                let w = series.get(ply + 1).copied().unwrap_or(50.0);
                let style = format!("left:{:.2}%;top:{:.2}%", x(ply + 1), 100.0 - w);
                view! { <span class=format!("review-dot {}", m.lichess) style=style aria-hidden="true"></span> }
            })
            .collect_view();
        let jump = move |ev: leptos::ev::MouseEvent| {
            use wasm_bindgen::JsCast;
            let Some(el) = ev
                .current_target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            let r = el.get_bounding_client_rect();
            if r.width() > 0.0 {
                let at = ((f64::from(ev.client_x()) - r.left()) / r.width()).clamp(0.0, 1.0);
                rv.go((at * n).round() as usize);
            }
        };
        Some(view! {
            <div class="review-graph-wrap">
                <div class="review-graph" role="img" aria-label=tr("review.graph") title=tr("review.graph") on:click=jump>
                    <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
                        <line class="review-mid" x1="0" x2="100" y1="50" y2="50" vector-effect="non-scaling-stroke"></line>
                        <polyline class="review-curve" points=points vector-effect="non-scaling-stroke"></polyline>
                    </svg>
                    {dots}
                    <span class="review-cursor" style=move || format!("left:{:.2}%", x(rv.pos.get())) aria-hidden="true"></span>
                </div>
            </div>
        })
    }
}

fn numbers(rv: Review) -> impl IntoView {
    let language = rv.ctx.state.language;
    let tr = move |key: &'static str| move || i18n::t(&language.get(), key);
    move || {
        let (report, _) = rv.verdict.get().ok().flatten()?;
        let (white, black) =
            rv.with_game(|g| (g.name(true, &rv.lang()), g.name(false, &rv.lang())))?;
        let (white_name, black_name) = (white.clone(), black.clone());
        let w_counts = review::tally(&report.white_counts);
        let b_counts = review::tally(&report.black_counts);
        let acc = |a: Option<f64>| a.map_or("–".to_string(), review::pct);
        Some(view! {
            <section class="panel review-numbers">
                // Each side's accuracy, large, as on Home.
                <dl class="home-acc review-acc">
                    <div>
                        <dt>{move || i18n::tf(&language.get(), "review.accuracy_of", &[("name", white_name.clone())])}</dt>
                        <dd data-accuracy="white">{acc(report.white_accuracy)}</dd>
                    </div>
                    <div>
                        <dt>{move || i18n::tf(&language.get(), "review.accuracy_of", &[("name", black_name.clone())])}</dt>
                        <dd data-accuracy="black">{acc(report.black_accuracy)}</dd>
                    </div>
                </dl>
                <table class="review-table">
                    <thead>
                        <tr><td></td><th scope="col">{white}</th><th scope="col">{black}</th></tr>
                    </thead>
                    <tbody>
                        {review::LABELS.into_iter().enumerate().map(|(i, label)| view! {
                            <tr data-label=label.to_string()>
                                <th scope="row">
                                    <span class=format!("review-badge {label}")>{review::glyph(label)}</span>
                                    {tr(review::label_key(label))}
                                </th>
                                <td>{w_counts[i]}</td>
                                <td>{b_counts[i]}</td>
                            </tr>
                        }).collect_view()}
                    </tbody>
                </table>
                <p class="review-rule">{tr("review.rule")}</p>
            </section>
        })
    }
}

/// The scoresheet: every move with its glyph; the one on the board is marked.
fn sheet(rv: Review) -> impl IntoView {
    let list = NodeRef::<leptos::html::Ol>::new();
    // Keep the current move in view inside the sheet, without moving the page.
    Effect::new(move |_| {
        rv.pos.track();
        rv.verdict.track();
        let Some(ol) = list.get() else {
            return;
        };
        request_animation_frame(move || {
            use wasm_bindgen::JsCast;
            let Some(el) = ol
                .query_selector("[aria-current]")
                .ok()
                .flatten()
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                ol.set_scroll_top(0);
                return;
            };
            let (top, height, view) = (
                el.offset_top() - ol.offset_top(),
                el.offset_height(),
                ol.client_height(),
            );
            if top < ol.scroll_top() || top + height > ol.scroll_top() + view {
                ol.set_scroll_top(top - view / 2);
            }
        });
    });
    view! {
        <section class="panel review-sheet">
            <h2>{move || i18n::t(&rv.lang(), "review.moves")}</h2>
            <ol node_ref=list>
                {move || {
                    let rows = rv.with_game(|g| {
                        // Cells are plies; a game that Black starts leaves White's first cell empty.
                        let mut cells: Vec<Option<usize>> = Vec::new();
                        if !g.white_first {
                            cells.push(None);
                        }
                        cells.extend((0..g.plies()).map(Some));
                        cells
                            .chunks(2)
                            .map(|pair| {
                                let first = pair.iter().flatten().next().copied().unwrap_or(0);
                                let number = review::move_number(first, &g.start_fen)
                                    .trim_end_matches(['.', '…'])
                                    .to_string();
                                let names: Vec<Option<(usize, String)>> = pair
                                    .iter()
                                    .map(|ply| {
                                        ply.map(|ply| (ply, g.san(ply)))
                                    })
                                    .collect();
                                (number, names)
                            })
                            .collect::<Vec<_>>()
                    }).unwrap_or_default();
                    rows.into_iter().map(|(number, names)| view! {
                        <li>
                            <span class="review-no">{number}"."</span>
                            {names.into_iter().map(|cell| match cell {
                                None => view! { <span class="review-gap">"…"</span> }.into_any(),
                                Some((ply, san)) => {
                                    let label = Memo::new(move |_| {
                                        rv.with_report(|(r, _)| r.moves.get(ply).map(|m| m.lichess))
                                            .flatten()
                                            .unwrap_or_default()
                                    });
                                    view! {
                                        <button
                                            type="button"
                                            class=move || format!("review-san {}", label.get())
                                            data-ply=(ply + 1).to_string()
                                            aria-current=move || (rv.pos.get() == ply + 1).then_some("true")
                                            on:click=move |_| rv.go(ply + 1)
                                        >
                                            {san}
                                            <span class="review-glyph">{move || {
                                                // "Best" is most moves; the sheet marks only the errors.
                                                let label = label.get();
                                                if label.is_error() { review::glyph(label) } else { "" }
                                            }}</span>
                                        </button>
                                    }.into_any()
                                }
                            }).collect_view()}
                        </li>
                    }).collect_view()
                }}
            </ol>
            {move || rv.with_game(|g| {
                let line = [g.result.clone(), g.event.clone()]
                    .into_iter()
                    .filter(|s| !s.trim().is_empty() && s != "?" && s != "*")
                    .collect::<Vec<_>>()
                    .join(", ");
                (!line.is_empty()).then(|| view! { <p class="muted review-result">{line}</p> })
            })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{AnalyzedMove, LabelCounts};
    use crate::model::START_FEN;

    fn moves(sans: &[&str]) -> Vec<String> {
        sans.iter().map(|san| san.to_string()).collect()
    }

    fn report(sans: &[&str]) -> GameReport {
        GameReport {
            moves: sans
                .iter()
                .enumerate()
                .map(|(ply, san)| AnalyzedMove {
                    ply,
                    san: san.to_string(),
                    uci: String::new(),
                    lichess: MoveLabel::Best,
                    win_before: 50.0,
                    win_after: 50.0,
                    accuracy: 100.0,
                    best_move: None,
                })
                .collect(),
            white_accuracy: None,
            black_accuracy: None,
            lichess_counts: LabelCounts::default(),
            expected_points_counts: LabelCounts::default(),
            white_counts: LabelCounts::default(),
            black_counts: LabelCounts::default(),
        }
    }

    #[test]
    fn a_verdict_is_kept_only_for_the_moves_it_was_made_for() {
        let done = report(&["f3", "e5", "g4", "Qh4#"]);
        assert!(made_for(&done, &moves(&["f3", "e5", "g4", "Qh4#"])));
        // Edited in Analysis to another game of the same length.
        assert!(!made_for(&done, &moves(&["f4", "e5", "g4", "Qh4#"])));
        assert!(!made_for(&done, &moves(&["f3", "e5", "g4"])));
    }

    #[test]
    fn a_move_past_the_replayed_game_names_no_move() {
        let sans = moves(&["e4", "e5"]);
        let game = Game {
            white: String::new(),
            black: String::new(),
            result: String::new(),
            event: String::new(),
            start_fen: START_FEN.into(),
            variant: "standard".into(),
            white_first: true,
            steps: review::replay(START_FEN, &sans, "standard"),
        };
        assert_eq!(game.named(1), "1…e5");
        assert_eq!(game.named(2), "2.");
        assert_eq!(game.san(7), "");
    }
}
