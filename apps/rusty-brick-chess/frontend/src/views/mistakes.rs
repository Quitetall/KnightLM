//! Puzzles made from your own reviewed games: the positions where you went
//! wrong, asking for the engine's move. Home and Puzzles both solve them, by
//! the same rules, and share the solved set kept on this device.

use std::collections::BTreeSet;

use brick_chess::Shape;
use brick_chess_analysis::Eval;
use leptos::prelude::*;

use crate::api::{self, You, YourMistake};
use crate::i18n;
use crate::latest::{Latest, Tasks, Ticket};
use crate::review;
use crate::views::AppState;

/// Mistakes you have since found the answer to, remembered on this device.
const SOLVED_KEY: &str = "rbc.home.solved";

pub(crate) type Solved = BTreeSet<(i64, usize)>;

pub(crate) fn read_solved() -> Solved {
    crate::store::get_json(SOLVED_KEY).unwrap_or_default()
}

fn save_solved(solved: &Solved) {
    crate::store::set_json(SOLVED_KEY, solved);
}

/// Your mistakes not yet solved, in the order the server ranks them.
pub(crate) fn unsolved(you: &Option<Result<You, String>>, solved: &Solved) -> Vec<YourMistake> {
    match you {
        Some(Ok(you)) => you
            .mistakes
            .iter()
            .filter(|m| !solved.contains(&(m.game_id, m.ply)))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

/// Keeps `you` on what the server says about your games, asking again when
/// games come in, an account is linked or you choose another player. Only the
/// newest question's answer applies.
pub(crate) fn fetch_you(ctx: AppState, tasks: Tasks, you: RwSignal<Option<Result<You, String>>>) {
    let asked = Latest::new();
    Effect::new(move |_| {
        ctx.library.home_refresh.track();
        ctx.accounts.accounts.track();
        let player = ctx.settings.profile_player.get();
        let ticket = asked.ticket();
        tasks.spawn(async move {
            let answer = api::you(player.trim()).await;
            if ticket.current() {
                you.set(Some(answer));
            }
        });
    });
}

/// "18." or "18…": the number of the move about to be made in `fen`.
pub(crate) fn number(fen: &str) -> String {
    review::move_number(0, fen)
}

/// "18.Rh6" for the move you played.
pub(crate) fn played(m: &YourMistake) -> String {
    format!("{}{}", number(&m.fen), m.played)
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
fn mover_win(a: &api::EngineLine) -> f64 {
    match a.mate {
        Some(moves) => Eval::Mate(moves),
        None => Eval::Cp(a.score_cp.unwrap_or(0)),
    }
    .win_percent()
}

/// The winning chance, 0 to 100, of the side that just moved, from the
/// engines' answer about the position its move led to. A mate given wins and
/// a stalemate draws, though no engine is asked about them. None when the
/// engine failed.
fn mover_win_after(after: api::AnalyzeReply) -> Option<f64> {
    if after.engines.is_empty() {
        return after.game_over.map(|over| {
            if over == api::GameOver::Checkmate {
                100.0
            } else {
                50.0
            }
        });
    }
    let reply = after.lines().ok()?.into_iter().next()?;
    Some(100.0 - mover_win(&reply))
}

/// Whether the move that led from `root` to `after` is about as good as the
/// engine's best in `root`. An engine failure counts as no.
async fn near_best(root: &str, after: &str) -> bool {
    let body = api::AnalyzeBody {
        fen: after.into(),
        variant: Some("standard".into()),
        depth: Some(12),
        lines: Some(1),
        engines: api::Engines::Default,
    };
    let (Ok(best), Ok(after)) = (
        api::analyze(root, 12, "standard").await,
        api::ask_engines(&body).await,
    ) else {
        return false;
    };
    mover_win_after(after).is_some_and(|mine| close_enough(mover_win(&best), mine))
}

/// How the try at the open mistake is going.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Try {
    Waiting,
    Wrong,
    /// The engine is checking a move that is not its own.
    Checking,
    Found,
    /// Not the engine's move, but as good as it for winning chances.
    Close,
    Shown,
}

impl Try {
    /// The name the pages give the state (`data-state`).
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Wrong => "wrong",
            Self::Checking => "checking",
            Self::Found => "found",
            Self::Close => "close",
            Self::Shown => "shown",
        }
    }

    /// Over: solved, or the answer shown.
    pub(crate) fn done(self) -> bool {
        matches!(self, Self::Found | Self::Close | Self::Shown)
    }
}

/// One mistake being solved: the position on the board and how the try goes.
#[derive(Clone, Copy)]
pub(crate) struct Solver {
    tasks: Tasks,
    language: RwSignal<String>,
    solved: RwSignal<Solved>,
    /// The mistake on the board, if any.
    pub current: RwSignal<Option<YourMistake>>,
    pub state: RwSignal<Try>,
    /// The position to show; loading it again takes a wrong move back.
    pub load: RwSignal<String>,
    /// The engine's check of a move. Another mistake, closing or giving up
    /// leaves its answer with nothing to apply to.
    check: Latest,
}

impl Solver {
    pub(crate) fn new(
        ctx: AppState,
        tasks: Tasks,
        solved: RwSignal<Solved>,
        current: RwSignal<Option<YourMistake>>,
    ) -> Self {
        Self {
            tasks,
            language: ctx.settings.language,
            solved,
            current,
            state: RwSignal::new(Try::Waiting),
            load: RwSignal::new(String::new()),
            check: Latest::new(),
        }
    }

    pub(crate) fn start(self, mistake: YourMistake) {
        self.check.cancel();
        self.load.set(mistake.fen.clone());
        self.state.set(Try::Waiting);
        self.current.set(Some(mistake));
    }

    pub(crate) fn done(self) -> bool {
        self.state.get().done()
    }

    /// The engine's move: as UCI, and as "18.Nf3".
    pub(crate) fn best(self) -> Option<(String, String)> {
        self.current.with(|m| {
            let m = m.as_ref()?;
            let san = review::san_of(&m.fen, &m.best, "standard")?;
            Some((m.best.clone(), format!("{}{san}", number(&m.fen))))
        })
    }

    /// A move played on the board: `san`, leading to `after`. The engine's
    /// move solves it, the move you made in the game is wrong, and any other
    /// is asked of the engine.
    pub(crate) fn on_move(self, san: String, after: String) {
        if self.state.get_untracked() == Try::Checking || self.state.get_untracked().done() {
            return;
        }
        let Some(mistake) = self.current.get_untracked() else {
            return;
        };
        let best = review::san_of(&mistake.fen, &mistake.best, "standard").unwrap_or_default();
        // The check and mate marks may differ between the two spellings.
        let plain = |s: &str| s.trim_end_matches(['+', '#']).to_owned();
        if plain(&san) == plain(&best) {
            self.load.set(after);
            self.solve(&mistake, Try::Found);
        } else if plain(&san) == plain(&mistake.played) {
            // The move you made in the game is the one this puzzle is about.
            self.missed(mistake.fen);
        } else {
            // Another move may be as good: ask the engine.
            self.state.set(Try::Checking);
            let ticket = self.check.ticket();
            self.tasks.spawn(async move {
                let close = near_best(&mistake.fen, &after).await;
                self.checked(ticket, mistake, after, close);
            });
        }
    }

    /// The engine's word on the move that led to `after`.
    fn checked(self, ticket: Ticket, mistake: YourMistake, after: String, close: bool) {
        if !ticket.current() {
            return;
        }
        if close {
            self.load.set(after);
            self.solve(&mistake, Try::Close);
        } else {
            self.missed(mistake.fen);
        }
    }

    fn solve(self, mistake: &YourMistake, state: Try) {
        self.state.set(state);
        self.solved.update(|solved| {
            solved.insert((mistake.game_id, mistake.ply));
        });
        self.solved.with_untracked(save_solved);
    }

    /// A wrong move: say so, then put the puzzle back.
    fn missed(self, fen: String) {
        self.state.set(Try::Wrong);
        set_timeout(
            move || {
                if self.state.try_get_untracked() == Some(Try::Wrong) {
                    self.load.set(fen);
                }
            },
            std::time::Duration::from_millis(500),
        );
    }

    /// Give up: the position again, with the engine's move drawn on it.
    pub(crate) fn show(self) {
        self.check.cancel();
        self.load.notify();
        self.state.set(Try::Shown);
    }

    /// Put the mistake away, back to the list.
    pub(crate) fn close(self) {
        self.check.cancel();
        self.current.set(None);
    }

    /// The engine's move as a green arrow once shown, or, with `hint`, a
    /// yellow circle on the piece that moves.
    pub(crate) fn shapes(self, hint: bool) -> Vec<Shape> {
        let Some((uci, _)) = self.best() else {
            return Vec::new();
        };
        let Some((from, to)) = crate::board::uci_squares(&uci) else {
            return Vec::new();
        };
        match self.state.get() {
            Try::Shown => vec![Shape::Arrow {
                from: from.to_owned(),
                to: to.to_owned(),
                color: "green".into(),
            }],
            state if hint && !state.done() => vec![Shape::Circle {
                square: from.to_owned(),
                color: "yellow".into(),
            }],
            _ => Vec::new(),
        }
    }

    /// What the page says about the try; `shown` is the move you played.
    pub(crate) fn said(self, shown: &str) -> String {
        let lang = self.language.get();
        let answer = || self.best().map(|(_, answer)| answer).unwrap_or_default();
        match self.state.get() {
            Try::Waiting => i18n::tf(&lang, "you.puzzle_ask", &[("move", shown.to_owned())]),
            Try::Wrong => i18n::t(&lang, "you.wrong").to_owned(),
            Try::Checking => i18n::t(&lang, "puzzles.checking").to_owned(),
            Try::Found => i18n::tf(&lang, "you.found", &[("move", answer())]),
            Try::Close => i18n::tf(&lang, "puzzles.close", &[("move", answer())]),
            Try::Shown => i18n::tf(&lang, "you.shown", &[("move", answer())]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_move_that_mates_is_won_and_one_that_stalemates_is_drawn() {
        let over = |reason| api::AnalyzeReply {
            game_over: Some(reason),
            engines: Vec::new(),
        };
        assert_eq!(mover_win_after(over(api::GameOver::Checkmate)), Some(100.0));
        assert_eq!(mover_win_after(over(api::GameOver::Stalemate)), Some(50.0));
    }

    #[test]
    fn the_engines_word_on_the_reply_is_turned_round_and_its_failure_is_no_answer() {
        let answer = |error: Option<&str>| api::AnalyzeReply {
            game_over: None,
            engines: vec![api::EngineAnalysis {
                name: "Engine".into(),
                path: "/engine".into(),
                lines: vec![api::EngineLine {
                    engine: "Engine".into(),
                    version: "Engine".into(),
                    best_move: "d8h4".into(),
                    score_cp: None,
                    mate: Some(1),
                    depth: 12,
                    pv: vec!["d8h4".into()],
                    nodes: None,
                    nps: None,
                    multipv: None,
                }],
                error: error.map(Into::into),
            }],
        };
        assert_eq!(
            mover_win_after(answer(None)),
            Some(0.0),
            "the reply mates, so the move lost"
        );
        assert_eq!(mover_win_after(answer(Some("spawn /engine"))), None);
    }

    #[test]
    fn a_mistake_is_named_with_its_move_number() {
        let fen = |turn: &str| format!("8/8/8/8/8/8/8/K1k5 {turn} - - 0 18");
        assert_eq!(number(&fen("w")), "18.");
        assert_eq!(number(&fen("b")), "18…");
    }

    #[test]
    fn solved_mistakes_are_left_out_in_the_server_order() {
        let mistake = |game_id, ply| YourMistake {
            game_id,
            ply,
            fen: String::new(),
            as_white: true,
            opponent: String::new(),
            played: String::new(),
            best: String::new(),
        };
        let you = You {
            wins: 0,
            draws: 0,
            losses: 0,
            recent: Vec::new(),
            openings: Vec::new(),
            mistakes: vec![mistake(3, 10), mistake(1, 4), mistake(2, 7)],
        };
        let solved = Solved::from([(1, 4)]);
        let left: Vec<_> = unsolved(&Some(Ok(you)), &solved)
            .into_iter()
            .map(|m| (m.game_id, m.ply))
            .collect();
        assert_eq!(left, [(3, 10), (2, 7)]);
        assert!(unsolved(&None, &solved).is_empty());
    }

    #[test]
    fn an_engine_answer_after_giving_up_or_starting_over_is_dropped() {
        let owner = Owner::new();
        owner.with(|| {
            let mistake = YourMistake {
                game_id: 1,
                ply: 4,
                fen: "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2".into(),
                as_white: true,
                opponent: String::new(),
                played: "g4".into(),
                best: "e2e3".into(),
            };
            let after = "rnbqkbnr/pppp1ppp/8/4p3/8/5P1P/PPPPP1P1/RNBQKBNR b KQkq - 0 2";
            let solver = Solver {
                tasks: Tasks::new(),
                language: RwSignal::new("en".into()),
                solved: RwSignal::new(Solved::new()),
                current: RwSignal::new(None),
                state: RwSignal::new(Try::Waiting),
                load: RwSignal::new(String::new()),
                check: Latest::new(),
            };
            let checking = || {
                solver.state.set(Try::Checking);
                solver.check.ticket()
            };

            solver.start(mistake.clone());
            let ticket = checking();
            solver.show();
            solver.checked(ticket, mistake.clone(), after.into(), true);
            assert!(solver.state.get_untracked() == Try::Shown);
            assert!(solver.load.get_untracked() == mistake.fen);

            solver.start(mistake.clone());
            let ticket = checking();
            solver.close();
            solver.start(mistake.clone());
            solver.checked(ticket, mistake.clone(), after.into(), true);
            assert!(solver.state.get_untracked() == Try::Waiting);

            assert!(solver.solved.with_untracked(Solved::is_empty));
        });
    }
}
