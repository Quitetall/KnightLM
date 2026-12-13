//! The middle column: the chapter's boards, the board on screen with its
//! moves, marks and comments, and practice on it.

use crate::latest::{Latest, spawn_detached};
use leptos::prelude::*;

use super::{Page, moves as study_moves, position, practice, record_progress};
use crate::api::{self, Chapter};
use crate::i18n;
use crate::review;

pub(super) fn column(page: Page) -> impl IntoView {
    let Page {
        tasks,
        study_id: open_id,
        shown,
        chapters,
        active_chapter,
        active_board,
        board,
        board_moves,
        board_arrows,
        board_ply,
        goto_ply,
        move_notes,
        practising,
        board_tick,
        progress,
        new_board_fen,
        ..
    } = page;
    let language = page.ctx.settings.language;
    let message = page.ctx.shell.status;
    let t = move |key: &'static str| page.t(key);
    let notes_locked = move || page.notes_locked();
    let reload_after =
        move |study_id: String, result: Result<(), String>| page.reload_after(study_id, result);
    let open_in_analysis = crate::handlers::open_study_board(page.ctx);

    // The middle column follows the selected board. One effect keeps the board,
    // its moves, its shapes and its annotations together, so the tree and the
    // position can never describe different revisions. Only the newest
    // load applies: a new revision of the same board reloads it.
    let board_load = Latest::new();
    let restore = RwSignal::new(0u32);
    let refused = RwSignal::new(false);
    // Set by a move played by hand, until the line it made is taken.
    let played = StoredValue::new(false);
    Effect::new(move |_| {
        board_tick.track();
        refused.set(false);
        played.set_value(false);
        let ticket = board_load.ticket();
        let Some(id) = active_board.get() else {
            board.set(None);
            board_moves.set(Vec::new());
            board_arrows.set(Vec::new());
            return;
        };
        tasks.spawn(async move {
            let answer = api::get_board(&id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(loaded) if active_board.get_untracked().as_deref() == Some(&id) => {
                    let content: serde_json::Value = serde_json::from_str(&loaded.content_json)
                        .unwrap_or(serde_json::Value::Null);
                    let moves: Vec<String> = content
                        .get("moves")
                        .and_then(|m| m.as_array())
                        .map(|moves| {
                            moves
                                .iter()
                                .filter_map(|m| m.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    let shapes = crate::board::shapes_from_content(&content);
                    move_notes.load(&loaded, content);
                    practising.set(false);
                    board_moves.set(moves);
                    board_arrows.set(shapes);
                    board.set(Some(loaded));
                }
                Err(error) if active_board.get_untracked().as_deref() == Some(&id) => {
                    message.set(error)
                }
                _ => {}
            }
        });
    });

    // A finished practice run is kept with the chapter's progress: it ticks
    // the chapter and records the score.
    let mark_practised = move |run: (u32, u32, u32)| {
        let (Some(study), Some(chapter), Some(board_id)) = (
            open_id.get_untracked(),
            active_chapter.get_untracked(),
            active_board.get_untracked(),
        ) else {
            return;
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::record_practice(&study, &chapter, &board_id, run).await {
                Ok(saved) => {
                    record_progress(progress, open_id, &study, (&chapter, &board_id), |row| {
                        *row = saved
                    })
                }
                Err(error) => message.set(error),
            }
        });
    };

    // A move played by hand on the board. Its line is saved with the board
    // (at the board's revision, as comments are), after asking when it
    // replaces moves; a board that takes no moves gets its line back and says
    // why. The board reports its line on loading too: only a line a move
    // made is taken.
    let take_line = move |line: Vec<String>| {
        let stored = board_moves.get_untracked();
        let Some(at) = study_moves::parting(&stored, &line) else {
            return;
        };
        let put_back = move || restore.update(|tick| *tick = tick.wrapping_add(1));
        if at == line.len() && at < stored.len() {
            // The line's own next move, played again: a step along it.
            put_back();
            goto_ply.set(Some(at));
            return;
        }
        if notes_locked() {
            refused.set(true);
            put_back();
            return;
        }
        if at < stored.len() {
            let start = board
                .with_untracked(|b| b.as_ref().map(|b| b.start_fen.clone()).unwrap_or_default());
            let san = line.get(at).cloned().unwrap_or_default();
            let question = i18n::tf(
                &language.get_untracked(),
                "study.replace_moves",
                &[
                    ("move", study_moves::move_label(&start, at, &san)),
                    ("count", (stored.len() - at).to_string()),
                ],
            );
            let confirmed = web_sys::window()
                .and_then(|w| w.confirm_with_message(&question).ok())
                .unwrap_or(false);
            if !confirmed {
                put_back();
                return;
            }
        }
        let mut kept = stored;
        kept.truncate(at);
        kept.extend(line.into_iter().skip(at));
        move_notes.change(|content| study_moves::set_line(content, &kept, at));
        board_moves.set(kept);
    };

    view! {
        <section class="study-boards">
            {move || match (shown.get(), active_chapter.get()) {
                (Some((study_id, published)), Some(chapter_id)) => {
                    let study_id_add = study_id.clone();
                    let chapter_for_add = chapter_id.clone();
                    let chapter_for_strip = chapter_id.clone();
                    let frozen = page.frozen(published);
                    view! {
                        <div class="board-strip">
                            // Only the strip follows a chapters load: the board
                            // below, its position and a practice run stay.
                            {move || {
                                let chapter = chapters
                                    .with(|list| list.iter().find(|c| c.id == chapter_for_strip).cloned());
                                let boards = chapter.as_ref().map(Chapter::board_ids).unwrap_or_default();
                                let primary = chapter
                                    .as_ref()
                                    .map(|c| c.primary_board_id.clone())
                                    .unwrap_or_default();
                                boards.into_iter().enumerate().map(|(index, board_id)| {
                                    let id = board_id.clone();
                                    let id_for_click = board_id.clone();
                                    let label = format!("{}", index + 1);
                                    let is_primary = board_id == primary;
                                    let selected = move || active_board.get().as_deref() == Some(id.as_str());
                                    view! {
                                        <button
                                            class="strip-board"
                                            class:selected=selected
                                            class:primary=is_primary
                                            on:click=move |_| active_board.set(Some(id_for_click.clone()))
                                        >
                                            {label}
                                            {if is_primary { " ★" } else { "" }}
                                        </button>
                                    }
                                }).collect_view()
                            }}
                            <button
                                class="strip-add"
                                prop:disabled=frozen
                                on:click={
                                    let study_id = study_id_add.clone();
                                    let chapter_id = chapter_for_add.clone();
                                    move |_| {
                                        let study_id = study_id.clone();
                                        let chapter_id = chapter_id.clone();
                                        let Ok(fen) = position::checked_fen(&new_board_fen.get_untracked()) else {
                                            message.set(t("study.fen_invalid").to_owned());
                                            return;
                                        };
                                        let title = t("study.board");
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            let result = api::add_chapter_board(&study_id, &chapter_id, title, fen.as_deref()).await;
                                            if result.is_ok() {
                                                new_board_fen.set(String::new());
                                            }
                                            reload_after(study_id, result);
                                        });
                                    }
                                }
                            >{move || t("study.add_board")}</button>
                            <button
                                class="strip-primary"
                                prop:disabled=frozen
                                on:click={
                                    let study_id = study_id.clone();
                                    let chapter_id = chapter_id.clone();
                                    move |_| {
                                        let Some(board_id) = active_board.get_untracked() else {
                                            message.set(t("study.choose_board").to_owned());
                                            return;
                                        };
                                        let study_id = study_id.clone();
                                        let chapter_id = chapter_id.clone();
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            let result = api::set_chapter_primary(&study_id, &chapter_id, &board_id).await;
                                            reload_after(study_id, result);
                                        });
                                    }
                                }
                            >{move || t("study.set_primary")}</button>
                        </div>
                        {position::field(page, new_board_fen, frozen)}
                        {move || refused.get().then(|| view! {
                            <p class="study-refusal" role="alert">
                                {move || t("study.moves_refused")}
                                " "
                                <button type="button" class="study-refusal-copy" on:click=move |_| page.copy_open_study()>
                                    {move || t("study.copy")}
                                </button>
                            </p>
                        })}
                        <div class="study-board-slot">
                            {move || match board.get() {
                                Some(loaded) => {
                                    let for_pgn = loaded.clone();
                                    let title = loaded.title.clone();
                                    let start_fen = loaded.start_fen.clone();
                                    let variant = loaded.variant.clone();
                                    if practising.get() {
                                        let on_done = Callback::new(mark_practised);
                                        return practice::practice(
                                            language,
                                            board_moves,
                                            Signal::derive(move || start_fen.clone()),
                                            Signal::derive(move || variant.clone()),
                                            move_notes,
                                            on_done,
                                        ).into_any();
                                    }
                                    view! {
                                        <crate::board::Board
                                            pgn=Signal::derive(move || {
                                                // A refused or declined line is put back on the board.
                                                restore.track();
                                                crate::board::pgn_for(&for_pgn, &board_moves.get())
                                            })
                                            on_move=Callback::new(move |_| played.set_value(true))
                                            on_moves=Callback::new(move |(line, _): (Vec<String>, String)| {
                                                if played.get_value() {
                                                    played.set_value(false);
                                                    take_line(line);
                                                }
                                            })
                                            title=Signal::derive(move || title.clone())
                                            goto=Signal::derive(move || goto_ply.get())
                                            on_ply=Callback::new(move |ply| board_ply.set(ply))
                                            shapes=Signal::derive(move || {
                                                let mut shapes = board_arrows.get();
                                                shapes.extend(move_notes.content.with(|c| study_moves::shapes_at(c, board_ply.get())));
                                                shapes
                                            })
                                            on_shape=Callback::new(move |shape| {
                                                if !notes_locked() {
                                                    let at = board_ply.get_untracked();
                                                    move_notes.change(|c| study_moves::toggle_shape(c, at, shape));
                                                }
                                            })
                                            animate_last=Signal::derive(|| true)
                                            animation_ms=Signal::derive(|| 120)
                                        />
                                    }.into_any()
                                }
                                None => view! {
                                    <p class="board-hint">{t("study.no_board")}</p>
                                }.into_any(),
                            }}
                            <ol class="move-tree">
                                {move || {
                                    let moves = board_moves.get();
                                    let start = board.with(|b| b.as_ref().map(|b| b.start_fen.clone()).unwrap_or_default());
                                    let mark = move |index: usize| {
                                        let (comment, nag) = move_notes.content.with(|c| study_moves::note(c, index));
                                        view! {
                                            <span class="move-glyph" data-nag=nag.clone()>{nag.clone()}</span>
                                            <span class="move-has-comment" hidden=comment.is_empty() title=comment.clone()></span>
                                        }
                                    };
                                    move_rows(&start, moves.len()).into_iter().map(|(number, pair)| {
                                        let cell = |slot: Option<usize>| match slot {
                                            None => view! { <span class="move-cell muted">"…"</span> }.into_any(),
                                            Some(index) => {
                                                let san = moves.get(index).cloned().unwrap_or_default();
                                                let target = idx_of(&moves, index);
                                                view! {
                                                    <span class="move-cell">
                                                        <button
                                                            class="move-san"
                                                            data-move-index=index
                                                            aria-current=move || (board_ply.get() == index + 1).then_some("true")
                                                            on:click=move |_| goto_ply.set(Some(target))
                                                        >{san}</button>
                                                        {move || mark(index)}
                                                    </span>
                                                }.into_any()
                                            }
                                        };
                                        let black = match pair[1] {
                                            Some(index) => cell(Some(index)),
                                            // A row White ends keeps an empty, disabled Black cell.
                                            None => {
                                                let index = pair[0].map_or(0, |white| white + 1);
                                                view! {
                                                    <span class="move-cell">
                                                        <button class="move-san" data-move-index=index disabled=true></button>
                                                    </span>
                                                }.into_any()
                                            }
                                        };
                                        view! {
                                            <li class="move-row">
                                                <span class="move-number">{format!("{number}.")}</span>
                                                {cell(pair[0])}
                                                {black}
                                            </li>
                                        }
                                    }).collect_view()
                                }}
                            </ol>
                            {move || (!practising.get()).then(|| {
                                let start_fen = Signal::derive(move || board.with(|b| b.as_ref().map(|b| b.start_fen.clone()).unwrap_or_default()));
                                study_moves::editor(language, move_notes, board_moves, start_fen, board_ply, Signal::derive(notes_locked))
                            })}
                            <ul class="annotation-rows" aria-label=move || t("study.comments")>
                                {move || {
                                    let moves = board_moves.get();
                                    let start = board.with(|b| b.as_ref().map(|b| b.start_fen.clone()).unwrap_or_default());
                                    move_notes.content.with(|c| {
                                        c.get("annotations").and_then(|a| a.as_array()).cloned().unwrap_or_default()
                                    }).into_iter().filter_map(|item| {
                                        let index = item.get("ply")?.as_u64()? as usize;
                                        let comment = item.get("comment")?.as_str()?.to_owned();
                                        let label = moves.get(index).map(|san| study_moves::move_label(&start, index, san));
                                        let target = idx_of(&moves, index);
                                        Some(view! {
                                            <li class="annotation-row">
                                                {label.map(|label| view! {
                                                    <button type="button" class="link annotation-move"
                                                        on:click=move |_| goto_ply.set(Some(target))>{label}</button>
                                                })}
                                                <span class="annotation-text">{comment}</span>
                                            </li>
                                        })
                                    }).collect_view()
                                }}
                            </ul>
                            <button
                                type="button"
                                class="study-practise"
                                aria-pressed=move || practising.get().to_string()
                                disabled=move || board_moves.with(Vec::is_empty)
                                on:click=move |_| practising.update(|p| *p = !*p)
                            >
                                {move || t(if practising.get() { "study.stop_practice" } else { "study.practise" })}
                            </button>
                            <button
                                class="board-open"
                                disabled=move || board.with(|loaded| loaded.as_ref().is_none_or(|loaded| active_board.get().as_deref() != Some(&loaded.id)))
                                on:click=move |_| {
                                    if let Some(loaded) = board.get_untracked()
                                        && active_board.get_untracked().as_deref() == Some(&loaded.id)
                                    {
                                        open_in_analysis(loaded, board_moves.get_untracked(), board_ply.get_untracked());
                                    }
                                }
                            >
                                {move || t("study.open_board")}
                            </button>
                        </div>
                    }.into_any()
                }
                // With no study open, the column stays empty and is hidden.
                _ if shown.with(Option::is_none) => ().into_any(),
                _ => view! { <p class="study-empty">{t("study.no_chapter")}</p> }.into_any(),
            }}
        </section>
    }
}

/// The move tree's rows for `count` moves from `start_fen`: each row's move
/// number and its White and Black move indexes. A board Black starts leaves
/// White's first cell empty.
fn move_rows(start_fen: &str, count: usize) -> Vec<(usize, [Option<usize>; 2])> {
    let lead = usize::from(count > 0 && !crate::model::white_to_move(start_fen));
    let cells: Vec<Option<usize>> = std::iter::repeat_n(None, lead)
        .chain((0..count).map(Some))
        .collect();
    cells
        .chunks(2)
        .map(|pair| {
            let first = pair.iter().flatten().next().copied().unwrap_or(0);
            let (number, _) = review::numbered(first, start_fen);
            (number, [pair[0], pair.get(1).copied().flatten()])
        })
        .collect()
}

/// A ply index for the move at `index`, as the board's `goto` expects.
fn idx_of(moves: &[String], index: usize) -> usize {
    index.saturating_add(1).min(moves.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_rows_follow_the_start_position() {
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        assert_eq!(
            move_rows(start, 3),
            vec![(1, [Some(0), Some(1)]), (2, [Some(2), None])]
        );
        let black = "8/8/8/8/8/8/k7/K7 b - - 0 30";
        assert_eq!(
            move_rows(black, 3),
            vec![(30, [None, Some(0)]), (31, [Some(1), Some(2)])]
        );
        assert!(move_rows(black, 0).is_empty());
    }
}
