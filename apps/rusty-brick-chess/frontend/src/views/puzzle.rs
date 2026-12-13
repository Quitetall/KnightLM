use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::{Latest, Tasks, spawn_detached};
use crate::model::*;
use crate::views::AppState;
use crate::views::PuzzlesState;
use crate::views::SettingsState;
use crate::views::ShellState;
use crate::views::mistakes::{Solver, fetch_you, played, read_solved, unsolved};
use crate::views::number_input::{on_number_commit, on_number_input};
use crate::views::you::side;
use leptos::prelude::*;

pub fn puzzle(ctx: AppState) -> impl IntoView {
    let ShellState { status, .. } = ctx.shell;
    let PuzzlesState {
        attempts,
        puzzle,
        puzzle_csv,
        puzzle_delta,
        puzzle_orientation,
        puzzle_pgn,
        puzzle_recorded,
        puzzle_san,
        puzzle_solution,
        puzzle_state,
        puzzle_step,
        puzzle_theme,
        puzzle_themes,
        show_solution,
        ..
    } = ctx.puzzles;
    let SettingsState {
        language,
        puzzle_rating,
        ..
    } = ctx.settings;
    let tasks = Tasks::new();
    // The board back at the puzzle's start, for a new try.
    let restart = move |fen: &str, sans: &[String], has_setup: bool| {
        let start = usize::from(has_setup);
        puzzle_step.set(start);
        puzzle_state.set(PuzzleState::Waiting);
        puzzle_recorded.set(false);
        puzzle_delta.set(None);
        puzzle_pgn.set(line_pgn(fen, &sans[..start.min(sans.len())], "standard"));
    };
    let puzzle_load = Latest::new();
    let load = move |_| {
        let theme = puzzle_theme.get_untracked();
        let theme = if theme.is_empty() { None } else { Some(theme) };
        let rating = puzzle_rating.get_untracked();
        let ticket = puzzle_load.ticket();
        tasks.spawn(async move {
            let result = api::next_puzzle(Some(rating), theme.as_deref()).await;
            if !ticket.current() {
                return;
            }
            match result {
                Ok(Some(p)) => {
                    let ucis: Vec<String> = p.moves.split_whitespace().map(str::to_owned).collect();
                    let sans: Vec<String> =
                        p.moves_san.split_whitespace().map(str::to_owned).collect();
                    // With a setup move first, you answer it, so you play the other side.
                    let has_setup = ucis.len() > 1;
                    puzzle_orientation.set(side(white_to_move(&p.fen) != has_setup).into());
                    puzzle_solution.set(ucis);
                    puzzle_san.set(sans.clone());
                    restart(&p.fen, &sans, has_setup);
                    show_solution.set(false);
                    puzzle.set(Some(p));
                }
                Ok(None) => status.set(i18n::t(&language.get(), "status.m15").into()),
                Err(e) => status.set(e),
            }
        });
    };

    let retry = move |_| {
        let Some(p) = puzzle.get_untracked() else {
            return;
        };
        let has_setup = puzzle_solution.with_untracked(|ucis| ucis.len() > 1);
        restart(&p.fen, &puzzle_san.get_untracked(), has_setup);
    };

    // A try is scored once, by its first result.
    let record = move |id: String, solved: bool| {
        if puzzle_recorded.get_untracked() {
            return;
        }
        puzzle_recorded.set(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::puzzle_attempt(&id, solved).await {
                Ok((before, after)) => {
                    // The before/after line belongs to this try only; the
                    // rating is yours and always moves.
                    let same_try = puzzle_recorded.get_untracked()
                        && puzzle.with_untracked(|p| p.as_ref().is_some_and(|p| p.id == id));
                    if same_try {
                        puzzle_delta.set(Some((before, after)));
                    }
                    puzzle_rating.set(after);
                    if let Ok(list) = api::puzzle_attempts(8).await {
                        attempts.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    };

    let on_puzzle_move = move |(uci, _san, _fen): (String, String, String)| {
        let Some(p) = puzzle.get_untracked() else {
            return;
        };
        let solution = puzzle_solution.get_untracked();
        let step = puzzle_step.get_untracked();
        if step >= solution.len() {
            return;
        }
        if solution[step] == uci {
            let mut next = step + 1;
            if next < solution.len() {
                // The opponent's reply is part of the solution line.
                next += 1;
                let sans = puzzle_san.get_untracked();
                let upto = next.min(sans.len());
                puzzle_pgn.set(line_pgn(&p.fen, &sans[..upto], "standard"));
            }
            puzzle_step.set(next);
            if next >= solution.len() {
                puzzle_state.set(PuzzleState::Solved);
                record(p.id, true);
            } else {
                puzzle_state.set(PuzzleState::Correct);
            }
        } else {
            puzzle_state.set(PuzzleState::Wrong);
            record(p.id, false);
        }
    };

    let feedback = move || match puzzle_state.get() {
        PuzzleState::Correct => i18n::t(&language.get(), "puzzles.correct").to_owned(),
        PuzzleState::Wrong => i18n::tf(
            &language.get(),
            "puzzles.wrong",
            &[("line", puzzle_san.get().join(" "))],
        ),
        PuzzleState::Solved => match puzzle_delta.get() {
            Some((before, after)) => i18n::tf(
                &language.get(),
                "puzzles.solved_rating",
                &[("before", before.to_string()), ("after", after.to_string())],
            ),
            None => i18n::t(&language.get(), "puzzles.solved").to_owned(),
        },
        PuzzleState::Waiting => String::new(),
    };
    // A hint marks the piece that moves next in the solution.
    let hint = RwSignal::new(false);
    Effect::new(move |_| {
        puzzle_step.track();
        puzzle.track();
        hint.set(false);
    });
    let hint_shape = Signal::derive(move || {
        if !hint.get() {
            return Vec::new();
        }
        let step = puzzle_step.get();
        puzzle_solution.with(|s| {
            s.get(step)
                .and_then(|uci| crate::board::uci_squares(uci))
                .map(|(from, _)| {
                    vec![brick_chess::Shape::Circle {
                        square: from.to_owned(),
                        color: "yellow".into(),
                    }]
                })
                .unwrap_or_default()
        })
    });
    // Solved in a row, from the newest attempt back.
    let streak = move || attempts.with(|list| list.iter().take_while(|a| a.solved).count());
    let mine = Mine::new(ctx, tasks);
    let source = RwSignal::new(None::<&'static str>);
    // Open on your own mistakes when there are any left, else the library;
    // chosen once, so solving the last one does not move you.
    Effect::new(move |_| {
        if source.get_untracked().is_none() && mine.you.with(Option::is_some) {
            let start = if mine.left.with(|l| !l.is_empty()) {
                "mine"
            } else {
                "library"
            };
            source.set(Some(start));
        }
    });
    let shown = move || source.get().unwrap_or("library");
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    view! {
        <section class="analysis puzzles-page" data-puzzle-source=shown>
            <div class="board-pane">
                <div class="puzzle-board" hidden=move || shown() != "library">
                <Board
                    pgn=puzzle_pgn
                    title=Signal::derive(move || {
                        puzzle
                            .get()
                            .map(|p| {
                                i18n::tf(&language.get(), "puzzles.title", &[
                                    ("id", p.id),
                                    ("rating", p.rating.to_string()),
                                ])
                            })
                            .unwrap_or_else(|| tr("puzzles.puzzle").into())
                    })
                    on_move=Callback::new(on_puzzle_move)
                    orientation=Signal::derive(move || puzzle_orientation.get())
                    shapes=hint_shape
                    resize_key="puzzles"
                />
                </div>
                <div class="puzzle-board" hidden=move || shown() != "mine">
                    {mine.board()}
                </div>
            </div>
            <aside class="engine-pane puzzle-pane">
                <div class="an-tabs" role="tablist" aria-label=move || tr("nav.puzzles")>
                    <button type="button" role="tab" class="an-tab" data-puzzle-tab="mine"
                        aria-selected=move || if shown() == "mine" { "true" } else { "false" }
                        on:click=move |_| source.set(Some("mine"))>
                        {move || tr("puzzles.mine")}
                        {move || {
                            let n = mine.left.with(Vec::len);
                            (n > 0).then(|| view! { <span class="tab-count">{n}</span> })
                        }}
                    </button>
                    <button type="button" role="tab" class="an-tab" data-puzzle-tab="library"
                        aria-selected=move || if shown() == "library" { "true" } else { "false" }
                        on:click=move |_| source.set(Some("library"))>
                        {move || tr("puzzles.library")}
                    </button>
                </div>
                <div class="an-pane" data-pane="mine" hidden=move || shown() != "mine">
                    {mine.panel()}
                </div>
                <div class="an-pane" data-pane="library" hidden=move || shown() != "library">
                <Show when=move || puzzle.with(Option::is_none)>
                    <p class="puzzle-start">{move || tr("puzzles.start")}</p>
                </Show>
                {move || {
                    puzzle
                        .get()
                        .map(|p| {
                            let solution = p.moves_san.clone();
                            let themes = p.themes.clone().unwrap_or_default().replace(' ', ", ");
                            view! {
                                <div class="engine-body puzzle-now">
                                    <h2 class="best puzzle-turn">
                                        {move || {
                                            let lang = language.get();
                                            let side = i18n::side(&lang, puzzle_orientation.get() != "black");
                                            i18n::tf(&lang, "play.side_turn", &[("side", side.to_string())])
                                        }}
                                    </h2>
                                    <div class="muted">{move || i18n::tf(&language.get(), "puzzles.lichess_rating", &[
                                        ("id", p.id.clone()),
                                        ("rating", p.rating.to_string()),
                                    ])}</div>
                                    <div class="muted puzzle-themes">{themes}</div>
                                    {move || {
                                        let msg = feedback();
                                        (!msg.is_empty()).then(|| view! {
                                            <div role="status" class=format!(
                                                "puzzle-feedback {}",
                                                puzzle_state.get().as_str(),
                                            )>{msg}</div>
                                        })
                                    }}
                                    <div class="row-btns">
                                        <button class="hint" disabled=move || puzzle_state.get() == PuzzleState::Solved
                                            on:click=move |_| hint.set(true)>{move || tr("puzzles.hint")}</button>
                                        <button on:click=move |_| show_solution.update(|v| *v = !*v)>
                                            {move || {
                                                if show_solution.get() {
                                                    tr("puzzles.hide_solution")
                                                } else {
                                                    tr("puzzles.show_solution")
                                                }
                                            }}
                                        </button>
                                        <button on:click=retry>{move || tr("puzzles.retry")}</button>
                                    </div>
                                    {move || {
                                        show_solution
                                            .get()
                                            .then(|| view! { <div class="pv">{solution.clone()}</div> })
                                    }}
                                </div>
                            }
                        })
                }}
                <div class="row-btns puzzle-choose">
                    <select
                        aria-label=move || tr("puzzles.theme")
                        prop:value=move || puzzle_theme.get()
                        on:change=move |ev| puzzle_theme.set(event_target_value(&ev))
                    >
                        <option value="">{move || tr("puzzles.any_theme")}</option>
                        {move || {
                            puzzle_themes
                                .get()
                                .into_iter()
                                .map(|t| {
                                    view! {
                                        <option value=t.theme.clone()>
                                            {format!("{} ({})", t.theme, t.count)}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    <input
                        type="number"
                        min="400"
                        max="3000"
                        style="width:5.5rem"
                        aria-label=move || tr("puzzles.rating")
                        prop:value=move || puzzle_rating.get().to_string()
                        on:input=on_number_input(puzzle_rating)
                        on:change=on_number_commit(puzzle_rating, 400, 3000)
                    />
                    <button class="primary" on:click=load>{move || tr("puzzles.next")}</button>
                </div>
                <div class="puzzle-stats">
                    <div><b>{move || puzzle_rating.get()}</b><span>{move || tr("puzzles.your_rating")}</span></div>
                    <div><b>{streak}</b><span>{move || tr("puzzles.in_a_row")}</span></div>
                </div>
                <div class="panel-sub">{move || tr("puzzles.recent")}</div>
                <ul class="attempts">
                {move || {
                    attempts
                        .get()
                        .into_iter()
                        .map(|a| {
                            let lang = language.get();
                            view! {
                                <li class="attempt" data-solved=a.solved.to_string()>
                                    {format!(
                                        "{} · {} · {} → {}",
                                        a.puzzle_id,
                                        i18n::t(&lang, if a.solved { "puzzles.att_solved" } else { "puzzles.att_failed" }),
                                        a.rating_before,
                                        a.rating_after,
                                    )}
                                </li>
                            }
                        })
                        .collect_view()
                }}
                </ul>
                <details class="puzzle-import">
                <summary>{move || tr("puzzles.import")}</summary>
                <textarea
                    class="import-csv"
                    placeholder="PuzzleId,FEN,Moves,Rating,…"
                    prop:value=move || puzzle_csv.get()
                    on:input=move |ev| puzzle_csv.set(event_target_value(&ev))
                ></textarea>
                <button on:click=move |_| {
                    let csv = puzzle_csv.get();
                    if csv.trim().is_empty() {
                        return;
                    }
                    // Outlives the view: a write is finished even if the view closes.
                    spawn_detached(async move {
                        match api::import_puzzles(&csv).await {
                            Ok(n) => {
                                status.set(i18n::tf(&language.get(), "status.d18", &[("n", n.to_string())]));
                                puzzle_csv.set(String::new());
                                if let Ok(t) = api::puzzle_themes().await {
                                    puzzle_themes.set(t);
                                }
                            }
                            Err(e) => status.set(e),
                        }
                    });
                }>{move || tr("puzzles.import_csv")}</button>
                </details>
                </div>
            </aside>
        </section>
    }
    .into_any()
}

/// Puzzles from your own reviewed games, solved by the rules Home uses, with
/// the solved set Home keeps.
#[derive(Clone, Copy)]
struct Mine {
    ctx: AppState,
    you: RwSignal<Option<Result<api::You, String>>>,
    /// Unsolved, in the order the server ranks them.
    left: Memo<Vec<api::YourMistake>>,
    solver: Solver,
    hint: RwSignal<bool>,
}

impl Mine {
    fn new(ctx: AppState, tasks: Tasks) -> Self {
        let you = RwSignal::new(None::<Result<api::You, String>>);
        let solved = RwSignal::new(read_solved());
        let left = Memo::new(move |_| you.with(|you| solved.with(|solved| unsolved(you, solved))));
        let mine = Self {
            ctx,
            you,
            left,
            solver: Solver::new(ctx, tasks, solved, RwSignal::new(None)),
            hint: RwSignal::new(false),
        };
        fetch_you(ctx, tasks, you);
        // The first unsolved one, once they arrive.
        Effect::new(move |_| {
            if mine.solver.current.with_untracked(Option::is_none)
                && let Some(first) = left.with(|l| l.first().cloned())
            {
                mine.start(first);
            }
        });
        mine
    }

    fn tr(self, key: &'static str) -> &'static str {
        i18n::t(&self.ctx.settings.language.get(), key)
    }

    fn tf(self, key: &'static str, args: &[(&str, String)]) -> String {
        i18n::tf(&self.ctx.settings.language.get(), key, args)
    }

    fn start(self, mistake: api::YourMistake) {
        self.solver.start(mistake);
        self.hint.set(false);
    }

    /// The next unsolved one after the current, wrapping round.
    fn next(self) -> Option<api::YourMistake> {
        let key = self
            .solver
            .current
            .with(|m| m.as_ref().map(|m| (m.game_id, m.ply)));
        self.left.with(|left| {
            let at = left.iter().position(|m| Some((m.game_id, m.ply)) == key);
            let after = at.map_or(0, |i| i + 1);
            left.iter()
                .cycle()
                .skip(after)
                .take(left.len())
                .find(|m| Some((m.game_id, m.ply)) != key)
                .cloned()
        })
    }

    fn board(self) -> impl IntoView {
        let solver = self.solver;
        view! {
            <Board
                pgn=Signal::derive(String::new)
                board_only=true
                resize_key="puzzles"
                load_fen=Signal::derive(move || {
                    let fen = solver.load.get();
                    (!fen.is_empty()).then(|| (fen, "standard".to_owned()))
                })
                orientation=Signal::derive(move || {
                    solver.current.with(|m| side(m.as_ref().is_none_or(|m| m.as_white)).to_owned())
                })
                interaction_disabled=Signal::derive(move || solver.done() || solver.current.with(Option::is_none))
                shapes=Signal::derive(move || solver.shapes(self.hint.get()))
                on_move=Callback::new(move |(_, san, after): (String, String, String)| solver.on_move(san, after))
            />
        }
    }

    fn panel(self) -> impl IntoView {
        let solver = self.solver;
        move || match solver.current.get() {
            None => {
                let loading = self.you.with(Option::is_none);
                view! {
                    <div class="puzzle-empty">
                        <p>{move || self.tr(if loading { "puzzles.mine_loading" } else { "puzzles.mine_none" })}</p>
                        <p class="muted">{move || self.tr("puzzles.mine_none_sub")}</p>
                        <div class="row-btns">
                            <button class="primary" on:click=move |_| crate::handlers::switch_tab(self.ctx)(Tab::Review)>
                                {move || self.tr("newtab.review")}
                            </button>
                        </div>
                    </div>
                }
                .into_any()
            }
            Some(m) => {
                let shown = played(&m);
                let name = m.opponent.clone();
                let (id, white, black) = if m.as_white {
                    (m.game_id, self.tr("you.you").to_owned(), m.opponent.clone())
                } else {
                    (m.game_id, m.opponent.clone(), self.tr("you.you").to_owned())
                };
                let as_white = m.as_white;
                view! {
                    <div class="puzzle-now mine-now" data-state=move || solver.state.get().as_str()>
                        <h2 class="puzzle-turn">{move || {
                            let side = i18n::side(&self.ctx.settings.language.get(), as_white);
                            self.tf("play.side_turn", &[("side", side.to_string())])
                        }}</h2>
                        <div class="muted">{move || self.tf("you.puzzle_from", &[("name", name.clone())])}</div>
                        <p role="status" class="mine-said">{move || solver.said(&shown)}</p>
                        <div class="row-btns">
                            <Show when=move || !solver.done()>
                                <button class="hint" data-mine="hint" on:click=move |_| self.hint.set(true)>
                                    {move || self.tr("puzzles.hint")}
                                </button>
                                <button data-mine="show" on:click=move |_| solver.show()>{move || self.tr("you.show")}</button>
                            </Show>
                            <Show when=move || self.next().is_some()>
                                <button class=move || if solver.done() { "primary" } else { "" } data-mine="next"
                                    on:click=move |_| if let Some(m) = self.next() { self.start(m) }>
                                    {move || self.tr(if solver.done() { "puzzles.next" } else { "puzzles.skip" })}
                                </button>
                            </Show>
                        </div>
                        <div class="row-btns">
                            <button on:click={
                                let (white, black) = (white.clone(), black.clone());
                                move |_| {
                                    let lang = self.ctx.settings.language.get_untracked();
                                    crate::handlers::open_review(self.ctx)((id, crate::views::review::review_title(&lang, &white, &black)));
                                }
                            }>{move || self.tr("review.open")}</button>
                        </div>
                        <p class="muted puzzle-left">{move || match self.left.with(Vec::len) {
                            0 => self.tr("puzzles.mine_all_done").to_owned(),
                            n => self.tf("puzzles.mine_left", &[("n", n.to_string())]),
                        }}</p>
                    </div>
                }
                .into_any()
            }
        }
    }
}
