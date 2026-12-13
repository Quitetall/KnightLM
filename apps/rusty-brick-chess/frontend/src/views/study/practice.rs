//! Guess the move on a study board: you play one side of its line, the other
//! side answers, a wrong move is taken back.

use brick_chess::Shape;
use leptos::prelude::*;

use super::moves::{Notes, move_label, note};
use crate::board::Board;
use crate::i18n;
use crate::review;

/// Whether a played move is the study's move (check marks may differ).
fn same_move(played: &str, wanted: &str) -> bool {
    let plain = |s: &str| s.trim_end_matches(['+', '#', '!', '?']).to_owned();
    plain(played) == plain(wanted)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Guess {
    Waiting,
    Wrong,
    Right,
    Done,
}

/// Guess the move: you play one side of the board's line, the other side
/// answers, a wrong move is taken back.
pub fn practice(
    language: RwSignal<String>,
    moves: RwSignal<Vec<String>>,
    start_fen: Signal<String>,
    variant: Signal<String>,
    notes: Notes,
    on_done: Callback<(u32, u32, u32)>,
) -> impl IntoView {
    let t = move |key: &'static str| i18n::t(&language.get(), key);
    let steps =
        Memo::new(move |_| moves.with(|m| review::replay(&start_fen.get(), m, &variant.get())));
    // Which side you play: the side that makes the first move, unless you pick.
    let first_white = move || start_fen.with(|f| crate::model::white_to_move(f));
    let as_white = RwSignal::new(first_white());
    // The position you are to move in, and how the attempt is going.
    let at = RwSignal::new(0usize);
    let state = RwSignal::new(Guess::Waiting);
    let tries = RwSignal::new((0usize, 0usize)); // (moves, missed first time)
    let missed_here = RwSignal::new(false);
    let hint = RwSignal::new(0u8); // 0 none, 1 piece, 2 the move
    let hints_taken = RwSignal::new(0u32);
    // The move you last found and the study's comment on it, kept in view
    // until your next move.
    let found = RwSignal::new(None::<(String, String)>);
    let load = RwSignal::new(String::new());
    let total = move || steps.with(Vec::len).saturating_sub(1);
    let yours =
        move |pos: usize| pos.is_multiple_of(2) == (as_white.get_untracked() == first_white());
    let show = move |pos: usize| {
        let fen = steps.with_untracked(|s| s.get(pos).map(|s| s.fen.clone()).unwrap_or_default());
        load.set(fen);
    };
    // Moves on to your next turn, playing the other side's move first.
    let start = move || {
        let mut pos = 0;
        if !yours(pos) && pos < total() {
            pos += 1;
        }
        at.set(pos);
        state.set(if pos >= total() {
            Guess::Done
        } else {
            Guess::Waiting
        });
        tries.set((0, 0));
        missed_here.set(false);
        hint.set(0);
        hints_taken.set(0);
        found.set(None);
        show(pos);
    };
    Effect::new(move |_| {
        steps.track();
        as_white.track();
        start();
    });
    let wanted = move || steps.with(|s| s.get(at.get() + 1).and_then(|s| s.played.clone()));
    let on_move = move |san: String| {
        if state.get_untracked() == Guess::Done {
            return;
        }
        let Some(want) = wanted() else {
            return;
        };
        let pos = at.get_untracked();
        if same_move(&san, &want.san) {
            tries.update(|t| {
                t.0 += 1;
                if missed_here.get_untracked() {
                    t.1 += 1;
                }
            });
            missed_here.set(false);
            hint.set(0);
            found.set(Some((
                want.san.clone(),
                notes.content.with_untracked(|c| note(c, pos).0),
            )));
            state.set(Guess::Right);
            let next = (pos + 2).min(total());
            set_timeout(
                move || {
                    if at.try_get_untracked() != Some(pos) {
                        return;
                    }
                    at.set(next);
                    show(next);
                    if next >= total() || pos + 1 >= total() {
                        state.set(Guess::Done);
                        let (moves, missed) = tries.get_untracked();
                        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                        on_done.run((count(moves), count(missed), hints_taken.get_untracked()));
                    } else {
                        state.set(Guess::Waiting);
                    }
                },
                std::time::Duration::from_millis(450),
            );
        } else {
            missed_here.set(true);
            found.set(None);
            state.set(Guess::Wrong);
            set_timeout(
                move || {
                    if at.try_get_untracked() == Some(pos) {
                        show(pos);
                    }
                },
                std::time::Duration::from_millis(500),
            );
        }
    };
    let shapes = Signal::derive(move || {
        let Some(want) = wanted() else {
            return Vec::new();
        };
        if state.get() == Guess::Done {
            return Vec::new();
        }
        let Some((from, to)) = crate::board::uci_squares(&want.uci) else {
            return Vec::new();
        };
        match hint.get() {
            1 => vec![Shape::Circle {
                square: from.to_owned(),
                color: "yellow".into(),
            }],
            2 => vec![Shape::Arrow {
                from: from.to_owned(),
                to: to.to_owned(),
                color: "green".into(),
            }],
            _ => Vec::new(),
        }
    });
    view! {
        <div class="study-practice-pane" data-guess=move || match state.get() {
            Guess::Waiting => "waiting",
            Guess::Wrong => "wrong",
            Guess::Right => "right",
            Guess::Done => "done",
        }>
            <Board
                pgn=Signal::derive(String::new)
                board_only=true
                resize_key="study-practice"
                load_fen=Signal::derive(move || {
                    let fen = load.get();
                    (!fen.is_empty()).then(|| (fen, variant.get()))
                })
                orientation=Signal::derive(move || if as_white.get() { "white".to_owned() } else { "black".to_owned() })
                interaction_disabled=Signal::derive(move || matches!(state.get(), Guess::Done | Guess::Right))
                shapes=shapes
                on_move=Callback::new(move |(_, san, _): (String, String, String)| on_move(san))
            />
            <div class="practice-side">
                <h3 class="practice-turn">{move || {
                    let pos = at.get();
                    let label = moves.with(|m| m.get(pos).map(|_| move_label(&start_fen.get(), pos, ""))).unwrap_or_default();
                    match state.get() {
                        Guess::Done => t("study.practice_done").to_owned(),
                        _ => i18n::tf(&language.get(), "study.practice_turn", &[("move", label.trim_end().to_owned())]),
                    }
                }}</h3>
                <p class="practice-feedback" aria-live="polite">{move || {
                    let lang = language.get();
                    let found_text = found.get().map(|(san, note)| {
                        let yes = i18n::tf(&lang, "study.practice_right", &[("move", san)]);
                        if note.is_empty() { yes } else { format!("{yes} {note}") }
                    });
                    match state.get() {
                        Guess::Wrong => t("study.practice_wrong").to_owned(),
                        Guess::Right => found_text.unwrap_or_default(),
                        Guess::Done => {
                            let (moves, missed) = tries.get();
                            let score = i18n::tf(&lang, "study.practice_score", &[("first", (moves - missed).to_string()), ("total", moves.to_string())]);
                            match found_text {
                                Some(text) => format!("{text} {score}"),
                                None => score,
                            }
                        }
                        Guess::Waiting => match found_text {
                            Some(text) => format!("{text} {}", t("study.practice_next")),
                            None => t("study.practice_find").to_owned(),
                        },
                    }
                }}</p>
                <div class="practice-buttons">
                    <button type="button" data-practice="hint" disabled=move || state.get() == Guess::Done
                        on:click=move |_| {
                            missed_here.set(true);
                            hint.update(|h| *h = (*h + 1).min(2));
                            hints_taken.update(|n| *n += 1);
                        }>
                        {move || t(if hint.get() == 0 { "puzzles.hint" } else { "study.show_move" })}
                    </button>
                    <button type="button" data-practice="restart" on:click=move |_| start()>{move || t("study.practice_restart")}</button>
                    <button type="button" data-practice="side" on:click=move |_| as_white.update(|w| *w = !*w)>
                        {move || t(if as_white.get() { "study.play_black" } else { "study.play_white" })}
                    </button>
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guess_matches_whatever_its_check_mark() {
        assert!(same_move("Qxf7#", "Qxf7"));
        assert!(same_move("Nf3", "Nf3+"));
        assert!(!same_move("Nf3", "Nc3"));
    }
}
