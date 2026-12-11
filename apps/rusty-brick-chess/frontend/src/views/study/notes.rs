//! The notes column: the chapter's markdown notes, and the study's
//! description, tags and publishing.

use crate::latest::spawn_detached;
use leptos::prelude::*;

use super::{Page, open_in};
use crate::api;

pub(super) fn column(page: Page) -> impl IntoView {
    let Page {
        studies,
        study_id: open_id,
        shown,
        chapters,
        active_chapter,
        notes,
        preview,
        ..
    } = page;
    let message = page.ctx.shell.status;
    let t = move |key: &'static str| page.t(key);
    view! {
        <section class="study-notes">
            {move || match (shown.get(), active_chapter.get()) {
                (Some((study_id, published)), Some(chapter_id)) => {
                    let chapter_save = chapter_id.clone();
                    let description = page.field(|study| study.description_md.clone());
                    let tags = page.field(|study| study.tags());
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
                                    prop:value=move || description.get()
                                    prop:disabled=published
                                    on:change=move |event| {
                                        let description = event_target_value(&event);
                                        let id = open_id.get_untracked();
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            if let Some(id) = id {
                                                match api::update_study(&id, None, Some(&description)).await {
                                                    Ok(updated) => page.adopt(updated),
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
                                    prop:value=move || tags.get().join(", ")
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
                                                    Ok(updated) => page.adopt(updated),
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
                                    let open = studies.with_untracked(|list| {
                                        open_in(list, open_id.get_untracked().as_deref())
                                            .map(|study| (study.id.clone(), study.current_version))
                                    });
                                    let Some((id, version)) = open else {
                                        return;
                                    };
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        match api::publish_study(&id, version).await {
                                            Ok(published) => {
                                                message.set(format!("published v{}", published.version));
                                                page.reload_studies();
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
                _ if shown.with(Option::is_none) => ().into_any(),
                _ => view! { <p class="study-empty">{t("study.no_chapter")}</p> }.into_any(),
            }}
        </section>
    }
}
