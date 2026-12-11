//! Text mode: the Analysis board as text, for a screen reader or a keyboard.
//!
//! Like Lichess's blind mode, it is a separate view rather than labels on the
//! drawn board. You type a move (`Nf3`, `e2e4`, the command bar's parser) or a
//! question about the position (`pieces`, `scan e`, `e4`, `legal`), and the
//! answer, like every move made on the board, is read out from a live log.
//! Kept on this device; Settings and the command bar turn it on and off.

use std::cell::OnceCell;

use brick_chess::scene::{index_to_name, name_to_index};
use leptos::prelude::*;

use crate::i18n;
use crate::model::{pieces_from_fen, white_to_move};
use crate::review;
use crate::views::app_ctx::AppCtx;

const KEY: &str = "rbc.text_mode";

thread_local! {
    static ON: OnceCell<RwSignal<bool>> = const { OnceCell::new() };
}

/// Whether text mode is on, as a signal, read from the stored choice. The app
/// calls this once at start so the signal belongs to the root and outlives
/// every page.
pub fn on() -> RwSignal<bool> {
    ON.with(|cell| {
        *cell.get_or_init(|| {
            let saved = crate::store::get(KEY).is_some_and(|v| v == "1");
            RwSignal::new(saved)
        })
    })
}

/// Turns text mode on or off, and remembers it.
pub fn set(enabled: bool) {
    on().set(enabled);
    crate::store::set(KEY, if enabled { "1" } else { "0" });
}

/// What a line typed into text mode asks for.
#[derive(Debug, PartialEq, Eq)]
enum Query {
    Help,
    Pieces,
    Scan(char),
    /// A board index: 0 is a1, 63 is h8.
    Square(usize),
    Turn,
    Moves,
    Legal,
    Fen,
    /// Anything else is tried as a move.
    Move(String),
}

fn parse(text: &str) -> Query {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let mut words = lower.split_whitespace();
    let first = words.next().unwrap_or_default();
    let rest = words.next();
    match (first, rest) {
        ("help" | "?" | "h", None) => Query::Help,
        ("pieces" | "p", None) => Query::Pieces,
        ("scan" | "s", Some(line)) if line.len() == 1 && is_line(line) => {
            Query::Scan(line.chars().next().unwrap_or('a'))
        }
        ("turn" | "t", None) => Query::Turn,
        ("moves" | "m", None) => Query::Moves,
        ("legal" | "l", None) => Query::Legal,
        ("fen", None) => Query::Fen,
        (square, None) => {
            name_to_index(square).map_or_else(|| Query::Move(text.to_owned()), Query::Square)
        }
        _ => Query::Move(text.to_owned()),
    }
}

fn is_line(s: &str) -> bool {
    s.chars()
        .all(|c| ('a'..='h').contains(&c) || ('1'..='8').contains(&c))
}

fn piece_name(lang: &str, c: char) -> String {
    let key = match c.to_ascii_lowercase() {
        'k' => "text.king",
        'q' => "text.queen",
        'r' => "text.rook",
        'b' => "text.bishop",
        'n' => "text.knight",
        _ => "text.pawn",
    };
    i18n::t(lang, key).to_owned()
}

fn side_name(lang: &str, white: bool) -> &'static str {
    i18n::t(lang, if white { "text.white" } else { "text.black" })
}

/// "White: King e1, Queen d1, …" then Black, pieces by value then square.
fn describe_pieces(lang: &str, fen: &str) -> Vec<String> {
    let squares = pieces_from_fen(fen);
    [true, false]
        .into_iter()
        .map(|white| {
            let mut list: Vec<(usize, usize)> = squares
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let p = (*p)?;
                    (p.is_ascii_uppercase() == white)
                        .then(|| ("kqrbnp".find(p.to_ascii_lowercase()).unwrap_or(5), i))
                })
                .collect();
            list.sort();
            let items: Vec<String> = list
                .into_iter()
                .map(|(_, i)| {
                    let p = squares[i].unwrap_or('p');
                    format!("{} {}", piece_name(lang, p), index_to_name(i))
                })
                .collect();
            format!("{}: {}", side_name(lang, white), items.join(", "))
        })
        .collect()
}

fn describe_square(lang: &str, squares: &[Option<char>; 64], index: usize) -> String {
    match squares[index] {
        Some(p) => format!(
            "{} {} {}",
            index_to_name(index),
            side_name(lang, p.is_ascii_uppercase()).to_lowercase(),
            piece_name(lang, p).to_lowercase()
        ),
        None => format!("{} {}", index_to_name(index), i18n::t(lang, "text.empty")),
    }
}

/// One square, or a file or rank of them, read out; empty squares are left out
/// of a scan.
fn scan(lang: &str, fen: &str, line: char) -> String {
    let squares = pieces_from_fen(fen);
    let indices: Vec<usize> = if line.is_ascii_digit() {
        ('a'..='h')
            .filter_map(|file| name_to_index(&format!("{file}{line}")))
            .collect()
    } else {
        ('1'..='8')
            .filter_map(|rank| name_to_index(&format!("{line}{rank}")))
            .collect()
    };
    let found: Vec<String> = indices
        .into_iter()
        .filter(|&i| squares[i].is_some())
        .map(|i| describe_square(lang, &squares, i))
        .collect();
    let name = if line.is_ascii_digit() {
        i18n::tf(lang, "text.rank", &[("line", line.to_string())])
    } else {
        i18n::tf(lang, "text.file", &[("line", line.to_string())])
    };
    if found.is_empty() {
        format!("{name}: {}", i18n::t(lang, "text.empty"))
    } else {
        format!("{name}: {}", found.join(", "))
    }
}

fn square(lang: &str, fen: &str, index: usize) -> String {
    describe_square(lang, &pieces_from_fen(fen), index)
}

/// The moves so far, numbered from the start position: "1. e4 e5 2. Nf3", or
/// "12… e5 13. Nf3" when Black moved first.
fn numbered_moves(sans: &[String], start_fen: &str) -> String {
    sans.iter()
        .enumerate()
        .map(|(ply, san)| {
            let (_, white) = review::numbered(ply, start_fen);
            if ply == 0 || white {
                format!("{} {san}", review::move_number(ply, start_fen))
            } else {
                san.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The move that leads from `before` to `after`, if one does.
fn move_between(before: &str, after: &str, variant: &str) -> Option<String> {
    let placement = |fen: &str| fen.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let target = placement(after);
    brick_chess::move_text::legal_sans(before, variant)
        .into_iter()
        .find(|san| {
            review::replay(before, std::slice::from_ref(san), variant)
                .get(1)
                .is_some_and(|step| placement(&step.fen) == target)
        })
}

/// The text panel shown on Analysis while text mode is on.
pub fn panel(ctx: AppCtx) -> impl IntoView {
    let state = ctx.state;
    let language = state.language;
    let tr = move |key: &'static str| i18n::t(&language.get_untracked(), key).to_owned();
    let log = RwSignal::new(Vec::<(u32, String)>::new());
    let log_ref = NodeRef::<leptos::html::Ol>::new();
    // The newest line stays in view.
    Effect::new(move |_| {
        log.track();
        if let Some(el) = log_ref.get() {
            request_animation_frame(move || el.set_scroll_top(el.scroll_height()));
        }
    });
    let next_id = StoredValue::new(0u32);
    let say = move |text: String| {
        let id = next_id.get_value();
        next_id.set_value(id + 1);
        log.update(|lines| {
            lines.push((id, text));
            let extra = lines.len().saturating_sub(40);
            lines.drain(..extra);
        });
    };
    let input = RwSignal::new(String::new());
    // Every change of position is read out, as the move that made it when one did.
    let last_fen = StoredValue::new(String::new());
    Effect::new(move |_| {
        let pos = ctx.analysis_position.get();
        let before = last_fen.get_value();
        last_fen.set_value(pos.fen.clone());
        if before.is_empty() || before == pos.fen {
            return;
        }
        let lang = language.get_untracked();
        let turn = i18n::tf(
            &lang,
            "text.to_move",
            &[("side", side_name(&lang, white_to_move(&pos.fen)).to_owned())],
        );
        match move_between(&before, &pos.fen, &pos.variant) {
            Some(san) => say(format!("{san}. {turn}")),
            None => say(format!("{} {turn}", i18n::t(&lang, "text.new_position"))),
        }
    });
    let answer = move |text: String| {
        let lang = language.get_untracked();
        let pos = ctx.analysis_position.get_untracked();
        say(format!("> {text}"));
        match parse(&text) {
            Query::Help => say(tr("text.help")),
            Query::Pieces => describe_pieces(&lang, &pos.fen).into_iter().for_each(say),
            Query::Scan(line) => say(scan(&lang, &pos.fen, line)),
            Query::Square(index) => say(square(&lang, &pos.fen, index)),
            Query::Turn => say(i18n::tf(
                &lang,
                "text.to_move",
                &[("side", side_name(&lang, white_to_move(&pos.fen)).to_owned())],
            )),
            Query::Moves => {
                let moves = state.selected_moves.get_untracked();
                let upto = pos.ply.min(moves.len());
                if upto == 0 {
                    say(tr("text.no_moves"));
                } else {
                    // A Library game may start from a position of its own.
                    let start = state
                        .game_detail
                        .with_untracked(|d| d.as_ref().map(|d| d.fen.clone()))
                        .unwrap_or_default();
                    say(numbered_moves(&moves[..upto], &start));
                }
            }
            Query::Legal => {
                let moves = brick_chess::move_text::legal_sans(&pos.fen, &pos.variant);
                say(i18n::tf(
                    &lang,
                    "text.legal",
                    &[
                        ("count", moves.len().to_string()),
                        ("moves", moves.join(", ")),
                    ],
                ));
            }
            Query::Fen => say(pos.fen.clone()),
            Query::Move(text) => {
                if state.vs_engine.get_untracked() {
                    say(tr("text.engine_game"));
                } else if let Some(uci) =
                    brick_chess::move_text::parse_move_text(&pos.fen, &pos.variant, &text)
                {
                    state.play_uci.set(Some(uci));
                } else {
                    say(i18n::tf(&lang, "text.not_understood", &[("text", text)]));
                }
            }
        }
    };
    view! {
        <section class="text-mode" aria-labelledby="text-mode-title">
            <h2 id="text-mode-title">{move || i18n::t(&language.get(), "text.title")}</h2>
            <form
                class="text-mode-form"
                on:submit=move |ev| {
                    ev.prevent_default();
                    let text = input.get_untracked();
                    if !text.trim().is_empty() {
                        input.set(String::new());
                        answer(text.trim().to_owned());
                    }
                }
            >
                <label for="text-move">{move || i18n::t(&language.get(), "text.input")}</label>
                <input
                    id="text-move"
                    type="text"
                    autocomplete="off"
                    spellcheck="false"
                    prop:value=move || input.get()
                    on:input=move |ev| input.set(event_target_value(&ev))
                />
                <button type="submit">{move || i18n::t(&language.get(), "text.send")}</button>
            </form>
            <p class="muted text-mode-hint">{move || i18n::t(&language.get(), "text.hint")}</p>
            <ol class="text-log" aria-live="polite" aria-relevant="additions" node_ref=log_ref>
                <For each=move || log.get() key=|(id, _)| *id let:line>
                    <li>{line.1}</li>
                </For>
            </ol>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn reads_commands_and_leaves_moves_alone() {
        assert_eq!(parse("pieces"), Query::Pieces);
        assert_eq!(parse(" Scan E "), Query::Scan('e'));
        assert_eq!(parse("s 4"), Query::Scan('4'));
        assert_eq!(parse("e4"), Query::Square(name_to_index("e4").unwrap()));
        assert_eq!(parse("Nf3"), Query::Move("Nf3".into()));
        assert_eq!(parse("e2e4"), Query::Move("e2e4".into()));
        assert_eq!(parse("scan z"), Query::Move("scan z".into()));
    }

    #[test]
    fn describes_the_pieces_by_side() {
        let lines = describe_pieces("en", START);
        assert!(lines[0].starts_with("White: King e1, Queen d1, Rook a1, Rook h1"));
        assert!(lines[1].starts_with("Black: King e8"));
    }

    #[test]
    fn scans_a_file_a_rank_and_a_square() {
        assert_eq!(
            scan("en", START, 'e'),
            "e-file: e1 white king, e2 white pawn, e7 black pawn, e8 black king"
        );
        assert_eq!(scan("en", START, '4'), "rank 4: empty");
        assert_eq!(
            square("en", START, name_to_index("d8").unwrap()),
            "d8 black queen"
        );
        assert_eq!(
            square("en", START, name_to_index("d4").unwrap()),
            "d4 empty"
        );
        assert_eq!(scan("en", START, '0'), "rank 0: empty");
    }

    #[test]
    fn numbers_the_moves_from_the_start_position() {
        let sans: Vec<String> = ["e4", "e5", "Nf3"].map(String::from).into();
        assert_eq!(numbered_moves(&sans, START), "1. e4 e5 2. Nf3");
        let black = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 12";
        let sans: Vec<String> = ["e5", "Nf3", "Nc6"].map(String::from).into();
        assert_eq!(numbered_moves(&sans, black), "12… e5 13. Nf3 Nc6");
    }

    #[test]
    fn finds_the_move_between_two_positions() {
        let after = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        assert_eq!(
            move_between(START, after, "standard").as_deref(),
            Some("e4")
        );
        assert_eq!(move_between(START, START, "standard"), None);
    }
}
