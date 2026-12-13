//! The chapters column: the open study's title and progress, and its
//! chapters, which can be added, reordered, duplicated, deleted and ticked.

use crate::latest::spawn_detached;
use leptos::prelude::*;

use super::position;
use super::{Page, chapter_done, chapter_score, chapters_done, first_board, record_progress};
use crate::api;
use crate::i18n;

pub(super) fn column(page: Page) -> impl IntoView {
    let Page {
        studies,
        shown,
        chapters,
        active_chapter,
        active_board,
        typed_notes,
        new_chapter,
        new_chapter_fen,
        board_tick,
        progress,
        ..
    } = page;
    let message = page.ctx.shell.status;
    // The chapter whose name is being edited, and its field.
    let renaming = RwSignal::new(None::<String>);
    let rename_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if renaming.get().is_some()
            && let Some(input) = rename_input.get()
        {
            let _ = input.focus();
            input.select();
        }
    });
    let t = move |key: &'static str| page.t(key);
    let reload_after =
        move |study_id: String, result: Result<(), String>| page.reload_after(study_id, result);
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

    view! {
        <section class="study-chapters">
            {move || match shown.get() {
                None => view! {
                    <p class="study-empty">
                        {move || t(if studies.with(Vec::is_empty) { "study.none" } else { "study.pick" })}
                    </p>
                }.into_any(),
                Some((study_id, published)) => {
                    let study_id_add = std::sync::Arc::new(study_id.clone());
                    let title = page.field(|study| study.title.clone());
                    let frozen = page.frozen(published);
                    let locked = page.locked;
                    view! {
                        <div class="study-head">
                            <input
                                class="study-title"
                                prop:value=move || title.get()
                                prop:disabled=frozen
                                on:change={
                                    let id = study_id.clone();
                                    move |event| {
                                    let title = event_target_value(&event);
                                    let id = id.clone();
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        match api::update_study(&id, Some(&title), None).await {
                                            Ok(updated) => page.adopt(updated),
                                            Err(error) => message.set(error),
                                        }
                                    });
                                }}
                            />
                            <span class="study-lifecycle" data-locked=move || locked.get().to_string()>
                                {move || {
                                    let state = t(if published { "study.published" } else { "study.draft" });
                                    if locked.get() { format!("{state} · {}", t("study.locked")) } else { state.to_owned() }
                                }}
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
                        {super::lifecycle::bar(page, study_id.clone(), published)}
                        <div class="chapter-actions">
                            <input
                                class="chapter-title"
                                prop:disabled=frozen
                                placeholder=move || t("study.chapter_name")
                                prop:value=move || new_chapter.get()
                                on:input=move |event| new_chapter.set(event_target_value(&event))
                            />
                            <button
                                class="chapter-add"
                                prop:disabled=frozen
                                on:click={
                                    let study_id = study_id_add.clone();
                                    move |_| {
                                        let Ok(fen) = position::checked_fen(&new_chapter_fen.get_untracked()) else {
                                            message.set(t("study.fen_invalid").to_owned());
                                            return;
                                        };
                                        let title = new_chapter.get_untracked();
                                        let title = if title.trim().is_empty() {
                                            let next = chapters.with_untracked(Vec::len) + 1;
                                            i18n::tf(&page.ctx.settings.language.get_untracked(), "study.chapter_n", &[("n", next.to_string())])
                                        } else {
                                            title
                                        };
                                        let id = (*study_id).clone();
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            let result = api::create_chapter(&id, &title, fen.as_deref().unwrap_or("")).await;
                                            if result.is_ok() {
                                                new_chapter.set(String::new());
                                                new_chapter_fen.set(String::new());
                                            }
                                            reload_after(id, result);
                                        });
                                    }
                                }
                            >
                                {move || t("study.add_chapter")}
                            </button>
                        </div>
                        {position::field(page, new_chapter_fen, frozen)}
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
                                                    // Choosing a chapter shows its stored notes.
                                                    typed_notes.set(None);
                                                    // Selecting a chapter selects its first
                                                    // board and reloads it: the tree and the
                                                    // position belong to the chapter you are
                                                    // looking at, not the one you left.
                                                    if let Some(chapter) = found {
                                                        active_board.set(Some(first_board(&chapter)));
                                                    }
                                                    board_tick.update(|tick| *tick = tick.wrapping_add(1));
                                                    if let Some(study) = page.study_id.get_untracked() {
                                                        api::remember_chapter(&study, &id);
                                                    }
                                                }
                                            }
                                        >
                                            <span class="chapter-ordinal">{index + 1}</span>
                                            {
                                                let id = chapter.id.clone();
                                                let study_id = study_for_actions.clone();
                                                move || if renaming.get().as_deref() == Some(id.as_str()) {
                                                    let study_id = study_id.clone();
                                                    let chapter_id = id.clone();
                                                    let original = title.clone();
                                                    let original_for_escape = title.clone();
                                                    view! {
                                                        <input
                                                            class="chapter-name-input"
                                                            aria-label=move || t("study.chapter_name")
                                                            prop:value=title.clone()
                                                            node_ref=rename_input
                                                            on:click=|event| event.stop_propagation()
                                                            on:keydown=move |event| match event.key().as_str() {
                                                                "Enter" => {
                                                                    event.prevent_default();
                                                                    if let Some(input) = rename_input.get_untracked() {
                                                                        let _ = input.blur();
                                                                    }
                                                                }
                                                                "Escape" => {
                                                                    // Taking the field away may blur it: blurred
                                                                    // with its old name, it saves nothing.
                                                                    if let Some(input) = rename_input.get_untracked() {
                                                                        input.set_value(&original_for_escape);
                                                                    }
                                                                    renaming.set(None);
                                                                }
                                                                _ => {}
                                                            }
                                                            on:blur=move |event| {
                                                                renaming.set(None);
                                                                let name = event_target_value(&event).trim().to_owned();
                                                                if name.is_empty() || name == original {
                                                                    return;
                                                                }
                                                                let study_id = study_id.clone();
                                                                let chapter_id = chapter_id.clone();
                                                                // Outlives the view: a write is finished even if the view closes.
                                                                spawn_detached(async move {
                                                                    let result = api::update_chapter(&study_id, &chapter_id, Some(&name), None).await;
                                                                    reload_after(study_id, result);
                                                                });
                                                            }
                                                        />
                                                    }.into_any()
                                                } else {
                                                    view! { <span class="chapter-name">{title.clone()}</span> }.into_any()
                                                }
                                            }
                                            <label class="chapter-done" title=move || t("study.done")>
                                                <input
                                                    type="checkbox"
                                                    prop:checked={
                                                        let id = chapter.id.clone();
                                                        move || progress.with(|rows| chapter_done(rows, &id))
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
                                                                    Ok(()) => record_progress(progress, page.study_id, &study_id, (&chapter_id, &board), |row| row.completed = completed),
                                                                    Err(error) => message.set(error),
                                                                }
                                                            });
                                                        }
                                                    }
                                                />
                                                {
                                                    let id = chapter.id.clone();
                                                    move || progress.with(|rows| chapter_score(rows, &id)).map(|score| view! {
                                                        <span class="chapter-score" title=move || t("study.score_title")>
                                                            {format!(" {}%", (score * 100.0).round())}
                                                        </span>
                                                    })
                                                }
                                            </label>
                                            <span class="chapter-buttons">
                                                <button
                                                    class="chapter-up"
                                                    title=move || t("study.move_up")
                                                    prop:disabled=move || index == 0 || frozen()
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
                                                    prop:disabled=move || index + 1 == count || frozen()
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
                                                    class="chapter-rename"
                                                    title=move || t("study.rename_chapter")
                                                    prop:disabled=frozen
                                                    on:click={
                                                        let id = chapter.id.clone();
                                                        move |event| {
                                                            event.stop_propagation();
                                                            renaming.set(Some(id.clone()));
                                                        }
                                                    }
                                                >{move || t("common.rename")}</button>
                                                <button
                                                    class="chapter-duplicate"
                                                    prop:disabled=frozen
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
                                                    prop:disabled=frozen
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
                                                    title=move || t("study.delete_chapter")
                                                    aria-label=move || t("study.delete_chapter")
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
    }
}
