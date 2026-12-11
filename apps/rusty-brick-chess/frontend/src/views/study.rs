//! The Study tab: chapters on the left, the chapter's boards in the middle,
//! its markdown on the right.
//!
//! A study is a document about positions, not a pile of boards, so the layout
//! follows the design's three columns. The rules the editor enforces come from
//! the model, not from here: a published study refuses writes in the repository,
//! and duplicating a chapter shares its boards rather than cloning them.

use crate::latest::{Latest, spawn_detached, spawn_in_view};
use leptos::prelude::*;

use crate::api::{self, ChapterInfo, StudyInfo};
use crate::i18n;
use crate::review;
use crate::views::study_moves::{self, Notes};

thread_local! {
    /// The study to open when the page next loads, asked for from elsewhere.
    static OPEN_NEXT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Open this study the next time the Study page loads.
pub fn open_next(id: &str) {
    OPEN_NEXT.with(|next| *next.borrow_mut() = Some(id.to_owned()));
}

#[component]
pub fn StudyView(
    /// The language signal, so labels follow the rest of the app.
    language: RwSignal<String>,
    /// Reports a problem to the toast area.
    message: RwSignal<String>,
    open_in_analysis: UnsyncCallback<(api::BoardInfo, Vec<String>, usize)>,
) -> impl IntoView {
    let studies = RwSignal::new(Vec::<StudyInfo>::new());
    let open_study = RwSignal::new(None::<StudyInfo>);
    let chapters = RwSignal::new(Vec::<ChapterInfo>::new());
    let active_chapter = RwSignal::new(None::<String>);
    let active_board = RwSignal::new(None::<String>);
    let notes = RwSignal::new(String::new());
    let preview = RwSignal::new(false);
    let new_chapter = RwSignal::new(String::new());
    let board = RwSignal::new(None::<api::BoardInfo>);
    let board_moves = RwSignal::new(Vec::<String>::new());
    let board_arrows = RwSignal::new(Vec::<brick_chess::Shape>::new());
    let board_ply = RwSignal::new(0usize);
    let goto_ply = RwSignal::new(None::<usize>);
    // The selected board's content and revision, for comments, marks and shapes.
    let move_notes = Notes::new(message);
    let practising = RwSignal::new(false);
    // Bumped whenever the chapters reload. The board effect watches it as well as
    // the selection, because reloading a chapter can bring a new revision of a
    // board whose id has not changed.
    let board_tick = RwSignal::new(0u32);
    // Progress is per chapter and per user, so it is loaded with the chapters and
    // never mixed into the study's content.
    let progress = RwSignal::new(Vec::<(String, bool)>::new());

    let reload_studies = move || {
        spawn_in_view(async move {
            match api::list_studies().await {
                Ok(list) => studies.set(list),
                Err(error) => message.set(error),
            }
        });
    };

    // Only the newest chapter load applies its answer, and none once the view
    // is gone.
    let chapters_load = Latest::new();
    let load_chapters = move |study_id: String| {
        // A reload for a study that is no longer open has nothing to show: a
        // write finished after the person moved on, or the view is gone. A
        // try_ read never panics.
        if !open_study
            .try_with_untracked(|open| open.as_ref().is_some_and(|s| s.id == study_id))
            .unwrap_or(false)
        {
            return;
        }
        let ticket = chapters_load.ticket();
        let study_for_progress = study_id.clone();
        spawn_in_view(async move {
            if let Ok(rows) = api::study_progress(&study_for_progress).await
                && ticket.current()
            {
                progress.set(
                    rows.into_iter()
                        .map(|row| (row.chapter_id, row.completed))
                        .collect(),
                );
            }
        });
        spawn_in_view(async move {
            let answer = api::list_chapters(&study_id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(list) => {
                    // Keep the selection if it still exists; otherwise take the first.
                    let previous = active_chapter.get_untracked();
                    let still_there = previous
                        .clone()
                        .filter(|id| list.iter().any(|c| &c.id == id));
                    let remembered =
                        api::last_chapter(&study_id).filter(|id| list.iter().any(|c| &c.id == id));
                    let chosen = still_there
                        .or(remembered)
                        .or_else(|| list.first().map(|c| c.id.clone()));
                    if let Some(chapter) = list.iter().find(|c| Some(&c.id) == chosen.as_ref()) {
                        // Notes that differ from the cached copy of the chapter
                        // still open are an edit not saved yet: keep them.
                        let unsaved = previous == chosen
                            && chapters.with_untracked(|old| {
                                old.iter().find(|c| c.id == chapter.id).is_some_and(|c| {
                                    notes.with_untracked(|text| *text != c.notes_md)
                                })
                            });
                        if !unsaved {
                            notes.set(chapter.notes_md.clone());
                        }
                        active_board.set(Some(first_board(chapter)));
                    }
                    active_chapter.set(chosen);
                    chapters.set(list);
                    board_tick.update(|tick| *tick = tick.wrapping_add(1));
                }
                Err(error) => message.set(error),
            }
        });
    };
    // A chapter write landed: reload the chapters, or say why it failed.
    let reload_after =
        move |study_id: String, result: Result<serde_json::Value, String>| match result {
            Ok(_) => load_chapters(study_id),
            Err(error) => message.set(error),
        };
    let reorder = move |study_id: String, chapter_id: String, delta: isize| {
        let mut ids: Vec<String> =
            chapters.with_untracked(|list| list.iter().map(|c| c.id.clone()).collect());
        let Some(at) = ids.iter().position(|id| *id == chapter_id) else {
            return;
        };
        let Some(to) = at.checked_add_signed(delta).filter(|to| *to < ids.len()) else {
            return;
        };
        ids.swap(at, to);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let result = api::reorder_chapters(&study_id, &ids).await;
            reload_after(study_id, result);
        });
    };
    // A study row's click runs under the rail, which is rebuilt whenever a
    // study in it changes; its chapter load belongs to the view instead, so a
    // rename landing meanwhile does not cancel it.
    let view_owner = Owner::current().unwrap_or_default();

    reload_studies();
    if let Some(id) = OPEN_NEXT.with(|next| next.borrow_mut().take()) {
        spawn_in_view(async move {
            // Unless the person opened a study meanwhile.
            if let Ok(list) = api::list_studies().await
                && open_study.with_untracked(Option::is_none)
                && let Some(study) = list.into_iter().find(|s| s.id == id)
            {
                open_study.set(Some(study));
                load_chapters(id);
            }
        });
    }

    // The middle column follows the selected board. One effect keeps the board,
    // its moves, its shapes and its annotations together, so the tree and the
    // position can never describe different revisions.
    Effect::new(move |_| {
        board_tick.track();
        let Some(id) = active_board.get() else {
            board.set(None);
            board_moves.set(Vec::new());
            board_arrows.set(Vec::new());
            return;
        };
        spawn_in_view(async move {
            match api::get_board(&id).await {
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

    let t = move |key: &'static str| i18n::t(&language.get(), key);
    // A published study, or a locked board, takes no notes: the server refuses them.
    let notes_locked = move || {
        open_study.with(|s| s.as_ref().is_some_and(|s| s.lifecycle == "published"))
            || board.with(|b| {
                b.as_ref()
                    .is_some_and(|b| b.mutability == "locked" || b.lifecycle == "published")
            })
    };
    // Finishing a practice run ticks the chapter, as the checkbox would.
    let mark_practised = move || {
        let (Some(study), Some(chapter), Some(board_id)) = (
            open_study.get_untracked().map(|s| s.id),
            active_chapter.get_untracked(),
            active_board.get_untracked(),
        ) else {
            return;
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::set_study_progress(&study, &chapter, &board_id, true).await {
                Ok(()) => record_progress(progress, open_study, &study, chapter, true),
                Err(error) => message.set(error),
            }
        });
    };

    view! {
        <div class="study-view">
            <aside class="study-list">
                <h3>{move || t("study.studies")}</h3>
                <div class="study-create">
                    <button
                        class="study-new"
                        on:click=move |_| {
                            // Outlives the view: a write is finished even if the view closes.
                            spawn_detached(async move {
                                match api::create_study("New study", "").await {
                                    Ok(study) => {
                                        reload_studies();
                                        open_study.set(Some(study.clone()));
                                        active_chapter.set(None);
                                        chapters.set(Vec::new());
                                        load_chapters(study.id);
                                    }
                                    Err(error) => message.set(error),
                                }
                            });
                        }
                    >
                        {move || t("study.new")}
                    </button>
                </div>
                <ul class="study-rows">
                    {move || studies.get().into_iter().map(|study| {
                        let id = study.id.clone();
                        let title = study.title.clone();
                        let view_owner = view_owner.clone();
                        let selected = move || open_study.get().map(|s| s.id == id).unwrap_or(false);
                        view! {
                            <li
                                class="study-row"
                                class:selected=selected
                                on:click=move |_| {
                                    let id = study.id.clone();
                                    open_study.set(Some(study.clone()));
                                    view_owner.with(|| load_chapters(id));
                                }
                            >
                                <span class="study-row-title">{title.clone()}</span>
                                <span class="study-row-state">
                                    {if study.lifecycle == "published" {
                                        format!(" v{}", study.current_version)
                                    } else {
                                        " draft".to_string()
                                    }}
                                </span>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </aside>

            <section class="study-chapters">
                {move || match open_study.get() {
                    None => view! {
                        <p class="study-empty">
                            {move || t(if studies.with(Vec::is_empty) { "study.none" } else { "study.pick" })}
                        </p>
                    }.into_any(),
                    Some(study) => {
                        let study_id = study.id.clone();
                        let study_id_add = std::sync::Arc::new(study.id.clone());
                        let published = study.lifecycle == "published";
                        view! {
                            <div class="study-head">
                                <input
                                    class="study-title"
                                    prop:value=move || study.title.clone()
                                    prop:disabled=published
                                    on:change={
                                        let id = study_id.clone();
                                        move |event| {
                                        let title = event_target_value(&event);
                                        let id = id.clone();
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            match api::update_study(&id, Some(&title), None).await {
                                                Ok(updated) => adopt_study(studies, open_study, updated),
                                                Err(error) => message.set(error),
                                            }
                                        });
                                    }}
                                />
                                <span class="study-lifecycle">
                                    {if published { "published" } else { "draft" }}
                                </span>
                                <span class="study-progress" title=move || t("study.progress")>
                                    {move || {
                                        let (done, total) = chapters.with(|list| {
                                            progress.with(|rows| (chapters_done(list, rows), list.len()))
                                        });
                                        if total == 0 {
                                            String::new()
                                        } else {
                                            format!("{done}/{total}")
                                        }
                                    }}
                                </span>
                            </div>
                            <div class="chapter-actions">
                                <input
                                    class="chapter-title"
                                    prop:disabled=published
                                    placeholder=move || t("study.chapter_name")
                                    prop:value=move || new_chapter.get()
                                    on:input=move |event| new_chapter.set(event_target_value(&event))
                                />
                                <button
                                    class="chapter-add"
                                    prop:disabled=published
                                    on:click={
                                        let study_id = study_id_add.clone();
                                        move |_| {
                                            let title = new_chapter.get_untracked();
                                            let title = if title.trim().is_empty() { "Chapter".to_string() } else { title };
                                            let id = (*study_id).clone();
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                let result = api::create_chapter(&id, &title, "").await;
                                                if result.is_ok() {
                                                    new_chapter.set(String::new());
                                                }
                                                reload_after(id, result);
                                            });
                                        }
                                    }
                                >
                                    {move || t("study.add_chapter")}
                                </button>
                            </div>
                            <ul class="chapter-rows">
                                {move || {
                                    let list = chapters.get();
                                    let count = list.len();
                                    list.into_iter().enumerate().map(|(index, chapter)| {
                                        let id = chapter.id.clone();
                                        let id_dup = chapter.id.clone();
                                        let id_del = chapter.id.clone();
                                        let title = chapter.title.clone();
                                        let study_for_actions = study_id.clone();
                                        let selected = move || active_chapter.get().as_deref() == Some(id.as_str());
                                        view! {
                                            <li
                                                class="chapter-row"
                                                class:selected=selected
                                                on:click={
                                                    let id = chapter.id.clone();
                                                    move |_| {
                                                        active_chapter.set(Some(id.clone()));
                                                        let found = chapters
                                                            .with_untracked(|list| list.iter().find(|c| c.id == id).cloned());
                                                        notes.set(found.as_ref().map(|c| c.notes_md.clone()).unwrap_or_default());
                                                        // Selecting a chapter selects its first
                                                        // board and reloads it: the tree and the
                                                        // position belong to the chapter you are
                                                        // looking at, not the one you left.
                                                        if let Some(chapter) = found {
                                                            active_board.set(Some(first_board(&chapter)));
                                                        }
                                                        board_tick.update(|tick| *tick = tick.wrapping_add(1));
                                                        if let Some(study) = open_study.get_untracked() {
                                                            api::remember_chapter(&study.id, &id);
                                                        }
                                                    }
                                                }
                                            >
                                                <span class="chapter-ordinal">{index + 1}</span>
                                                <span class="chapter-name">{title}</span>
                                                <label class="chapter-done" title=move || t("study.done")>
                                                    <input
                                                        type="checkbox"
                                                        prop:checked={
                                                            let id = chapter.id.clone();
                                                            move || progress.get().iter().any(|(c, done)| *c == id && *done)
                                                        }
                                                        on:click=move |event| event.stop_propagation()
                                                        on:change={
                                                            let study_id = study_for_actions.clone();
                                                            let chapter_id = chapter.id.clone();
                                                            let board = chapter.primary_board_id.clone();
                                                            move |event| {
                                                                // A checkbox's value is "on", not a bool: read the
                                                                // element's checked state instead.
                                                                let completed = event
                                                                    .target()
                                                                    .and_then(|target| {
                                                                        wasm_bindgen::JsCast::dyn_into::<
                                                                            web_sys::HtmlInputElement,
                                                                        >(target)
                                                                        .ok()
                                                                    })
                                                                    .map(|input| input.checked())
                                                                    .unwrap_or(false);
                                                                let study_id = study_id.clone();
                                                                let chapter_id = chapter_id.clone();
                                                                let board = board.clone();
                                                                // Outlives the view: a write is finished even if the view closes.
                                                                spawn_detached(async move {
                                                                    match api::set_study_progress(
                                                                        &study_id,
                                                                        &chapter_id,
                                                                        &board,
                                                                        completed,
                                                                    )
                                                                    .await
                                                                    {
                                                                        Ok(()) => record_progress(progress, open_study, &study_id, chapter_id, completed),
                                                                        Err(error) => message.set(error),
                                                                    }
                                                                });
                                                            }
                                                        }
                                                    />
                                                </label>
                                                <span class="chapter-buttons">
                                                    <button
                                                        class="chapter-up"
                                                        title=move || t("study.move_up")
                                                        prop:disabled=index == 0 || published
                                                        on:click={
                                                            let study_id = study_for_actions.clone();
                                                            let id = chapter.id.clone();
                                                            move |event| {
                                                                event.stop_propagation();
                                                                reorder(study_id.clone(), id.clone(), -1);
                                                            }
                                                        }
                                                    >"↑"</button>
                                                    <button
                                                        class="chapter-down"
                                                        title=move || t("study.move_down")
                                                        prop:disabled=index + 1 == count || published
                                                        on:click={
                                                            let study_id = study_for_actions.clone();
                                                            let id = chapter.id.clone();
                                                            move |event| {
                                                                event.stop_propagation();
                                                                reorder(study_id.clone(), id.clone(), 1);
                                                            }
                                                        }
                                                    >"↓"</button>
                                                    <button
                                                        class="chapter-duplicate"
                                                        prop:disabled=published
                                                        on:click={
                                                            let study_id = study_for_actions.clone();
                                                            move |event| {
                                                                event.stop_propagation();
                                                                let study_id = study_id.clone();
                                                                let id = id_dup.clone();
                                                                // Outlives the view: a write is finished even if the view closes.
                                                                spawn_detached(async move {
                                                                    let result = api::duplicate_chapter(&study_id, &id).await;
                                                                    reload_after(study_id, result);
                                                                });
                                                            }
                                                        }
                                                    >{move || t("study.duplicate")}</button>
                                                    <button
                                                        class="chapter-delete"
                                                        prop:disabled=published
                                                        on:click={
                                                            let study_id = study_for_actions.clone();
                                                            move |event| {
                                                                event.stop_propagation();
                                                                let study_id = study_id.clone();
                                                                let id = id_del.clone();
                                                                // Outlives the view: a write is finished even if the view closes.
                                                                spawn_detached(async move {
                                                                    let result = api::delete_chapter(&study_id, &id).await;
                                                                    reload_after(study_id, result);
                                                                });
                                                            }
                                                        }
                                                    >"✕"</button>
                                                </span>
                                            </li>
                                        }
                                    }).collect_view()
                                }}
                            </ul>
                        }.into_any()
                    }
                }}
            </section>

            <section class="study-boards">
                {move || match (open_study.get(), active_chapter.get()) {
                    (Some(study), Some(chapter_id)) => {
                        let chapter = chapters
                            .get()
                            .into_iter()
                            .find(|c| c.id == chapter_id);
                        let boards = chapter.as_ref().map(board_ids_of).unwrap_or_default();
                        let primary = chapter
                            .as_ref()
                            .map(|c| c.primary_board_id.clone())
                            .unwrap_or_default();
                        let study_id = study.id.clone();
                        let study_id_add = study.id.clone();
                        let chapter_for_add = chapter_id.clone();
                        let published = study.lifecycle == "published";
                        view! {
                            <div class="board-strip">
                                {boards.into_iter().enumerate().map(|(index, board_id)| {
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
                                }).collect_view()}
                                <button
                                    class="strip-add"
                                    prop:disabled=published
                                    on:click={
                                        let study_id = study_id_add.clone();
                                        let chapter_id = chapter_for_add.clone();
                                        move |_| {
                                            let study_id = study_id.clone();
                                            let chapter_id = chapter_id.clone();
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                let result = api::add_chapter_board(&study_id, &chapter_id, "Board", None).await;
                                                reload_after(study_id, result);
                                            });
                                        }
                                    }
                                >{move || t("study.add_board")}</button>
                                <button
                                    class="strip-primary"
                                    prop:disabled=published
                                    on:click={
                                        let study_id = study_id.clone();
                                        let chapter_id = chapter_id.clone();
                                        move |_| {
                                            let Some(board_id) = active_board.get_untracked() else {
                                                message.set("choose a board first".to_string());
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
                            <div class="study-board-slot">
                                {move || match board.get() {
                                    Some(loaded) => {
                                        let pgn = crate::board::pgn_for(&loaded, &board_moves.get());
                                        let title = loaded.title.clone();
                                        let start_fen = loaded.start_fen.clone();
                                        let variant = loaded.variant.clone();
                                        if practising.get() {
                                            let on_done = Callback::new(move |_: (usize, usize)| {
                                                mark_practised();
                                            });
                                            return study_moves::practice(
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
                                                pgn=Signal::derive(move || pgn.clone())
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
                                            open_in_analysis.run((loaded, board_moves.get_untracked(), board_ply.get_untracked()));
                                        }
                                    }
                                >
                                    {move || t("study.open_board")}
                                </button>
                            </div>
                        }.into_any()
                    }
                    // With no study open, the column stays empty and is hidden.
                    _ if open_study.with(Option::is_none) => ().into_any(),
                    _ => view! { <p class="study-empty">{t("study.no_chapter")}</p> }.into_any(),
                }}
            </section>

            <section class="study-notes">
                {move || match (open_study.get(), active_chapter.get()) {
                    (Some(study), Some(chapter_id)) => {
                        let published = study.lifecycle == "published";
                        let study_id = study.id.clone();
                        let chapter_save = chapter_id.clone();
                        view! {
                            <div class="notes-head">
                                <span>{move || t("study.notes")}</span>
                                <button
                                    class="notes-preview-toggle"
                                    on:click=move |_| preview.update(|on| *on = !*on)
                                >
                                    {move || if preview.get() { t("study.edit") } else { t("study.preview") }}
                                </button>
                                <button
                                    class="notes-save"
                                    prop:disabled=published
                                    on:click={
                                        let study_id = study_id.clone();
                                        let chapter_save = chapter_save.clone();
                                        move |_| {
                                            let text = notes.get_untracked();
                                            let study_id = study_id.clone();
                                            let chapter_save = chapter_save.clone();
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                match api::update_chapter(&study_id, &chapter_save, None, Some(&text)).await {
                                                    Ok(_) => {
                                                        // The cached copy is what a chapter click shows;
                                                        // rows and board do not change, so no notification.
                                                        let _ = chapters.try_update_untracked(|list| {
                                                            if let Some(chapter) = list.iter_mut().find(|c| c.id == chapter_save) {
                                                                chapter.notes_md = text;
                                                            }
                                                        });
                                                        message.set("saved".to_string());
                                                    }
                                                    Err(error) => message.set(error),
                                                }
                                            });
                                        }
                                    }
                                >{move || t("common.save")}</button>
                            </div>
                            {move || if preview.get() {
                                // `render` escapes every character the note contains
                                // before adding its own tags, so a note cannot inject
                                // markup into the page.
                                view! {
                                    <div
                                        class="notes-preview"
                                        inner_html=crate::markdown::render(&notes.get())
                                    ></div>
                                }.into_any()
                            } else {
                                view! {
                                    <textarea
                                        class="notes-editor"
                                        prop:disabled=published
                                        prop:value=move || notes.get()
                                        on:input=move |event| notes.set(event_target_value(&event))
                                    ></textarea>
                                }.into_any()
                            }}
                            <div class="study-meta">
                                <label>
                                    {move || t("study.description")}
                                    <textarea
                                        class="study-description"
                                        prop:value={
                                            let study = study.clone();
                                            move || study.description_md.clone()
                                        }
                                        prop:disabled=published
                                        on:change=move |event| {
                                            let description = event_target_value(&event);
                                            let id = open_study.get_untracked().map(|study| study.id);
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                if let Some(id) = id {
                                                    match api::update_study(&id, None, Some(&description)).await {
                                                        Ok(updated) => adopt_study(studies, open_study, updated),
                                                        Err(error) => message.set(error),
                                                    }
                                                }
                                            });
                                        }
                                    ></textarea>
                                </label>
                                <label>
                                    {move || t("study.tags")}
                                    <input
                                        class="study-tags"
                                        placeholder="opening, tactics"
                                        prop:value={
                                            let study = study.clone();
                                            move || study.tags_text()
                                        }
                                        prop:disabled=published
                                        on:change={
                                            let id = study_id.clone();
                                            move |event| {
                                                let raw = event_target_value(&event);
                                                let tags: Vec<String> = raw
                                                    .split(',')
                                                    .map(str::trim)
                                                    .filter(|tag| !tag.is_empty())
                                                    .map(str::to_string)
                                                    .collect();
                                                let id = id.clone();
                                                // Outlives the view: a write is finished even if the view closes.
                                                spawn_detached(async move {
                                                    match api::update_study_tags(&id, &tags).await {
                                                        Ok(updated) => adopt_study(studies, open_study, updated),
                                                        Err(error) => message.set(error),
                                                    }
                                                });
                                            }
                                        }
                                    />
                                </label>
                                <button
                                    class="study-publish"
                                    prop:disabled=published
                                    on:click=move |_| {
                                        let Some(study) = open_study.get_untracked() else {
                                            return;
                                        };
                                        let id = study.id.clone();
                                        let version = study.current_version;
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            match api::publish_study(&id, version).await {
                                                Ok(published) => {
                                                    message.set(format!("published v{}", published.version));
                                                    if let Ok(list) = api::list_studies().await {
                                                        let updated = list.iter().find(|s| s.id == id).cloned();
                                                        studies.set(list);
                                                        if let Some(updated) = updated {
                                                            adopt_study(studies, open_study, updated);
                                                        }
                                                    }
                                                }
                                                Err(error) => message.set(error),
                                            }
                                        });
                                    }
                                >
                                    {move || t("study.publish")}
                                </button>
                            </div>
                        }.into_any()
                    }
                    // With no study open, the column stays empty and is hidden.
                    _ if open_study.with(Option::is_none) => ().into_any(),
                    _ => view! { <p class="study-empty">{t("study.no_chapter")}</p> }.into_any(),
                }}
            </section>
        </div>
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

/// The boards a chapter lists, read out of its JSON column.
fn board_ids_of(chapter: &ChapterInfo) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&chapter.board_ids_json).unwrap_or_default()
}

/// The board a chapter opens on: its first listed board, else its primary.
fn first_board(chapter: &ChapterInfo) -> String {
    board_ids_of(chapter)
        .into_iter()
        .next()
        .unwrap_or_else(|| chapter.primary_board_id.clone())
}

/// Takes a study the server returned: it replaces the rail's copy and, while
/// it is still the one open, the open copy. The columns are rebuilt only when
/// its lifecycle changed: they already show an edited title, description or
/// tags, and a rebuild restarts the board and a practice run.
fn adopt_study(
    studies: RwSignal<Vec<StudyInfo>>,
    open_study: RwSignal<Option<StudyInfo>>,
    updated: StudyInfo,
) {
    studies.update(|list| {
        if let Some(row) = list.iter_mut().find(|s| s.id == updated.id) {
            *row = updated.clone();
        }
    });
    open_study.maybe_update(|open| match open {
        Some(study) if study.id == updated.id => {
            let rebuild = study.lifecycle != updated.lifecycle;
            *study = updated;
            rebuild
        }
        _ => false,
    });
}

/// Takes a progress write that landed, if its study is still the one open:
/// the list holds the open study's rows.
fn record_progress(
    progress: RwSignal<Vec<(String, bool)>>,
    open_study: RwSignal<Option<StudyInfo>>,
    study: &str,
    chapter: String,
    completed: bool,
) {
    if !open_study
        .try_with_untracked(|open| open.as_ref().is_some_and(|s| s.id == study))
        .unwrap_or(false)
    {
        return;
    }
    progress.update(|rows| match rows.iter_mut().find(|(c, _)| *c == chapter) {
        Some(row) => row.1 = completed,
        None => rows.push((chapter, completed)),
    });
}

/// How many of `chapters` are ticked done. Progress rows of chapters no longer
/// in the study, or a chapter ticked on two boards, count once at most.
fn chapters_done(chapters: &[ChapterInfo], progress: &[(String, bool)]) -> usize {
    chapters
        .iter()
        .filter(|chapter| progress.iter().any(|(id, done)| *id == chapter.id && *done))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(id: &str) -> ChapterInfo {
        ChapterInfo {
            id: id.to_owned(),
            title: String::new(),
            primary_board_id: String::new(),
            board_ids_json: "[]".to_owned(),
            notes_md: String::new(),
        }
    }

    fn study(id: &str) -> StudyInfo {
        StudyInfo {
            id: id.to_owned(),
            title: String::new(),
            description_md: String::new(),
            lifecycle: "draft".to_owned(),
            current_version: 0,
            tags_json: "[]".to_owned(),
            updated: 0,
        }
    }

    #[test]
    fn an_edit_answer_rebuilds_the_columns_only_when_the_lifecycle_changed() {
        Owner::new().with(|| {
            let studies = RwSignal::new(vec![study("a"), study("b")]);
            let open_study = RwSignal::new(Some(study("a")));
            // Counts the builds of a column that renders the open study.
            let builds = StoredValue::new(0);
            let column = Memo::new(move |_| {
                open_study.track();
                builds.update_value(|n| *n += 1);
            });
            column.get();

            let tagged = StudyInfo {
                tags_json: r#"["endgame"]"#.to_owned(),
                ..study("a")
            };
            adopt_study(studies, open_study, tagged.clone());
            column.get();
            assert_eq!(builds.get_value(), 1, "a tag edit keeps the columns");
            assert_eq!(
                open_study.get_untracked().unwrap().tags_json,
                tagged.tags_json
            );
            assert_eq!(studies.get_untracked()[0].tags_json, tagged.tags_json);

            let published = StudyInfo {
                lifecycle: "published".to_owned(),
                ..tagged
            };
            adopt_study(studies, open_study, published);
            column.get();
            assert_eq!(builds.get_value(), 2, "publishing rebuilds them");

            let renamed = StudyInfo {
                title: "renamed".to_owned(),
                ..study("b")
            };
            adopt_study(studies, open_study, renamed);
            assert_eq!(open_study.get_untracked().unwrap().id, "a");
            assert_eq!(studies.get_untracked()[1].title, "renamed");
        });
    }

    #[test]
    fn a_progress_answer_applies_only_to_the_study_still_open() {
        Owner::new().with(|| {
            let progress = RwSignal::new(Vec::new());
            let open_study = RwSignal::new(Some(study("b")));
            record_progress(progress, open_study, "a", "a1".to_owned(), true);
            assert!(progress.get_untracked().is_empty(), "study a was left");
            record_progress(progress, open_study, "b", "b1".to_owned(), true);
            record_progress(progress, open_study, "b", "b1".to_owned(), false);
            assert_eq!(progress.get_untracked(), [("b1".to_owned(), false)]);
        });
    }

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

    #[test]
    fn done_counts_each_chapter_still_in_the_study_once() {
        let chapters = [chapter("a"), chapter("b")];
        let progress = [
            ("a".to_owned(), true),
            ("a".to_owned(), true),
            ("b".to_owned(), false),
            ("deleted".to_owned(), true),
        ];
        assert_eq!(chapters_done(&chapters, &progress), 1);
    }
}
