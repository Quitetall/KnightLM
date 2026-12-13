//! The conversation on screen: its stored turns, the one streaming in, what
//! went wrong, and what the newest answer was sent with.

use leptos::prelude::*;

use super::inspector::Inspector;
use super::turn::Turn;
use super::{Chat, sha8};
use crate::ai_api;
use crate::i18n;
use crate::latest::Latest;

/// One tool call as a card: what ran, and what it answered.
#[derive(Clone, Debug)]
struct ToolCard {
    tool: String,
    ok: bool,
    code: String,
    summary: String,
}

/// Read a turn's tool results for the transcript cards.
fn tool_cards(json: &str) -> Vec<ToolCard> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(ToolCard {
                        tool: item.get("tool")?.as_str()?.to_string(),
                        ok: item.get("ok").and_then(|ok| ok.as_bool()).unwrap_or(false),
                        code: item
                            .get("code")
                            .and_then(|code| code.as_str())
                            .unwrap_or("")
                            .to_string(),
                        summary: item
                            .get("summary")
                            .and_then(|summary| summary.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Turn a raw failure into something a person can act on.
///
/// The two failures worth naming are the ones with a specific remedy: a prompt
/// past the model's window, and a tool that refused because the board is locked.
/// Everything else is passed through as the server said it.
fn explain(language: &str, raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("context") || lower.contains("too long") || lower.contains("maximum") {
        return i18n::t(language, "assistant.context_too_large").to_string();
    }
    if lower.contains("locked") || lower.contains("published") {
        return i18n::t(language, "assistant.locked_board").to_string();
    }
    raw.to_string()
}

/// Extract the human-readable message from a stored `error_json` blob.
fn error_text(json: &str) -> Option<String> {
    if json.trim().is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    value
        .get("message")
        .and_then(|m| m.as_str())
        .map(str::to_owned)
        .or_else(|| Some(json.to_owned()))
}

/// Tool names from a turn's `tool_calls_json` array. Accepts the plain string
/// form the server stores today and the `{function:{name}}` form as a fallback.
fn tool_names(json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .or_else(|| {
                            item.get("function")
                                .and_then(|f| f.get("name"))
                                .and_then(|n| n.as_str())
                                .map(str::to_owned)
                        })
                        .or_else(|| item.get("name").and_then(|n| n.as_str()).map(str::to_owned))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn transcript(chat: Chat, turn: Turn, inspector: Inspector) -> impl IntoView {
    let Chat {
        tasks,
        language,
        selected,
        turns,
        error,
        ..
    } = chat;
    let Turn {
        text: live_text,
        reasoning: live_reasoning,
        tools: live_tools,
        steers,
        finished: refresh,
        ..
    } = turn;
    let sent = inspector.sent;
    let sending_here = move || chat.sending_here();
    let show_reasoning = RwSignal::new(false);
    let messages = NodeRef::<leptos::html::Div>::new();

    // Keep the newest message in view as the transcript grows.
    Effect::new(move |_| {
        let _ = turns.get();
        let _ = error.get();
        if let Some(element) = messages.get() {
            element.set_scroll_top(element.scroll_height());
        }
    });

    // Reload the transcript whenever the selected session changes, or when a
    // streamed turn tells us it has finished. Only the newest load applies.
    let transcript_load = Latest::new();
    Effect::new(move |_| {
        let _ = refresh.get();
        let ticket = transcript_load.ticket();
        let Some(id) = selected.get() else {
            turns.set(Vec::new());
            return;
        };
        turns.set(Vec::new());
        error.set(String::new());
        inspector.forget();
        tasks.spawn(async move {
            let answer = ai_api::list_ai_turns(&id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                // Ignore a late response for a session the user already left.
                Ok(list) if selected.get_untracked().as_deref() == Some(id.as_str()) => {
                    inspector.show_stored(&list);
                    turns.set(list)
                }
                Ok(_) => {}
                Err(e) => error.set(e),
            }
        });
    });

    view! {
        <div class="chat-messages" aria-live="polite" style="min-height:0;" node_ref=messages>
            {move || {
                turns
                    .get()
                    .into_iter()
                    .map(|turn| {
                        let class = if turn.role == "user" {
                            "chat-msg user"
                        } else {
                            "chat-msg assistant"
                        };
                        let tools = tool_names(&turn.tool_calls_json);
                        let cards = tool_cards(&turn.tool_results_json);
                        let failure = turn
                            .error_json
                            .as_deref()
                            .and_then(error_text);
                        let context = (!turn.context_sha256.is_empty()).then(|| {
                            format!("ctx {}", sha8(&turn.context_sha256))
                        });
                        let reasoning = turn
                            .reasoning
                            .clone()
                            .filter(|text| !text.trim().is_empty());
                        view! {
                            <div class=class>
                                {reasoning.map(|text| view! {
                                    <details class="chat-reasoning">
                                        <summary>
                                            {move || i18n::t(&language.get(), "assistant.reasoning")}
                                        </summary>
                                        <div class="muted">{text}</div>
                                    </details>
                                })}
                                <div>{turn.content.clone()}</div>
                                {(!cards.is_empty()).then(|| view! {
                                    <div class="chat-tools">
                                        {cards
                                            .into_iter()
                                            .map(|card| {
                                                let class = if card.ok {
                                                    "tool-card"
                                                } else {
                                                    "tool-card failed"
                                                };
                                                view! {
                                                    <div class=class>
                                                        <span class="tool-chip">
                                                            {format!("{} · {}", card.tool, card.code)}
                                                        </span>
                                                        <span class="muted">{card.summary}</span>
                                                    </div>
                                                }
                                            })
                                            .collect_view()}
                                    </div>
                                })}
                                {(!tools.is_empty()).then(|| view! {
                                    <div class="chat-tools">
                                        {tools
                                            .into_iter()
                                            .map(|tool| view! {
                                                <span class="tool-chip">{i18n::tf(&language.get_untracked(), "assistant.tool_called", &[("tool", tool)])}</span>
                                            })
                                            .collect_view()}
                                    </div>
                                })}
                                {context.map(|label| view! { <div class="muted">{label}</div> })}
                                {(turn.tokens_out > 0).then(|| view! {
                                    <div class="muted">
                                        {i18n::tf(
                                            &language.get_untracked(),
                                            "assistant.tokens_in_out",
                                            &[
                                                ("in", turn.tokens_in.to_string()),
                                                ("out", turn.tokens_out.to_string()),
                                            ],
                                        )}
                                    </div>
                                })}
                                {failure.map(|message| view! {
                                    <div class="chat-msg error">{message}</div>
                                })}
                            </div>
                        }
                    })
                    .collect_view()
            }}
            {move || {
                let text = live_text.get();
                let reasoning = live_reasoning.get();
                let tools = live_tools.get();
                (sending_here() && (!text.is_empty() || !tools.is_empty())).then(|| view! {
                    <div class="chat-msg assistant streaming">
                        {(!reasoning.is_empty()).then(|| view! {
                            <details class="chat-reasoning" open=show_reasoning.get()>
                                <summary>
                                    {move || i18n::t(&language.get(), "assistant.reasoning")}
                                </summary>
                                <div class="muted">{reasoning.clone()}</div>
                            </details>
                        })}
                        <div>{text.clone()}</div>
                        {(!tools.is_empty()).then(|| view! {
                            <div class="chat-tools">
                                {tools
                                    .into_iter()
                                    .map(|tool| view! {
                                        <span class="tool-chip">{i18n::tf(&language.get_untracked(), "assistant.tool_called", &[("tool", tool)])}</span>
                                    })
                                    .collect_view()}
                            </div>
                        })}
                    </div>
                })
            }}
            {move || {
                sending_here().then(|| {
                    steers
                        .get()
                        .into_iter()
                        .map(|(text, read)| view! {
                            <div class="chat-msg user steer">
                                <div>{text}</div>
                                <div class="muted steer-state">
                                    {move || i18n::t(
                                        &language.get(),
                                        if read { "assistant.steer_read" } else { "assistant.steer_queued" },
                                    )}
                                </div>
                            </div>
                        })
                        .collect_view()
                })
            }}
            {move || {
                (turns.get().is_empty() && error.get().is_empty() && !sending_here())
                    .then(|| view! {
                        <div class="muted">
                            {i18n::t(&language.get(), "assistant.no_turns")}
                        </div>
                    })
            }}
            {move || {
                sending_here().then(|| view! {
                    <div class="muted" role="status" aria-live="polite">
                        {i18n::t(&language.get(), "assistant.sending")}
                    </div>
                })
            }}
        </div>
        {move || {
            let message = error.get();
            (!message.is_empty()).then(|| {
                let shown = explain(&language.get_untracked(), &message);
                view! {
                    <div class="chat-msg error" role="alert" aria-live="assertive">{shown}</div>
                }
            })
        }}
        <div class="muted">
            {move || {
                sent.with(|sent| {
                    sent.as_ref().map(|context| {
                        i18n::tf(
                            &language.get(),
                            "assistant.context_sent",
                            &[("sha", sha8(&context.sha256)), ("tokens", context.tokens.to_string())],
                        )
                    })
                })
                .unwrap_or_else(|| i18n::t(&language.get(), "assistant.no_context").to_string())
            }}
        </div>
        <label class="muted" style="display:flex;gap:.35rem;align-items:center;font-size:.8rem;">
            <input
                type="checkbox"
                prop:checked=move || show_reasoning.get()
                on:change=move |ev| show_reasoning.set(event_target_checked(&ev))
            />
            {move || i18n::t(&language.get(), "assistant.expand_reasoning")}
        </label>
    }
}
