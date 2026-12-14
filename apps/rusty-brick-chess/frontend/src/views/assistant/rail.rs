//! The rail of conversations: the list and the one restored on open, a new
//! chat, search, rename, pin, archive and delete.

use leptos::prelude::*;

use super::Chat;
use crate::ai_api;
use crate::i18n;
use crate::latest::spawn_detached;
use crate::views::{AppState, ShellState};

pub(super) fn rail(chat: Chat, ctx: AppState) -> impl IntoView {
    let Chat {
        tasks,
        alive,
        language,
        sessions,
        selected,
        in_flight,
        error,
        ..
    } = chat;
    let ShellState {
        workspaces,
        active_ws,
        ..
    } = ctx.shell;
    let pin_session = crate::handlers::pin_session(ctx);
    // A pinned tab starts on its conversation; every other tab returns to the
    // one that was last open. Read now: until the list arrives nothing is
    // selected, and the remember effect below clears the stored one.
    let active = active_ws.get_untracked();
    let remembered = workspaces
        .with_untracked(|list| {
            list.iter()
                .find(|ws| ws.key == active)
                .and_then(|ws| ws.session_id.clone())
        })
        .or_else(crate::model::read_active_ai_session);
    // Rail controls: a search filter and an inline rename.
    let query = RwSignal::new(String::new());
    let renaming = RwSignal::new(None::<String>);
    let rename_text = RwSignal::new(String::new());
    // The Archived view: conversations archived from the rail, read when shown.
    let show_archived = RwSignal::new(false);
    let archived = RwSignal::new(Vec::<rbc_wire::AiSession>::new());
    let matches = move |session: &rbc_wire::AiSession| {
        let needle = query.with(|query| query.trim().to_lowercase());
        needle.is_empty()
            || session.title.to_lowercase().contains(&needle)
            || session.mode.to_lowercase().contains(&needle)
    };
    let toggle_archived = move || {
        let showing = !show_archived.get_untracked();
        show_archived.set(showing);
        if !showing {
            return;
        }
        archived.set(Vec::new());
        tasks.spawn(async move {
            match ai_api::list_archived_ai_sessions().await {
                Ok(list) => archived.set(list),
                Err(failure) => error.set(failure),
            }
        });
    };
    let delete = move |id: String, title: String| {
        let lang = language.get_untracked();
        let ask = i18n::tf(&lang, "assistant.delete_confirm", &[("title", title)]);
        let confirmed = web_sys::window()
            .and_then(|w| w.confirm_with_message(&ask).ok())
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::delete_ai_session(&id).await {
                Ok(()) => {
                    let _ = archived.try_update(|list| list.retain(|s| s.id != id));
                }
                Err(failure) => {
                    let _ = error.try_set(failure);
                }
            }
        });
    };
    let restore = move |id: String| {
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::restore_ai_session(&id).await {
                Ok(session) if alive.current() => {
                    archived.update(|list| list.retain(|s| s.id != id));
                    sessions.update(|list| list.insert(0, session));
                    show_archived.set(false);
                    selected.set(Some(id));
                }
                Ok(_) => {}
                Err(failure) => {
                    let _ = error.try_set(failure);
                }
            }
        });
    };

    // Load the session rail once on mount. Restoring the first session keeps the
    // tab useful after a reload; an empty list shows the new-chat empty state.
    Effect::new(move |_| {
        let remembered = remembered.clone();
        tasks.spawn(async move {
            match ai_api::list_ai_sessions().await {
                Ok(list) => {
                    // Return to the conversation that was open, when it still
                    // exists; otherwise start from the newest one.
                    let restored = remembered
                        .filter(|id| list.iter().any(|session| &session.id == id))
                        .or_else(|| list.first().map(|session| session.id.clone()));
                    sessions.set(list);
                    if selected.get_untracked().is_none() {
                        selected.set(restored);
                    }
                }
                Err(e) => error.set(e),
            }
        });
    });

    // Remember the open conversation so a reload comes back to it.
    Effect::new(move |_| {
        crate::model::write_active_ai_session(selected.get().as_deref());
    });

    let new_chat = move || {
        if in_flight.with_untracked(Option::is_some) {
            return;
        }
        let title = i18n::t(&language.get_untracked(), "assistant.new_chat").to_string();
        error.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::create_ai_session(&title, rbc_wire::SessionMode::Chat).await {
                Ok(session) => {
                    let id = session.id.clone();
                    sessions.update(|list| list.insert(0, session));
                    selected.set(Some(id));
                }
                Err(e) => error.set(e),
            }
        });
    };

    view! {
        <aside class="engine-pane" style="min-height:0;overflow:hidden;">
            <div class="panel-head">
                <h2>{move || i18n::t(&language.get(), "assistant.sessions")}</h2>
            </div>
            <button on:click=move |_| new_chat()>
                {move || i18n::t(&language.get(), "assistant.new_chat")}
            </button>
            <button
                class="rail-archived"
                aria-pressed=move || show_archived.get().to_string()
                on:click=move |_| toggle_archived()
            >
                {move || i18n::t(&language.get(), "assistant.archived")}
            </button>
            <input
                type="search"
                placeholder=move || i18n::t(&language.get(), "assistant.search")
                aria-label=move || i18n::t(&language.get(), "assistant.search")
                prop:value=move || query.get()
                on:input=move |event| query.set(event_target_value(&event))
                class="assistant-field"
            />
            {move || match renaming.get() {
                Some(id) => {
                    let id_save = id.clone();
                    let sessions = sessions;
                    view! {
                        <div style="display:flex;gap:.3rem;">
                            <input
                                type="text"
                                aria-label=move || i18n::t(&language.get(), "common.rename")
                                prop:value=move || rename_text.get()
                                on:input=move |event| rename_text.set(event_target_value(&event))
                                class="assistant-field"
                                style="flex:1 1 auto;min-width:0;"
                            />
                            <button
                                on:click=move |_| {
                                    let id = id_save.clone();
                                    let title = rename_text.get_untracked().trim().to_string();
                                    if title.is_empty() {
                                        return;
                                    }
                                    // The editor stays open until the rename lands, so a
                                    // refused one can be corrected and saved again.
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        match ai_api::rename_ai_session(&id, &title).await {
                                            Ok(_) => {
                                                sessions.update(|list| {
                                                    if let Some(session) = list.iter_mut().find(|s| s.id == id) {
                                                        session.title = title;
                                                    }
                                                });
                                                if alive.current() && renaming.get_untracked().as_deref() == Some(id.as_str()) {
                                                    renaming.set(None);
                                                }
                                            }
                                            Err(failure) => {
                                                let _ = error.try_set(failure);
                                            }
                                        }
                                    });
                                }
                            >
                                {move || i18n::t(&language.get(), "common.save")}
                            </button>
                            <button on:click=move |_| renaming.set(None)>
                                {move || i18n::t(&language.get(), "common.cancel")}
                            </button>
                        </div>
                    }.into_any()
                }
                None => ().into_any(),
            }}
            {move || show_archived.get().then(|| view! {
                <div class="rail-archived-list" style="display:flex;flex-direction:column;gap:.3rem;overflow-y:auto;min-height:0;flex:1 1 auto;">
                    {move || archived
                        .get()
                        .into_iter()
                        .filter(|session| matches(session))
                        .map(|session| {
                            let id = session.id.clone();
                            let (delete_id, title) = (session.id.clone(), session.title.clone());
                            view! {
                                <div class="archived-session" style="display:flex;gap:.2rem;align-items:center;">
                                    <span style="flex:1 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;" title=session.title.clone()>
                                        {session.title.clone()}
                                    </span>
                                    <button class="session-restore" on:click=move |_| restore(id.clone())>
                                        {move || i18n::t(&language.get(), "assistant.restore")}
                                    </button>
                                    <button class="session-delete" on:click=move |_| delete(delete_id.clone(), title.clone())>
                                        {move || i18n::t(&language.get(), "assistant.delete")}
                                    </button>
                                </div>
                            }
                        })
                        .collect_view()}
                    {move || archived.with(Vec::is_empty).then(|| view! {
                        <div class="muted">{move || i18n::t(&language.get(), "assistant.no_archived")}</div>
                    })}
                </div>
            })}
            <div
                style="display:flex;flex-direction:column;gap:.3rem;overflow-y:auto;min-height:0;flex:1 1 auto;"
                hidden=move || show_archived.get()
            >
                {move || {
                    sessions
                        .get()
                        .into_iter()
                        .filter(|session| matches(session))
                        .map(|session| {
                            let id_class = session.id.clone();
                            let id_click = session.id.clone();
                            let title = session.title.clone();
                            let mode = session.mode.clone();
                            let id_rename = session.id.clone();
                            let id_archive = session.id.clone();
                            let id_pin = session.id.clone();
                            let title_for_rename = title.clone();
                            let sessions_for_archive = sessions;
                            let selected_for_archive = selected;
                            view! {
                                <div style="display:flex;gap:.2rem;align-items:center;">
                                    <button
                                        class=move || {
                                            if selected.get().as_deref() == Some(id_class.as_str()) {
                                                "dock-tab active"
                                            } else {
                                                "dock-tab"
                                            }
                                        }
                                        style="flex:1 1 auto;min-width:0;display:flex;justify-content:space-between;align-items:center;gap:.4rem;text-align:left;"
                                        title=title.clone()
                                        on:click=move |_| selected.set(Some(id_click.clone()))
                                    >
                                        <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">
                                            {title.clone()}
                                        </span>
                                        <span class="muted">{mode}</span>
                                    </button>
                                    <button
                                        title=move || i18n::t(&language.get(), "common.rename")
                                        aria-label=move || i18n::t(&language.get(), "common.rename")
                                        on:click=move |_| {
                                            rename_text.set(title_for_rename.clone());
                                            renaming.set(Some(id_rename.clone()));
                                        }
                                    >
                                        "✎"
                                    </button>
                                    <button
                                        title=move || i18n::t(&language.get(), "assistant.pin")
                                        aria-label=move || i18n::t(&language.get(), "assistant.pin")
                                        on:click=move |_| pin_session(id_pin.clone())
                                    >
                                        "⧉"
                                    </button>
                                    <button
                                        title=move || i18n::t(&language.get(), "assistant.archive")
                                        aria-label=move || i18n::t(&language.get(), "assistant.archive")
                                        on:click=move |_| {
                                            let id = id_archive.clone();
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                match ai_api::archive_ai_session(&id).await {
                                                    Ok(()) if alive.current() => {
                                                        sessions_for_archive.update(|list| list.retain(|s| s.id != id));
                                                        if selected_for_archive.get_untracked().as_deref() == Some(id.as_str()) {
                                                            let next = sessions_for_archive
                                                                .get_untracked()
                                                                .first()
                                                                .map(|s| s.id.clone());
                                                            selected_for_archive.set(next);
                                                        }
                                                    }
                                                    Ok(()) => {}
                                                    Err(failure) => {
                                                        let _ = error.try_set(failure);
                                                    }
                                                }
                                            });
                                        }
                                    >
                                        "×"
                                    </button>
                                </div>
                            }
                        })
                        .collect_view()
                }}
                {move || {
                    sessions
                        .get()
                        .is_empty()
                        .then(|| view! {
                            <div class="muted">
                                {i18n::t(&language.get(), "assistant.no_sessions")}
                            </div>
                        })
                }}
            </div>
        </aside>
    }
}
