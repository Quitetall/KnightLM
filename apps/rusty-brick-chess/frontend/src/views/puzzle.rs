use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::spawn_in_view;
use crate::model::*;
use crate::review;
use crate::views::AppCtx;
use crate::views::AppState;
use crate::views::you::{Solved, number, played, read_solved, save_solved, side};
use leptos::prelude::*;
use leptos::task::spawn_local;

pub fn puzzle(ctx: AppCtx) -> impl IntoView {
    let AppState {
        attempts,
        fen: _,
        language,
        puzzle,
        puzzle_csv,
        puzzle_delta,
        puzzle_orientation,
        puzzle_pgn,
        puzzle_rating,
        puzzle_recorded,
        puzzle_san,
        puzzle_solution,
        puzzle_state,
        puzzle_step,
        puzzle_theme,
        puzzle_themes,
        settings_coords,
        settings_dark,
        settings_light,
        settings_pieces,
        settings_theme,
        show_solution,
        status,
        ..
    } = ctx.state;
    let load = move |_| {
        let theme = puzzle_theme.get_untracked();
        let theme = if theme.is_empty() { None } else { Some(theme) };
        let rating = puzzle_rating.get_untracked();
        spawn_in_view(async move {
            match api::next_puzzle(Some(rating), theme.as_deref()).await {
                Ok(Some(p)) => {
                    let ucis: Vec<String> = p.moves.split_whitespace().map(str::to_owned).collect();
                    let sans: Vec<String> =
                        p.moves_san.split_whitespace().map(str::to_owned).collect();
                    let has_setup = ucis.len() > 1;
                    let start_ply = usize::from(has_setup);
                    let turn_black = p.fen.split_whitespace().nth(1) == Some("b");
                    let solver_black = if has_setup { !turn_black } else { turn_black };
                    puzzle_orientation.set(if solver_black {
                        "black".into()
                    } else {
                        "white".into()
                    });
                    puzzle_solution.set(ucis);
                    puzzle_san.set(sans.clone());
                    puzzle_step.set(start_ply);
                    puzzle_state.set(String::new());
                    puzzle_recorded.set(false);
                    puzzle_delta.set(None);
                    show_solution.set(false);
                    let upto = if has_setup { 1 } else { 0 };
                    puzzle_pgn.set(line_pgn(&p.fen, &sans[..upto.min(sans.len())], "standard"));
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
        let sans = puzzle_san.get_untracked();
        let ucis = puzzle_solution.get_untracked();
        let has_setup = ucis.len() > 1;
        puzzle_step.set(usize::from(has_setup));
        puzzle_state.set(String::new());
        puzzle_recorded.set(false);
        puzzle_delta.set(None);
        let upto = if has_setup { 1 } else { 0 };
        puzzle_pgn.set(line_pgn(&p.fen, &sans[..upto.min(sans.len())], "standard"));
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
                puzzle_state.set("solved".into());
                let id = p.id.clone();
                let rating = p.rating;
                if !puzzle_recorded.get_untracked() {
                    puzzle_recorded.set(true);
                    // Outlives the view: a write is finished even if the view closes.
                    spawn_local(async move {
                        if let Ok((before, after)) = api::puzzle_attempt(&id, rating, true).await {
                            puzzle_delta.set(Some((before, after)));
                            puzzle_rating.set(after);
                            if let Ok(list) = api::puzzle_attempts(8).await {
                                attempts.set(list);
                            }
                        }
                    });
                }
            } else {
                puzzle_state.set("correct".into());
            }
        } else {
            puzzle_state.set("wrong".into());
            let id = p.id.clone();
            let rating = p.rating;
            if !puzzle_recorded.get_untracked() {
                puzzle_recorded.set(true);
                // Outlives the view: a write is finished even if the view closes.
                spawn_local(async move {
                    if let Ok((before, after)) = api::puzzle_attempt(&id, rating, false).await {
                        puzzle_delta.set(Some((before, after)));
                        puzzle_rating.set(after);
                        if let Ok(list) = api::puzzle_attempts(8).await {
                            attempts.set(list);
                        }
                    }
                });
            }
        }
    };

    let feedback = move || match puzzle_state.get().as_str() {
        "correct" => i18n::t(&language.get(), "puzzles.correct").to_owned(),
        "wrong" => i18n::tf(
            &language.get(),
            "puzzles.wrong",
            &[("line", puzzle_san.get().join(" "))],
        ),
        "solved" => match puzzle_delta.get() {
            Some((before, after)) => i18n::tf(
                &language.get(),
                "puzzles.solved_rating",
                &[("before", before.to_string()), ("after", after.to_string())],
            ),
            None => i18n::t(&language.get(), "puzzles.solved").to_owned(),
        },
        _ => String::new(),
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
                .filter(|uci| uci.len() >= 4 && !uci.contains('@'))
                .map(|uci| {
                    vec![brick_chess::Shape::Circle {
                        square: uci[..2].to_owned(),
                        color: "yellow".into(),
                    }]
                })
                .unwrap_or_default()
        })
    });
    // Solved in a row, from the newest attempt back.
    let streak = move || attempts.with(|list| list.iter().take_while(|a| a.solved).count());
    let mine = Mine::new(ctx);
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
                            .map(|p| format!("Puzzle {} · {}", p.id, p.rating))
                            .unwrap_or_else(|| "Puzzle".into())
                    })
                    on_move=Callback::new(on_puzzle_move)
                    orientation=Signal::derive(move || puzzle_orientation.get())
                    shapes=hint_shape
                    resize_key="puzzles"
                    theme=Signal::derive(move || settings_theme.get())
                    pieces=Signal::derive(move || settings_pieces.get())
                    light_color=Signal::derive(move || settings_light.get())
                    dark_color=Signal::derive(move || settings_dark.get())
                    coords=Signal::derive(move || settings_coords.get())
                    lang=Signal::derive(move || language.get())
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
                                        {move || tr(if puzzle_orientation.get() == "black" { "puzzles.black_to_move" } else { "puzzles.white_to_move" })}
                                    </h2>
                                    <div class="muted">{format!("Puzzle {} · Lichess rating {}", p.id, p.rating)}</div>
                                    <div class="muted puzzle-themes">{themes}</div>
                                    {move || {
                                        let msg = feedback();
                                        (!msg.is_empty()).then(|| view! {
                                            <div role="status" class=format!(
                                                "puzzle-feedback {}",
                                                puzzle_state.get(),
                                            )>{msg}</div>
                                        })
                                    }}
                                    <div class="row-btns">
                                        <button class="hint" disabled=move || puzzle_state.get() == "solved"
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
                        on:input=move |ev| {
                            puzzle_rating.set(event_target_value(&ev).parse().unwrap_or(1500))
                        }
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
                    spawn_local(async move {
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

#[derive(Clone, Copy, PartialEq)]
enum Try {
    Waiting,
    Wrong,
    /// The engine is checking a move that is not its own.
    Checking,
    Found,
    /// Not the engine's move, but as good as it for winning chances.
    Close,
    Shown,
}

/// A move is accepted when it keeps the mover's winning chance within this many
/// points of the engine's move (Lichess calls a smaller loss a good move).
const CLOSE_ENOUGH: f64 = 5.0;

/// Whether `mine` (the mover's winning chance after their move) is close enough
/// to `best` (after the engine's move), both 0 to 100.
fn close_enough(best: f64, mine: f64) -> bool {
    best - mine <= CLOSE_ENOUGH
}

/// The winning chance, 0 to 100, of the side to move in an analysed position.
fn mover_win(a: &api::Analysis) -> f64 {
    match a.mate {
        Some(m) if m > 0 => 100.0,
        Some(_) => 0.0,
        None => crate::model::win_pct(a.score_cp.unwrap_or(0)),
    }
}

/// Whether the move that led from `root` to `after` is about as good as the
/// engine's best in `root`. An engine failure counts as no.
async fn near_best(root: &str, after: &str) -> bool {
    let (Ok(best), Ok(reply)) = (
        api::analyze(root, 12, "standard").await,
        api::analyze(after, 12, "standard").await,
    ) else {
        return false;
    };
    close_enough(mover_win(&best), 100.0 - mover_win(&reply))
}

/// Puzzles from your own reviewed games: the positions where you went wrong,
/// asking for the engine's move. The solved set is the one Home keeps.
#[derive(Clone, Copy)]
struct Mine {
    ctx: AppCtx,
    you: RwSignal<Option<Result<api::You, String>>>,
    solved: RwSignal<Solved>,
    /// Unsolved, in the order the server ranks them.
    left: Memo<Vec<api::YourMistake>>,
    current: RwSignal<Option<api::YourMistake>>,
    state: RwSignal<Try>,
    hint: RwSignal<bool>,
    /// Loading the position again takes a wrong move back.
    load: RwSignal<(u32, String)>,
}

impl Mine {
    fn new(ctx: AppCtx) -> Self {
        let you = RwSignal::new(None::<Result<api::You, String>>);
        let solved = RwSignal::new(read_solved());
        let left = Memo::new(move |_| {
            you.with(|you| match you {
                Some(Ok(you)) => solved.with(|solved| {
                    you.mistakes
                        .iter()
                        .filter(|m| !solved.contains(&(m.game_id, m.ply)))
                        .cloned()
                        .collect()
                }),
                _ => Vec::new(),
            })
        });
        let mine = Self {
            ctx,
            you,
            solved,
            left,
            current: RwSignal::new(None),
            state: RwSignal::new(Try::Waiting),
            hint: RwSignal::new(false),
            load: RwSignal::new((0, String::new())),
        };
        let asked = StoredValue::new(0u32);
        Effect::new(move |_| {
            ctx.state.home_refresh.track();
            let player = ctx.state.profile_player.get();
            asked.update_value(|n| *n += 1);
            let request = asked.get_value();
            spawn_in_view(async move {
                let result = api::you(player.trim()).await;
                if asked.try_get_value() == Some(request) {
                    let _ = you.try_set(Some(result));
                }
            });
        });
        // The first unsolved one, once they arrive.
        Effect::new(move |_| {
            if mine.current.with_untracked(Option::is_none)
                && let Some(first) = left.with(|l| l.first().cloned())
            {
                mine.start(first);
            }
        });
        mine
    }

    fn tr(self, key: &'static str) -> &'static str {
        i18n::t(&self.ctx.state.language.get(), key)
    }

    fn tf(self, key: &'static str, args: &[(&str, String)]) -> String {
        i18n::tf(&self.ctx.state.language.get(), key, args)
    }

    fn start(self, mistake: api::YourMistake) {
        self.load
            .update(|(n, fen)| (*n, *fen) = (*n + 1, mistake.fen.clone()));
        self.state.set(Try::Waiting);
        self.hint.set(false);
        self.current.set(Some(mistake));
    }

    fn done(self) -> bool {
        matches!(self.state.get(), Try::Found | Try::Close | Try::Shown)
    }

    fn best(self) -> Option<(String, String)> {
        self.current.with(|m| {
            let m = m.as_ref()?;
            let san = review::san_of(&m.fen, &m.best, "standard")?;
            Some((m.best.clone(), format!("{}{san}", number(&m.fen))))
        })
    }

    /// The next unsolved one after the current, wrapping round.
    fn next(self) -> Option<api::YourMistake> {
        let key = self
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

    fn on_move(self, san: String, after: String) {
        if self.state.get_untracked() == Try::Checking {
            return;
        }
        if self.done() {
            return;
        }
        let Some(mistake) = self.current.get_untracked() else {
            return;
        };
        let best = review::san_of(&mistake.fen, &mistake.best, "standard").unwrap_or_default();
        // The check and mate marks may differ between the two spellings.
        let plain = |s: &str| s.trim_end_matches(['+', '#']).to_owned();
        let key = (mistake.game_id, mistake.ply);
        let solve = move |state: Try| {
            self.state.set(state);
            self.solved.update(|solved| {
                solved.insert(key);
            });
            self.solved.with_untracked(save_solved);
        };
        if plain(&san) == plain(&best) {
            self.load.update(|l| l.1 = after);
            solve(Try::Found);
        } else if plain(&san) == plain(&mistake.played) {
            // The move you made in the game is the one this puzzle is about.
            self.missed(mistake.fen.clone());
        } else {
            // Another move may be as good: ask the engine.
            self.state.set(Try::Checking);
            let root = mistake.fen.clone();
            spawn_in_view(async move {
                let close = near_best(&root, &after).await;
                let still = self
                    .current
                    .try_get_untracked()
                    .flatten()
                    .is_some_and(|m| (m.game_id, m.ply) == key);
                if !still {
                    return;
                }
                if close {
                    self.load.update(|l| l.1 = after);
                    solve(Try::Close);
                } else {
                    self.missed(root);
                }
            });
        }
    }

    /// A wrong move: say so, then put the puzzle back.
    fn missed(self, fen: String) {
        self.state.set(Try::Wrong);
        set_timeout(
            move || {
                if self.state.try_get_untracked() == Some(Try::Wrong) {
                    self.load.update(|l| *l = (l.0 + 1, fen));
                }
            },
            std::time::Duration::from_millis(500),
        );
    }

    fn board(self) -> impl IntoView {
        let st = self.ctx.state;
        let shapes = Signal::derive(move || {
            let Some((uci, _)) = self.best() else {
                return Vec::new();
            };
            if self.state.get() == Try::Shown {
                vec![brick_chess::Shape::Arrow {
                    from: uci[0..2].to_owned(),
                    to: uci[2..4].to_owned(),
                    color: "green".into(),
                }]
            } else if self.hint.get() && !self.done() {
                vec![brick_chess::Shape::Circle {
                    square: uci[0..2].to_owned(),
                    color: "yellow".into(),
                }]
            } else {
                Vec::new()
            }
        });
        view! {
            <Board
                pgn=Signal::derive(String::new)
                board_only=true
                resize_key="puzzles"
                load_fen=Signal::derive(move || {
                    let (n, fen) = self.load.get();
                    (!fen.is_empty()).then(|| (n, fen, "standard".to_owned()))
                })
                orientation=Signal::derive(move || {
                    self.current.with(|m| side(m.as_ref().is_none_or(|m| m.as_white)).to_owned())
                })
                interaction_disabled=Signal::derive(move || self.done() || self.current.with(Option::is_none))
                shapes=shapes
                on_move=Callback::new(move |(_, san, after): (String, String, String)| self.on_move(san, after))
                theme=Signal::derive(move || st.settings_theme.get())
                pieces=Signal::derive(move || st.settings_pieces.get())
                light_color=Signal::derive(move || st.settings_light.get())
                dark_color=Signal::derive(move || st.settings_dark.get())
                coords=Signal::derive(move || st.settings_coords.get())
                lang=st.language.into()
            />
        }
    }

    fn panel(self) -> impl IntoView {
        move || match self.current.get() {
            None => {
                let loading = self.you.with(Option::is_none);
                view! {
                    <div class="puzzle-empty">
                        <p>{move || self.tr(if loading { "puzzles.mine_loading" } else { "puzzles.mine_none" })}</p>
                        <p class="muted">{move || self.tr("puzzles.mine_none_sub")}</p>
                        <div class="row-btns">
                            <button class="primary" on:click=move |_| self.ctx.switch_tab.run(Tab::Review)>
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
                let to_move = if m.as_white {
                    "puzzles.white_to_move"
                } else {
                    "puzzles.black_to_move"
                };
                let said = move || {
                    let answer = self.best().map(|(_, a)| a).unwrap_or_default();
                    match self.state.get() {
                        Try::Waiting => self.tf("you.puzzle_ask", &[("move", shown.clone())]),
                        Try::Wrong => self.tr("you.wrong").to_owned(),
                        Try::Checking => self.tr("puzzles.checking").to_owned(),
                        Try::Found => self.tf("you.found", &[("move", answer)]),
                        Try::Close => self.tf("puzzles.close", &[("move", answer)]),
                        Try::Shown => self.tf("you.shown", &[("move", answer)]),
                    }
                };
                view! {
                    <div class="puzzle-now mine-now" data-state=move || match self.state.get() {
                        Try::Waiting => "waiting",
                        Try::Wrong => "wrong",
                        Try::Checking => "checking",
                        Try::Found => "found",
                        Try::Close => "close",
                        Try::Shown => "shown",
                    }>
                        <h2 class="puzzle-turn">{move || self.tr(to_move)}</h2>
                        <div class="muted">{move || self.tf("you.puzzle_from", &[("name", name.clone())])}</div>
                        <p role="status" class="mine-said">{said}</p>
                        <div class="row-btns">
                            <Show when=move || !self.done()>
                                <button class="hint" data-mine="hint" on:click=move |_| self.hint.set(true)>
                                    {move || self.tr("puzzles.hint")}
                                </button>
                                <button data-mine="show" on:click=move |_| {
                                    self.load.update(|l| l.0 += 1);
                                    self.state.set(Try::Shown);
                                }>{move || self.tr("you.show")}</button>
                            </Show>
                            <Show when=move || self.next().is_some()>
                                <button class=move || if self.done() { "primary" } else { "" } data-mine="next"
                                    on:click=move |_| if let Some(m) = self.next() { self.start(m) }>
                                    {move || self.tr(if self.done() { "you.next" } else { "puzzles.skip" })}
                                </button>
                            </Show>
                        </div>
                        <div class="row-btns">
                            <button on:click={
                                let (white, black) = (white.clone(), black.clone());
                                move |_| {
                                    let lang = self.ctx.state.language.get_untracked();
                                    self.ctx.open_review.run((id, crate::views::review::review_title(&lang, &white, &black)));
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

#[cfg(test)]
mod tests {
    use super::close_enough;

    #[test]
    fn a_move_within_five_points_of_the_best_is_close_enough() {
        assert!(close_enough(60.0, 57.0));
        assert!(close_enough(60.0, 55.0));
        assert!(!close_enough(60.0, 54.0));
        assert!(
            close_enough(40.0, 45.0),
            "better than the engine's line is fine"
        );
    }
}
