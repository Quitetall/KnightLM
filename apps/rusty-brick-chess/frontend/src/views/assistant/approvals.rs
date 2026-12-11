//! The approval queue: writes waiting for a person, and the scopes the open
//! session may take without asking.

use leptos::prelude::*;
use rbc_wire::{ApprovalRequest, PermissionScope};

use super::Chat;
use crate::ai_api;
use crate::i18n;
use crate::latest::{Latest, spawn_detached};
use crate::views::AssistantState;

/// The approval queue: writes waiting for a person.
#[derive(Clone, Copy)]
pub(super) struct Approvals {
    open: RwSignal<bool>,
    pending: RwSignal<Vec<ApprovalRequest>>,
    message: RwSignal<String>,
    load_error: RwSignal<Option<String>>,
    /// Bumped after requests that can change the pending queue.
    revision: RwSignal<u64>,
    /// Scopes this session may take without asking, with the session they were
    /// read for; None until read.
    grants: RwSignal<Option<(String, Vec<PermissionScope>)>>,
}

impl Approvals {
    pub(super) fn new(chat: Chat, assistant: AssistantState) -> Self {
        let Chat {
            tasks, selected, ..
        } = chat;
        let AssistantState {
            // Set here; the board strip reads them to mark the target.
            ai_session_id,
            ai_target_board,
            ..
        } = assistant;
        let approvals = Self {
            open: RwSignal::new(false),
            pending: RwSignal::new(Vec::new()),
            message: RwSignal::new(String::new()),
            load_error: RwSignal::new(None),
            revision: RwSignal::new(0),
            grants: RwSignal::new(None),
        };
        let Self {
            open: approvals_open,
            pending,
            load_error: approvals_load_error,
            revision: refresh_approvals,
            grants: in_app_grants,
            ..
        } = approvals;

        // Publish the session and its target so the board strip can mark the board
        // the assistant is writing to, even when it is not the one on screen, and
        // read its auto-approve scopes: one read serves both. A switch clears both
        // first, so one session's target or grants are never shown (or written
        // back) for another; only the read for the newest selection applies.
        let session_load = Latest::new();
        Effect::new(move |_| {
            let id = selected.get();
            let ticket = session_load.ticket();
            ai_session_id.set(id.clone());
            ai_target_board.set(None);
            in_app_grants.set(None);
            let Some(id) = id else {
                return;
            };
            tasks.spawn(async move {
                if let Ok(session) = ai_api::get_ai_session(&id).await
                    && ticket.current()
                {
                    ai_target_board.set(session.target_board_id);
                    in_app_grants.set(Some((id, granted(&session.permissions_json))));
                }
            });
        });

        // Load on open and after requests that can change the pending queue.
        Effect::new(move |_| {
            let revision = refresh_approvals.get();
            if !approvals_open.get_untracked() {
                return;
            }
            tasks.spawn(async move {
                let result = ai_api::list_approvals().await;
                if refresh_approvals.try_get_untracked() != Some(revision) {
                    return;
                }
                match result {
                    Ok(list) => {
                        pending.set(list);
                        approvals_load_error.set(None);
                    }
                    Err(error) => approvals_load_error.set(Some(error)),
                }
            });
        });
        approvals
    }

    /// Read the queue again, if it is open: a request may have changed it.
    pub(super) fn refresh(self) {
        self.revision.update(|revision| *revision += 1);
    }
}

/// The scopes a session's stored permissions grant calls from the app. A scope
/// this build does not know is left out.
fn granted(permissions_json: &str) -> Vec<PermissionScope> {
    let profile: serde_json::Value = serde_json::from_str(permissions_json).unwrap_or_default();
    profile["in_app"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|scope| scope.as_str().and_then(PermissionScope::parse))
        .collect()
}

/// The toolbar button that opens the queue, with its count.
pub(super) fn toggle(approvals: Approvals, language: RwSignal<String>) -> impl IntoView {
    let Approvals {
        open: approvals_open,
        pending: approvals,
        message: approvals_msg,
        load_error: approvals_load_error,
        revision: refresh_approvals,
        ..
    } = approvals;
    view! {
        <button
            aria-expanded=move || if approvals_open.get() { "true" } else { "false" }
            on:click=move |_| {
                approvals_open.update(|open| *open = !*open);
                if approvals_open.get_untracked() {
                    approvals_msg.set(String::new());
                    approvals_load_error.set(None);
                }
                refresh_approvals.update(|revision| *revision += 1);
            }
        >
            {move || {
                // The count is only known once the queue has been
                // read; the label stays useful before that.
                format!("{} ({})", i18n::t(&language.get(), "approvals.title"), approvals.get().len())
            }}
        </button>
    }
}

pub(super) fn queue(approvals: Approvals, chat: Chat) -> impl IntoView {
    let Chat {
        language, selected, ..
    } = chat;
    let Approvals {
        open: approvals_open,
        pending: approvals,
        message: approvals_msg,
        load_error: approvals_load_error,
        revision: refresh_approvals,
        grants: in_app_grants,
    } = approvals;
    view! {
        {move || approvals_open.get().then(|| view! {
            <div class="approval-queue" style="max-height:200px;overflow-y:auto;font-size:.8rem;">
                {move || {
                    let list = approvals.get();
                    if list.is_empty() {
                        return view! {
                            <div class="muted">{move || i18n::t(&language.get(), "approvals.empty")}</div>
                        }.into_any();
                    }
                    list.into_iter().map(|approval| {
                        let id_approve = approval.id.clone();
                        let id_deny = approval.id.clone();
                        let tool = approval.tool.clone();
                        let summary = approval.changeset_summary.clone();
                        let notes = approval
                            .changeset
                            .as_ref()
                            .and_then(|changeset| changeset.get("notes"))
                            .and_then(|notes| notes.as_array())
                            .map(|notes| {
                                notes
                                    .iter()
                                    .filter_map(|note| note.as_str().map(str::to_string))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let approve = approvals;
                        let deny = approvals;
                        let msg = approvals_msg;
                        view! {
                            <div class="approval-row">
                                <div class="tool-chip">{tool}</div>
                                <div>{summary}</div>
                                {(!notes.is_empty()).then(|| view! {
                                    <div class="muted">{notes.join(" · ")}</div>
                                })}
                                <div style="display:flex;gap:.3rem;">
                                    <button on:click=move |_| {
                                        let id = id_approve.clone();
                                        let msg = msg;
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            match ai_api::resolve_approval(&id, true).await {
                                                Ok(resolved) => {
                                                    approve.update(|list| list.retain(|a| a.id != id));
                                                    refresh_approvals.update(|revision| *revision += 1);
                                                    let applied = resolved
                                                        .result
                                                        .map(|result| {
                                                            let summary = result.summary;
                                                            if result.ok { format!("applied · {summary}") } else { format!("refused · {summary}") }
                                                        })
                                                        .unwrap_or_else(|| "approved".to_string());
                                                    msg.set(applied);
                                                }
                                                Err(error) => msg.set(error),
                                            }
                                        });
                                    }>
                                        {move || i18n::t(&language.get(), "approvals.approve")}
                                    </button>
                                    <button on:click=move |_| {
                                        let id = id_deny.clone();
                                        // Outlives the view: a write is finished even if the view closes.
                                        spawn_detached(async move {
                                            match ai_api::resolve_approval(&id, false).await {
                                                Ok(_) => {
                                                    deny.update(|list| list.retain(|a| a.id != id));
                                                    refresh_approvals.update(|revision| *revision += 1);
                                                }
                                                Err(error) => msg.set(error),
                                            }
                                        });
                                    }>
                                        {move || i18n::t(&language.get(), "approvals.deny")}
                                    </button>
                                </div>
                            </div>
                        }
                    }).collect_view().into_any()
                }}
                {move || {
                    let list = approvals.get();
                    (!list.is_empty()).then(|| view! {
                        <button on:click=move |_| {
                            let ids: Vec<String> = approvals.get_untracked().iter().map(|a| a.id.clone()).collect();
                            let msg = approvals_msg;
                            // Outlives the view: a write is finished even if the view closes.
                            spawn_detached(async move {
                                let mut failed = 0;
                                for id in ids {
                                    if ai_api::resolve_approval(&id, true).await.is_err() {
                                        failed += 1;
                                    }
                                }
                                refresh_approvals.update(|revision| *revision += 1);
                                if failed > 0 {
                                    msg.set(format!("{failed} approval(s) could not be answered"));
                                }
                            });
                        }>
                            {move || i18n::t(&language.get(), "approvals.approve_all")}
                        </button>
                    })
                }}
                <div class="auto-approve" style="display:flex;gap:.5rem;align-items:center;flex-wrap:wrap;">
                    <span class="muted">
                        {move || i18n::t(&language.get(), "approvals.auto")}
                    </span>
                    {[
                        PermissionScope::BoardWrite,
                        PermissionScope::StudyContent,
                        PermissionScope::Destructive,
                    ]
                        .into_iter()
                        .map(|scope| {
                            view! {
                                <label class="muted" style="display:flex;gap:.25rem;align-items:center;">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || in_app_grants.with(|grants| {
                                            grants.as_ref().is_some_and(|(_, scopes)| scopes.contains(&scope))
                                        })
                                        prop:disabled=move || in_app_grants.with(Option::is_none)
                                        on:change=move |event| {
                                            let granted = event_target_checked(&event);
                                            // The grants of the session on screen, or none to write.
                                            let Some((id, mut scopes)) = in_app_grants.get_untracked() else { return };
                                            if selected.get_untracked().as_deref() != Some(id.as_str()) {
                                                return;
                                            }
                                            scopes.retain(|held| *held != scope);
                                            if granted {
                                                scopes.push(scope);
                                            }
                                            in_app_grants.set(Some((id.clone(), scopes.clone())));
                                            let msg = approvals_msg;
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                if let Err(error) = ai_api::set_ai_permissions(&id, &scopes).await {
                                                    msg.set(error);
                                                }
                                            });
                                        }
                                    />
                                    {scope.as_str()}
                                </label>
                            }
                        })
                        .collect_view()}
                </div>
                <div class="muted" role="status">
                    {move || approvals_load_error.get().unwrap_or_else(|| approvals_msg.get())}
                </div>
            </div>
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_read_from_the_in_app_list_and_unknown_scopes_are_left_out() {
        use PermissionScope::{BoardWrite, Destructive};
        let stored =
            r#"{"in_app":["destructive","everything","board-write"],"mcp":["study-content"]}"#;
        assert_eq!(granted(stored), [Destructive, BoardWrite]);
        assert!(granted("{}").is_empty());
        assert!(granted("not json").is_empty());
    }
}
