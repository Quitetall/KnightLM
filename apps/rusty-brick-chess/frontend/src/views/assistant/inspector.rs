//! The context inspector: what the newest answer was sent with, the same
//! context rebuilt for the board on screen, and Replay of the stored turn.

use leptos::prelude::*;
use rbc_wire::{AiTurn, AiTurnReplayed, ContextSummary};

use super::{Chat, sha8};
use crate::ai_api;
use crate::i18n;
use crate::latest::Latest;

/// The inspector's state: the request that was compiled, and the result of
/// rebuilding it against today's position.
#[derive(Clone, Copy)]
pub(super) struct Inspector {
    open: RwSignal<bool>,
    /// The context the newest answer was sent with.
    pub(super) sent: RwSignal<Option<ContextSummary>>,
    /// A context stored before whole packets were kept, as JSON.
    legacy: RwSignal<Option<String>>,
    replay: RwSignal<Option<Result<AiTurnReplayed, String>>>,
    /// Pinned shows the exact context that was sent; live rebuilds it for the
    /// position on the board right now, which is how drift becomes visible.
    live: RwSignal<bool>,
    live_context: RwSignal<Option<ContextSummary>>,
    /// The position on the board right now.
    fen: RwSignal<String>,
}

impl Inspector {
    pub(super) fn new(chat: Chat, fen: RwSignal<String>, boards_changed: RwSignal<u64>) -> Self {
        let Chat {
            tasks,
            error,
            selected,
            ..
        } = chat;
        let inspector = Self {
            open: RwSignal::new(false),
            sent: RwSignal::new(None),
            legacy: RwSignal::new(None),
            replay: RwSignal::new(None),
            live: RwSignal::new(false),
            live_context: RwSignal::new(None),
            fen,
        };
        let Self {
            open: inspector_open,
            live: context_live,
            live_context,
            ..
        } = inspector;

        // While the inspector is live, the server builds the context a message
        // sent now would carry, the way a send builds it, so it can be compared
        // with what was actually sent. Only the newest applies.
        let live_load = Latest::new();
        Effect::new(move |_| {
            let ticket = live_load.ticket();
            if !context_live.get() || !inspector_open.get() {
                return;
            }
            boards_changed.track();
            let Some(id) = selected.get() else {
                live_context.set(None);
                return;
            };
            let fen = fen.get();
            tasks.spawn(async move {
                let answer = ai_api::live_context(&id, &fen).await;
                if !ticket.current() {
                    return;
                }
                match answer {
                    Ok(compiled) => live_context.set(Some(compiled)),
                    // The message signal, not the error binding.
                    Err(message) => error.set(message),
                }
            });
        });
        inspector
    }

    /// Forget the conversation's context: its transcript is being read again.
    pub(super) fn forget(self) {
        self.sent.set(None);
        self.legacy.set(None);
        self.replay.set(None);
    }

    /// Show what the newest answer of `turns` with a stored context was sent
    /// with: the whole packet, or the bare data an older build stored.
    pub(super) fn show_stored(self, turns: &[AiTurn]) {
        if let Some(turn) = newest_with_context(turns)
            && let Ok(data) = serde_json::from_str::<serde_json::Value>(&turn.context_json)
        {
            if let Ok(packet) =
                serde_json::from_value::<ContextSummary>(data["_rbc_packet"].clone())
            {
                self.sent.set(Some(packet));
            } else if data.is_object() {
                self.legacy.set(serde_json::to_string_pretty(&data).ok());
            }
        }
    }

    /// Show the context a turn was just sent with.
    pub(super) fn show_sent(self, context: ContextSummary) {
        self.sent.set(Some(context));
        self.replay.set(None);
    }
}

/// The newest answer with a stored context: the one the inspector shows and
/// Replay re-runs.
fn newest_with_context(turns: &[AiTurn]) -> Option<&AiTurn> {
    turns
        .iter()
        .rev()
        .find(|turn| turn.role == "assistant" && !turn.context_sha256.is_empty())
}

/// The Context button, and Replay once there is a stored context to re-run.
pub(super) fn buttons(inspector: Inspector, chat: Chat) -> impl IntoView {
    let Chat {
        tasks,
        language,
        selected,
        turns,
        ..
    } = chat;
    let Inspector {
        open: inspector_open,
        replay,
        fen,
        ..
    } = inspector;
    view! {
        <button on:click=move |_| inspector_open.update(|open| *open = !*open)>
            {move || i18n::t(&language.get(), "assistant.context")}
        </button>
        {move || {
            // Tracked: the button appears once the transcript has
            // loaded a turn with a stored context.
            let seq = turns.with(|turns| newest_with_context(turns).map(|turn| turn.seq));
            let Some(seq) = seq else { return ().into_any() };
            let id = selected.get_untracked();
            view! {
                <button on:click=move |_| {
                    let Some(id) = id.clone() else { return };
                    let replay = replay;
                    let position = fen.get_untracked();
                    tasks.spawn(async move {
                        let answer = ai_api::replay_ai_turn(&id, seq, &position).await;
                        // Shown only under the turn it re-ran: a newer answer,
                        // a reload or another conversation may have come meanwhile.
                        let shown = turns.with_untracked(|turns| {
                            newest_with_context(turns).map(|turn| turn.seq)
                        });
                        if selected.get_untracked().as_deref() == Some(id.as_str())
                            && shown == Some(seq)
                        {
                            replay.set(Some(answer));
                        }
                    });
                }>
                    {move || i18n::t(&language.get(), "assistant.replay")}
                </button>
            }.into_any()
        }}
    }
}

pub(super) fn panel(inspector: Inspector, language: RwSignal<String>) -> impl IntoView {
    let Inspector {
        open: inspector_open,
        sent,
        legacy: legacy_context,
        replay,
        live: context_live,
        live_context,
        ..
    } = inspector;
    view! {
        {move || inspector_open.get().then(|| {
            view! {
                <div class="context-inspector" style="max-height:220px;overflow-y:auto;font-size:.8rem;">
                    <div style="display:flex;gap:.35rem;align-items:center;">
                        <button on:click=move |_| context_live.set(false)>
                            {move || i18n::t(&language.get(), "assistant.sent")}
                        </button>
                        <button on:click=move |_| context_live.set(true)>
                            {move || i18n::t(&language.get(), "assistant.live")}
                        </button>
                        <span class="muted">
                            {move || {
                                if context_live.get() {
                                    i18n::t(&language.get(), "assistant.live_hint").to_string()
                                } else {
                                    i18n::t(&language.get(), "assistant.sent_hint").to_string()
                                }
                            }}
                        </span>
                    </div>
                    {move || {
                        // Drift is only meaningful with both sides known.
                        let sent = sent
                            .get()
                            .map(|context| context.sha256)
                            .filter(|sha| !sha.is_empty());
                        let live = live_context
                            .get()
                            .map(|context| context.sha256)
                            .filter(|sha| !sha.is_empty());
                        match (sent, live) {
                            (Some(sent), Some(live)) if sent != live => Some(view! {
                                <div class="context-drift">
                                    {move || i18n::t(&language.get(), "assistant.board_changed")}
                                </div>
                            }),
                            _ => None,
                        }
                    }}
                    {move || {
                        let context = if context_live.get() {
                            live_context.get()
                        } else {
                            sent.get()
                        };
                        context.map(|context| {
                        let sha = sha8(&context.sha256);
                        let tokens = context.tokens;
                        let canonical = context
                            .sections
                            .iter()
                            .map(|section| format!("[{}]\n{}", section.id, section.content))
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        view! {
                            <div class="muted">{i18n::tf(
                                &language.get(),
                                "assistant.context_summary",
                                &[
                                    ("sha", sha),
                                    ("tokens", tokens.to_string()),
                                    ("sections", context.sections.len().to_string()),
                                ],
                            )}</div>
                            <div class="context-sections">
                                {context.sections.iter().map(|section| {
                                    let id = section.id.clone();
                                    let chars = section.content.chars().count();
                                    let truncated = section.truncated;
                                    let required = section.required;
                                    let included = section.included;
                                    view! {
                                        <div class=if included { "context-section" } else { "context-section skipped" }>
                                            <span class="tool-chip">{id}</span>
                                            <span class="muted">
                                                {i18n::tf(
                                                    &language.get_untracked(),
                                                    if truncated { "assistant.section_truncated" } else { "assistant.section_chars" },
                                                    &[("chars", chars.to_string())],
                                                )}
                                            </span>
                                            {required.then(|| view! { <span class="muted">{i18n::t(&language.get_untracked(), "assistant.section_required")}</span> })}
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                            <details>
                                <summary>{move || i18n::t(&language.get(), "assistant.canonical")}</summary>
                                <pre style="white-space:pre-wrap;">{canonical}</pre>
                            </details>
                        }.into_any()
                        }).unwrap_or_else(|| {
                            if let Some(data) = legacy_context.get() {
                                view! {
                                    <div class="muted">{move || i18n::t(&language.get(), "assistant.legacy_context")}</div>
                                    <pre style="white-space:pre-wrap;">{data}</pre>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="muted">{move || i18n::t(&language.get(), "assistant.no_context")}</div>
                                }.into_any()
                            }
                        })
                    }}
                    {move || replay.get().map(|answer| match answer {
                        // The server's own words: explain() would call a
                        // context that failed to compile "too large".
                        Err(failure) => view! {
                            <div class="muted" role="alert">
                                {move || i18n::t(&language.get(), "assistant.replay_failed")}": "{failure}
                            </div>
                        }.into_any(),
                        Ok(replayed) => {
                            if replayed.diff.identical {
                                view! { <div class="muted">{move || i18n::t(&language.get(), "assistant.replay_identical")}</div> }.into_any()
                            } else {
                                // As a Value, whose keys print sorted.
                                let changed = serde_json::to_value(&replayed.diff).unwrap_or_default();
                                view! {
                                    <div class="muted">{move || i18n::t(&language.get(), "assistant.replay_differs")}</div>
                                    <pre style="white-space:pre-wrap;">{changed.to_string()}</pre>
                                }.into_any()
                            }
                        }
                    })}
                </div>
            }
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(seq: i64, role: &str, context_sha256: &str) -> AiTurn {
        AiTurn {
            seq,
            role: role.to_owned(),
            context_sha256: context_sha256.to_owned(),
            ..Default::default()
        }
    }

    /// A replay answer is shown only while the turn it re-ran is still the
    /// newest with a context: a turn that streams in while the model re-runs
    /// takes the inspector, and the late answer must not land under it.
    #[test]
    fn a_replay_belongs_to_the_newest_answer_with_a_context() {
        let seq = |turns: &[AiTurn]| newest_with_context(turns).map(|turn| turn.seq);
        let mut turns = vec![turn(4, "user", ""), turn(5, "assistant", "aa")];
        assert_eq!(seq(&turns), Some(5));
        turns.push(turn(6, "user", ""));
        assert_eq!(seq(&turns), Some(5), "the question alone changes nothing");
        turns.push(turn(7, "assistant", "bb"));
        assert_eq!(seq(&turns), Some(7), "a replay of 5 no longer applies");
        turns.push(turn(8, "assistant", ""));
        assert_eq!(
            seq(&turns),
            Some(7),
            "an answer without a context is not replayed"
        );
        assert_eq!(seq(&[]), None, "nothing while the transcript reloads");
    }
}
