//! The workspace tab strip, working like En Croissant's tabs: `+` opens a blank
//! New tab, rename by double-click or F2, middle-click closes, drag reorders,
//! right-click opens Rename / Duplicate / Close / Close others, and a tab with
//! unsaved moves asks before it closes.

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::i18n;
use crate::model::Workspace;
use crate::views::AppCtx;
use crate::views::AppState;
use crate::views::icons::icon;

fn focus_tab(key: u32) {
    Timeout::new(0, move || {
        if let Some(document) = web_sys::window().and_then(|window| window.document())
            && let Ok(Some(button)) =
                document.query_selector(&format!("[data-workspace-key='{key}'] .ws-name"))
            && let Ok(button) = button.dyn_into::<web_sys::HtmlElement>()
        {
            let _ = button.focus();
        }
    })
    .forget();
}

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "database" => "database",
        "openings" => "openings",
        "puzzles" => "puzzles",
        "review" => "review",
        "assistant" => "assistant",
        "play" => "play-tab",
        "new" => "new",
        _ => "analysis",
    }
}

/// The tab strip above the page.
pub fn workspaces_bar(ctx: AppCtx) -> impl IntoView {
    let state = ctx.state;
    let AppState {
        workspaces,
        active_ws,
        renaming_ws,
        rename_text,
        new_tab_kind,
        language,
        tab_menu,
        drag_ws,
        ..
    } = state;
    let activate_workspace = move |key| ctx.activate_workspace.run(key);
    let commit_rename = move || ctx.commit_rename.run(());
    let move_workspace = move |key, delta| ctx.move_workspace.run((key, delta));
    let new_workspace = move || ctx.new_workspace.run(());
    let open_page_tab = move |kind| ctx.open_page_tab.run(kind);
    let new_blank_tab = crate::handlers::new_blank_tab(state);
    let request_close = crate::handlers::request_close(state);
    let reorder = crate::handlers::reorder_workspace(state);
    let start_rename = move |key: u32| {
        let title = workspaces.with_untracked(|list| {
            list.iter()
                .find(|w| w.key == key)
                .map(|w| w.title.clone())
                .unwrap_or_default()
        });
        rename_text.set(title);
        renaming_ws.set(Some(key));
    };
    let tr = move |key: &'static str| i18n::t(&language.get(), key);

    view! {
        <div class="workspaces" role="tablist" aria-label=move || tr("ws.label")>
            <For
                each=move || workspaces.get()
                key=|ws| (ws.key, ws.title.clone(), ws.kind.clone())
                children=move |ws: Workspace| {
                    let key = ws.key;
                    let rename_ref = NodeRef::<leptos::html::Input>::new();
                    Effect::new(move |_| {
                        if renaming_ws.get() == Some(key) {
                            Timeout::new(0, move || {
                                if let Some(input) = rename_ref.try_get_untracked().flatten() {
                                    let _ = input.focus();
                                }
                            }).forget();
                        }
                    });
                    let kind = ws.kind.clone();
                    let title = StoredValue::new(ws.title.clone());
                    view! {
                        <div
                            data-workspace-key=key
                            class=move || {
                                let mut c = String::from("ws-tab");
                                if active_ws.get() == key { c.push_str(" active"); }
                                if drag_ws.get() == Some(key) { c.push_str(" dragging"); }
                                c
                            }
                            draggable="true"
                            on:dragstart=move |ev: web_sys::DragEvent| {
                                drag_ws.set(Some(key));
                                if let Some(dt) = ev.data_transfer() {
                                    let _ = dt.set_data("text/plain", &key.to_string());
                                    dt.set_effect_allowed("move");
                                }
                            }
                            on:dragover=move |ev: web_sys::DragEvent| {
                                if drag_ws.get_untracked().is_some() { ev.prevent_default(); }
                            }
                            on:drop=move |ev: web_sys::DragEvent| {
                                ev.prevent_default();
                                if let Some(from) = drag_ws.get_untracked() && from != key {
                                    let to = workspaces.with_untracked(|list| {
                                        list.iter().position(|w| w.key == key).unwrap_or(0)
                                    });
                                    reorder(from, to);
                                }
                                drag_ws.set(None);
                            }
                            on:dragend=move |_| drag_ws.set(None)
                            on:auxclick=move |ev: web_sys::MouseEvent| {
                                if ev.button() == 1 {
                                    ev.prevent_default();
                                    request_close(key);
                                }
                            }
                            on:mousedown=move |ev: web_sys::MouseEvent| {
                                // Keep the middle button from starting autoscroll.
                                if ev.button() == 1 { ev.prevent_default(); }
                            }
                            on:contextmenu=move |ev: web_sys::MouseEvent| {
                                ev.prevent_default();
                                tab_menu.set(Some((key, ev.client_x(), ev.client_y())));
                            }
                        >
                            <span class=format!("ws-kind kind-{kind}")>{icon(kind_icon(&kind))}</span>
                            {move || {
                                if renaming_ws.get() == Some(key) {
                                    view! {
                                        <input
                                            class="ws-rename"
                                            node_ref=rename_ref
                                            aria-label=move || tr("common.rename")
                                            prop:value=move || rename_text.get()
                                            on:input=move |ev| rename_text.set(event_target_value(&ev))
                                            on:change=move |_| commit_rename()
                                            // Clicking away saves too; Escape clears the
                                            // rename first, so its blur saves nothing.
                                            on:blur=move |_| commit_rename()
                                            on:keydown=move |ev| {
                                                if ev.key() == i18n::t(&language.get(), "common.enter") {
                                                    commit_rename();
                                                    focus_tab(key);
                                                } else if ev.key() == "Escape" {
                                                    renaming_ws.set(None);
                                                    focus_tab(key);
                                                }
                                            }
                                        />
                                    }
                                        .into_any()
                                } else {
                                    view! {
                                        <button
                                            class="ws-name"
                                            role="tab"
                                            aria-selected=move || (active_ws.get() == key).to_string()
                                            title=title.get_value()
                                            on:click=move |_| activate_workspace(key)
                                            on:dblclick=move |_| start_rename(key)
                                            on:keydown=move |ev| {
                                                if ev.key() == "F2" {
                                                    ev.prevent_default();
                                                    start_rename(key);
                                                }
                                            }
                                        >
                                            {title.get_value()}
                                        </button>
                                    }
                                        .into_any()
                                }
                            }}
                            // Shown on hover and keyboard focus; drag and the menu do the same.
                            <span class="ws-tools">
                                <button
                                    class="ws-icon"
                                    title=move || tr("common.rename")
                                    aria-label="Rename workspace"
                                    on:click=move |_| start_rename(key)
                                >
                                    "✎"
                                </button>
                                <button
                                    class="ws-icon"
                                    title=move || tr("ws.move_left")
                                    aria-label="Move workspace left"
                                    on:click=move |_| move_workspace(key, -1)
                                >
                                    "‹"
                                </button>
                                <button
                                    class="ws-icon"
                                    title=move || tr("ws.move_right")
                                    aria-label="Move workspace right"
                                    on:click=move |_| move_workspace(key, 1)
                                >
                                    "›"
                                </button>
                            </span>
                            <button
                                class="ws-close"
                                title=move || tr("ws.close")
                                aria-label=move || tr("ws.close")
                                on:click=move |_| request_close(key)
                            >
                                {icon("close")}
                            </button>
                        </div>
                    }
                }
            />
            <button
                class="ws-plus"
                title=move || format!("{} (Ctrl+T)", tr("ws.new_tab"))
                aria-label=move || tr("ws.new_tab")
                on:click=move |_| new_blank_tab()
            >
                {icon("new")}
            </button>
            <select
                class="ws-new"
                aria-label=move || tr("ws.open_as")
                prop:value=move || new_tab_kind.get()
                on:change=move |ev| {
                    let kind = event_target_value(&ev);
                    new_tab_kind.set(String::new());
                    match kind.as_str() {
                        "analysis" => new_workspace(),
                        "database" | "openings" | "puzzles" => open_page_tab(kind.clone()),
                        _ => {}
                    }
                }
            >
                <option value="">{move || tr("ws.open_as")}</option>
                <option value="analysis">{move || tr("nav.analysis")}</option>
                <option value="database">{move || tr("nav.library")}</option>
                <option value="openings">{move || tr("nav.openings")}</option>
                <option value="puzzles">{move || tr("nav.puzzles")}</option>
            </select>
        </div>
        {tab_menu_view(ctx)}
        {close_prompt(ctx)}
    }
}

/// The right-click menu of a tab.
fn tab_menu_view(ctx: AppCtx) -> impl IntoView {
    let state = ctx.state;
    let AppState {
        tab_menu,
        workspaces,
        renaming_ws,
        rename_text,
        language,
        ..
    } = state;
    let duplicate = crate::handlers::duplicate_workspace(state);
    let request_close = crate::handlers::request_close(state);
    let close_others = crate::handlers::close_others(state);
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    move || {
        let (key, x, y) = tab_menu.get()?;
        let ws = workspaces.with(|list| list.iter().find(|w| w.key == key).cloned())?;
        let can_duplicate = ws.kind == "analysis";
        let title = StoredValue::new(ws.title.clone());
        let done = move || tab_menu.set(None);
        Some(view! {
            <div
                class="ctx-scrim"
                on:click=move |_| done()
                on:contextmenu=move |ev| { ev.prevent_default(); done(); }
            ></div>
            <div
                class="ctx"
                role="menu"
                aria-label=move || tr("ws.menu")
                style=format!("left:{x}px;top:{y}px")
                on:keydown=move |ev| if ev.key() == "Escape" { done(); }
            >
                <button role="menuitem" on:click=move |_| {
                    done();
                    rename_text.set(title.get_value());
                    renaming_ws.set(Some(key));
                }>{move || tr("common.rename")}<kbd>"F2"</kbd></button>
                <button role="menuitem" disabled=!can_duplicate on:click=move |_| { done(); duplicate(key); }>
                    {move || tr("ws.duplicate")}
                </button>
                <hr/>
                <button role="menuitem" on:click=move |_| { done(); request_close(key); }>
                    {move || tr("ws.close")}<kbd>"Ctrl W"</kbd>
                </button>
                <button role="menuitem" on:click=move |_| { done(); close_others(key); }>
                    {move || tr("ws.close_others")}
                </button>
            </div>
        })
    }
}

/// "Close this tab?" for a tab whose moves are not in the Library.
fn close_prompt(ctx: AppCtx) -> impl IntoView {
    let state = ctx.state;
    let AppState {
        confirm_close,
        workspaces,
        language,
        ..
    } = state;
    let resolve = crate::handlers::resolve_close(state);
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    move || {
        let key = confirm_close.get()?;
        let title = workspaces.with(|list| {
            list.iter()
                .find(|w| w.key == key)
                .map(|w| w.title.clone())
                .unwrap_or_default()
        });
        let body = i18n::tf(
            &language.get_untracked(),
            "ws.close_unsaved",
            &[("title", title)],
        );
        Some(view! {
            <div class="scrim" on:click=move |_| resolve("cancel")>
                <div
                    class="dialog"
                    role="alertdialog"
                    aria-modal="true"
                    aria-labelledby="close-prompt-h"
                    on:click=move |ev| ev.stop_propagation()
                    on:keydown=move |ev| if ev.key() == "Escape" { resolve("cancel"); }
                >
                    <h2 id="close-prompt-h">{move || tr("ws.close_q")}</h2>
                    <p>{body}</p>
                    <div class="dialog-actions">
                        <button class="btn primary" autofocus on:click=move |_| resolve("save")>{move || tr("ws.save_close")}</button>
                        <button class="btn" on:click=move |_| resolve("discard")>{move || tr("ws.discard_close")}</button>
                        <button class="btn ghost" on:click=move |_| resolve("cancel")>{move || tr("common.cancel")}</button>
                    </div>
                </div>
            </div>
        })
    }
}
