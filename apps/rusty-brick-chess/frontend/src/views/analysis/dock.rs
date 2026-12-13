//! The dock beside the Analysis panel: the AI coach's chat, or a UCI
//! console on one of your engines.

use crate::i18n;
use crate::model::Dock;
use crate::views::{AppState, DockState, SettingsState};
use leptos::prelude::*;

pub(super) fn dock(ctx: AppState) -> impl IntoView {
    let dock = ctx.dock.dock;
    let language = ctx.settings.language;
    move || {
        let kind = dock.get()?;
        Some(view! {
            <div class="engine-dock">
                <div class="dock-head">
                    <div class="dock-tabs">
                        <button
                            class=if kind == Dock::Chat { "dock-tab active" } else { "dock-tab" }
                            on:click=move |_| dock.set(Some(Dock::Chat))
                        >
                            {move || i18n::t(&language.get(), "analysis.ai")}
                        </button>
                        <button
                            class=if kind == Dock::Console { "dock-tab active" } else { "dock-tab" }
                            on:click=move |_| dock.set(Some(Dock::Console))
                        >
                            {move || i18n::t(&language.get(), "analysis.console")}
                        </button>
                    </div>
                    <button
                        class="dock-close"
                        aria-label={move || i18n::t(&language.get(), "analysis.close_panel")}
                        on:click=move |_| dock.set(None)
                    >
                        "×"
                    </button>
                </div>
                {match kind {
                    Dock::Chat => chat(ctx).into_any(),
                    Dock::Console => console(ctx).into_any(),
                }}
            </div>
        })
    }
}

fn chat(ctx: AppState) -> impl IntoView {
    let DockState {
        ai_shapes,
        chat_messages,
        chat_text,
        chat_tools,
        ..
    } = ctx.dock;
    let language = ctx.settings.language;
    let send_chat = crate::handlers::send_chat(ctx);
    view! {
        <div class="dock-body">
            <div class="chat-messages" aria-live="polite">
                {move || {
                    chat_messages
                        .get()
                        .into_iter()
                        .map(|(role, text)| {
                            view! {
                                <div class=format!("chat-msg {role}")>{text}</div>
                            }
                        })
                        .collect_view()
                }}
            </div>
            {move || {
                let tools = chat_tools.get();
                (!tools.is_empty()).then(|| view! {
                    <div class="chat-tools">
                        {tools
                            .into_iter()
                            .map(|tool| view! { <span class="tool-chip">{tool}</span> })
                            .collect_view()}
                    </div>
                })
            }}
            <div class="row-btns">
                <button on:click=move |_| {
                    chat_text.set(i18n::t(&language.get(), "analysis.prompt_analyse").into());
                    send_chat();
                }>{move || i18n::t(&language.get(), "analysis.analyse")}</button>
                <button on:click=move |_| {
                    chat_text.set(i18n::t(&language.get(), "analysis.prompt_plan").into());
                    send_chat();
                }>{move || i18n::t(&language.get(), "analysis.explain")}</button>
                <button on:click=move |_| ai_shapes.set(Vec::new())>{move || i18n::t(&language.get(), "analysis.clear_arrows")}</button>
            </div>
            <div class="chat-input">
                <textarea
                    placeholder=move || i18n::t(&language.get(), "analysis.ask_hint")
                    prop:value=move || chat_text.get()
                    on:input=move |ev| chat_text.set(event_target_value(&ev))
                ></textarea>
                <button on:click=move |_| send_chat()>{move || i18n::t(&language.get(), "analysis.send")}</button>
            </div>
        </div>
    }
}

fn console(ctx: AppState) -> impl IntoView {
    let DockState {
        console_busy,
        console_cmd,
        console_log,
        console_name,
        console_path,
        console_running,
        ..
    } = ctx.dock;
    let SettingsState {
        engines, language, ..
    } = ctx.settings;
    let console_send = crate::handlers::console_send(ctx);
    let console_start = crate::handlers::console_start(ctx);
    let console_stop = crate::handlers::console_stop(ctx);
    view! {
        <div class="dock-body">
            <div class="engine-fields">
                <label>
                    {move || i18n::t(&language.get(), "settings.engine")}
                    <select
                        prop:value=move || console_path.get()
                        on:change=move |ev| console_path.set(event_target_value(&ev))
                    >
                        {move || {
                            engines
                                .get()
                                .into_iter()
                                .map(|engine| {
                                    view! {
                                        <option value=engine.path.clone()>
                                            {format!("{} — {}", engine.name, engine.path)}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                </label>
                <div class="row-btns">
                    <button on:click=console_start disabled=move || console_running.get()>
                        {move || i18n::t(&language.get(), "common.start")}
                    </button>
                    <button on:click=console_stop disabled=move || !console_running.get()>
                        {move || i18n::t(&language.get(), "practice.stop")}
                    </button>
                    <span class="status">
                        {move || {
                            if console_running.get() {
                                console_name.get()
                            } else {
                                i18n::t(&language.get(), "analysis.console_stopped").to_owned()
                            }
                        }}
                    </span>
                </div>
            </div>
            <pre class="console-log">{move || console_log.get().join("\n")}</pre>
            <div class="chat-input">
                <input
                    type="text"
                    placeholder=move || i18n::t(&language.get(), "analysis.uci_hint")
                    prop:value=move || console_cmd.get()
                    on:input=move |ev| console_cmd.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            console_send();
                        }
                    }
                />
                <button on:click=move |_| console_send() disabled=move || console_busy.get()>
                    {move || i18n::t(&language.get(), "analysis.send")}
                </button>
            </div>
        </div>
    }
}
