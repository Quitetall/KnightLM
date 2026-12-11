//! The chapters column: the open study's title and progress, and its
//! chapters, which can be added, reordered, duplicated, deleted and ticked.

use crate::latest::spawn_detached;
use leptos::prelude::*;

use super::{Page, adopt_study, chapters_done, first_board, record_progress};
use crate::api;

pub(super) fn column(page: Page) -> impl IntoView {
    let Page {
        studies,
        open_study,
        chapters,
        active_chapter,
        active_board,
        notes,
        new_chapter,
        board_tick,
        progress,
        ..
    } = page;
    let message = page.ctx.shell.status;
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
    }
}
