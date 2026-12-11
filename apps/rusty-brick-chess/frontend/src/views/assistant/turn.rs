//! The turn running in the page: the message going out, its event stream
//! while the model answers, and where the stored answer lands.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::Chat;
use super::approvals::Approvals;
use super::inspector::Inspector;
use crate::ai_api;
use crate::latest::spawn_detached;

/// The turn being streamed right now: its text, its reasoning and the tools it
/// has called so far, and what its answer updates when it is stored.
#[derive(Clone, Copy)]
pub(super) struct Turn {
    chat: Chat,
    inspector: Inspector,
    approvals: Approvals,
    pub(super) text: RwSignal<String>,
    pub(super) reasoning: RwSignal<String>,
    pub(super) tools: RwSignal<Vec<String>>,
    /// Bumped when a streamed turn finishes, to reload the stored transcript.
    pub(super) finished: RwSignal<u32>,
    source: StoredValue<Option<web_sys::EventSource>>,
}

impl Turn {
    pub(super) fn new(chat: Chat, inspector: Inspector, approvals: Approvals) -> Self {
        let source = StoredValue::new(None::<web_sys::EventSource>);
        // Leaving the panel closes a turn's event stream with it.
        on_cleanup(move || {
            let _ = source.try_with_value(|held| {
                if let Some(stream) = held {
                    stream.close();
                }
            });
        });
        Self {
            chat,
            inspector,
            approvals,
            text: RwSignal::new(String::new()),
            reasoning: RwSignal::new(String::new()),
            tools: RwSignal::new(Vec::new()),
            finished: RwSignal::new(0),
            source,
        }
    }

    /// Send `message` to session `id`, about `fen`; without a `model`, the
    /// session's own answers.
    pub(super) fn send(
        self,
        id: String,
        message: String,
        fen: Option<String>,
        temperature: f32,
        model: Option<String>,
    ) {
        let Self {
            chat,
            inspector,
            approvals,
            text: live_text,
            reasoning: live_reasoning,
            tools: live_tools,
            finished: refresh,
            source,
        } = self;
        let Chat {
            alive,
            selected,
            turns,
            in_flight,
            error,
            ..
        } = chat;
        error.set(String::new());
        in_flight.set(Some(id.clone()));
        live_text.set(String::new());
        live_reasoning.set(String::new());
        live_tools.set(Vec::new());

        // Watch the session's event stream while the turn runs. The server
        // picks where the stream starts, and it may replay turns the
        // transcript already shows (one still running, one that never
        // finished); only a turn above the highest stored sequence is live, so
        // history is never rendered twice.
        let known_seq = turns
            .get_untracked()
            .iter()
            .map(|turn| turn.seq as u64)
            .max()
            .unwrap_or(0);
        let mut live = false;
        let stream_session = id.clone();
        if let Ok(stream) = web_sys::EventSource::new(&ai_api::stream_url(&id)) {
            let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
                move |event: web_sys::MessageEvent| {
                    let Some(data) = event.data().as_string() else {
                        return;
                    };
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(&data) else {
                        return;
                    };
                    match value.get("type").and_then(|kind| kind.as_str()) {
                        Some("turn_started") => {
                            let seq = value.get("seq").and_then(|seq| seq.as_u64()).unwrap_or(0);
                            live = seq > known_seq;
                            if live {
                                live_text.set(String::new());
                                live_reasoning.set(String::new());
                                live_tools.set(Vec::new());
                            }
                        }
                        Some("content_delta") if live => {
                            if let Some(text) = value.get("text").and_then(|t| t.as_str()) {
                                live_text.update(|current| current.push_str(text));
                            }
                        }
                        Some("reasoning_delta") if live => {
                            if let Some(text) = value.get("text").and_then(|t| t.as_str()) {
                                live_reasoning.update(|current| current.push_str(text));
                            }
                        }
                        Some("tool_call") if live => {
                            if let Some(name) = value.get("name").and_then(|n| n.as_str()) {
                                live_tools.update(|list| list.push(name.to_string()));
                            }
                        }
                        Some("turn_done") if live => {
                            live = false;
                            source.with_value(|held| {
                                if let Some(stream) = held {
                                    stream.close();
                                }
                            });
                            // Reload only the transcript of this turn's session,
                            // not one opened meanwhile.
                            if selected.try_with_untracked(|open| {
                                open.as_deref() == Some(stream_session.as_str())
                            }) == Some(true)
                            {
                                refresh.update(|count| *count += 1);
                            }
                        }
                        _ => {}
                    }
                },
            );
            // The server names its events (`event: ai`), and a named event does
            // not reach `onmessage` — only a listener for that name does.
            let _ =
                stream.add_event_listener_with_callback("ai", on_message.as_ref().unchecked_ref());
            // The listener lives as long as the page; the stream is closed when
            // the turn finishes or the view closes. While another session is
            // shown, its events are kept but not rendered.
            on_message.forget();
            source.set_value(Some(stream));
        }

        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let result = ai_api::send_ai_message(
                &id,
                &message,
                fen.as_deref(),
                Some(temperature),
                model.as_deref(),
            )
            .await;
            if !alive.current() {
                return;
            }
            in_flight.set(None);
            // The turn may have queued a write while the panel stayed open.
            approvals.refresh();
            source.with_value(|held| {
                if let Some(stream) = held {
                    stream.close();
                }
            });
            live_text.set(String::new());
            live_reasoning.set(String::new());
            live_tools.set(Vec::new());
            if selected.get_untracked().as_deref() != Some(id.as_str()) {
                return;
            }
            match result {
                Ok(response) => {
                    turns.update(|list| {
                        list.extend([response.user_turn, response.assistant_turn]);
                    });
                    if let Some(context) = response.context {
                        inspector.show_sent(context);
                    }
                    if let Some(message) = response.error {
                        error.set(message);
                    }
                }
                Err(e) => error.set(e),
            }
        });
    }
}
