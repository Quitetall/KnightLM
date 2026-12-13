//! The turn running in the page: the message going out, its event stream
//! while the model answers, and where the stored answer lands.

use leptos::prelude::*;
use rbc_wire::{AiEvent, AiEventPayload, SendAiTurn};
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
    /// Messages sent while the turn runs, and whether the model has read each.
    pub(super) steers: RwSignal<Vec<(String, bool)>>,
    /// Bumped when a streamed turn finishes, to reload the stored transcript.
    pub(super) finished: RwSignal<u32>,
    /// The composer's draft, which outlives this view.
    draft: RwSignal<String>,
    source: StoredValue<Option<web_sys::EventSource>>,
}

impl Turn {
    pub(super) fn new(
        chat: Chat,
        inspector: Inspector,
        approvals: Approvals,
        draft: RwSignal<String>,
    ) -> Self {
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
            steers: RwSignal::new(Vec::new()),
            finished: RwSignal::new(0),
            draft,
            source,
        }
    }

    /// Send `body` to session `id`.
    pub(super) fn send(self, id: String, body: SendAiTurn) {
        let this = self;
        let Self {
            chat,
            inspector,
            approvals,
            text: live_text,
            reasoning: live_reasoning,
            tools: live_tools,
            steers,
            finished: refresh,
            draft,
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
        steers.set(Vec::new());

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
                    let Ok(event) = serde_json::from_str::<AiEvent>(&data) else {
                        return;
                    };
                    match event.payload {
                        AiEventPayload::TurnStarted { seq, .. } => {
                            live = seq > known_seq;
                            if live {
                                live_text.set(String::new());
                                live_reasoning.set(String::new());
                                live_tools.set(Vec::new());
                            }
                        }
                        AiEventPayload::ContentDelta { text } if live => {
                            live_text.update(|current| current.push_str(&text));
                        }
                        AiEventPayload::ReasoningDelta { text } if live => {
                            live_reasoning.update(|current| current.push_str(&text));
                        }
                        AiEventPayload::ToolCall { name, .. } if live => {
                            live_tools.update(|list| list.push(name));
                        }
                        AiEventPayload::Steered { text } if live => steers.update(|list| {
                            if let Some(steer) = list
                                .iter_mut()
                                .find(|(queued, read)| !read && *queued == text)
                            {
                                steer.1 = true;
                            }
                        }),
                        // Shown as it happens, not when the turn ends.
                        AiEventPayload::BoardAction { board_id, .. } if live => {
                            approvals.board_written(Some(board_id))
                        }
                        AiEventPayload::ApprovalRequired { .. } if live => approvals.refresh(),
                        AiEventPayload::TurnDone { .. } if live => {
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
            let result = ai_api::send_turn(&id, &body).await;
            let (unread, unsent) = result
                .as_ref()
                .map(|response| (response.unread.join("\n\n"), response.unsent.join("\n\n")))
                .unwrap_or_default();
            // A stopped or failed turn hands back what it never read: the
            // person decides whether to ask it again.
            give_back(draft, &unsent);
            // Boards outlive this view, and a stream that dropped missed the write.
            if let Ok(response) = &result
                && wrote_a_board(&response.assistant_turn.tool_results_json)
            {
                approvals.board_written(None);
            }
            if !alive.current() {
                // Nothing is left to send it on; it waits in the draft.
                give_back(draft, &unread);
                return;
            }
            in_flight.set(None);
            // The turn may have queued a write while the panel stayed open.
            approvals.refresh();
            // What it spent counts toward the conversation's ceiling.
            if let Ok(session) = ai_api::get_ai_session(&id).await
                && alive.current()
            {
                chat.update_session(session);
            }
            source.with_value(|held| {
                if let Some(stream) = held {
                    stream.close();
                }
            });
            live_text.set(String::new());
            live_reasoning.set(String::new());
            live_tools.set(Vec::new());
            steers.set(Vec::new());
            // The person meant the turn to read these; it ended first, so
            // they are its next question, answered the same way.
            if !unread.is_empty() {
                let next = SendAiTurn {
                    message: unread,
                    ..body
                };
                this.send(id.clone(), next);
            }
            if selected.get_untracked().as_deref() != Some(id.as_str()) {
                return;
            }
            match result {
                Ok(response) => {
                    turns.update(|list| {
                        list.push(response.user_turn);
                        list.extend(response.steered);
                        list.push(response.assistant_turn);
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

    /// Show `message`, sent to the running turn, until the turn reads it.
    pub(super) fn queue(self, message: String) {
        self.steers.update(|list| list.push((message, false)));
    }
}

/// Puts `text` back in the draft, after whatever the person has typed since.
fn give_back(draft: RwSignal<String>, text: &str) {
    if !text.is_empty() {
        draft.update(|typed| *typed = with_given_back(typed, text));
    }
}

fn with_given_back(typed: &str, text: &str) -> String {
    if typed.trim().is_empty() {
        text.to_owned()
    } else {
        format!("{}\n\n{text}", typed.trim_end())
    }
}

/// Whether a stored turn's tool results include a write that changed a board.
fn wrote_a_board(tool_results_json: &str) -> bool {
    serde_json::from_str::<Vec<rbc_wire::ToolResult>>(tool_results_json)
        .unwrap_or_default()
        .iter()
        .any(|result| result.ok && result.revision.is_some())
}

#[cfg(test)]
mod tests {
    use super::{with_given_back, wrote_a_board};

    #[test]
    fn a_message_given_back_follows_what_the_person_typed_since() {
        assert_eq!(with_given_back("", "only the Najdorf"), "only the Najdorf");
        assert_eq!(
            with_given_back("  \n", "only the Najdorf"),
            "only the Najdorf"
        );
        assert_eq!(
            with_given_back("and the Dragon?\n", "only the Najdorf"),
            "and the Dragon?\n\nonly the Najdorf"
        );
    }

    #[test]
    fn only_an_applied_write_with_a_revision_counts_as_a_board_change() {
        let result = |ok: bool, revision: &str| {
            format!(
                r#"[{{"call_id":"c","tool":"play_move","ok":{ok},"code":"applied","summary":"","revision":{revision}}}]"#
            )
        };
        assert!(wrote_a_board(&result(true, "3")));
        assert!(!wrote_a_board(&result(true, "null")), "a read");
        assert!(!wrote_a_board(&result(false, "3")), "a refusal");
        assert!(!wrote_a_board("[]"));
        assert!(!wrote_a_board("not json"));
    }
}
