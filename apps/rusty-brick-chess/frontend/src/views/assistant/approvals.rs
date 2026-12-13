//! The approval queue: writes waiting for a person, and the scopes the open
//! session may take without asking.

use leptos::prelude::*;
use rbc_wire::{ApprovalResolved, AuditEntry, PermissionScope};

use super::Chat;
use crate::ai_api;
use crate::i18n;
use crate::latest::{Latest, spawn_detached};
use crate::views::AssistantState;

/// The approval queue: writes waiting for a person.
#[derive(Clone, Copy)]
pub(super) struct Approvals {
    open: RwSignal<bool>,
    assistant: AssistantState,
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
            assistant,
            message: RwSignal::new(String::new()),
            load_error: RwSignal::new(None),
            revision: RwSignal::new(0),
            grants: RwSignal::new(None),
        };
        let Self {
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

        // Read the queue when the Assistant opens and after requests that can
        // change it, open or not: the closed button shows the count.
        Effect::new(move |_| {
            refresh_approvals.track();
            tasks.spawn(async move {
                let result = assistant.reload_approvals().await;
                approvals_load_error.set(result.err());
            });
        });
        approvals
    }

    /// Read the queue again: a request may have changed it.
    pub(super) fn refresh(self) {
        self.revision.update(|revision| *revision += 1);
    }

    /// A write was applied to a stored board (`None`: to some board).
    pub(super) fn board_written(self, board: Option<String>) {
        crate::handlers::board_written(self.assistant.boards_changed, board);
    }
}

/// Whether an approval's answer applied a write to a board.
fn applied_a_write(resolved: &ApprovalResolved) -> bool {
    resolved
        .result
        .as_ref()
        .is_some_and(|result| result.ok && result.revision.is_some())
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

/// An audit row as a person reads it: who, which tool, and what happened.
fn audit_line(language: &str, entry: &AuditEntry) -> (String, String, String) {
    let detail = |field: &str| entry.detail[field].as_str().unwrap_or_default().to_owned();
    let origin = match (detail("origin").as_str(), entry.actor.as_str()) {
        ("in_app", _) => i18n::t(language, "approvals.origin_in_app").to_string(),
        ("mcp", _) => i18n::t(language, "approvals.origin_mcp").to_string(),
        (_, "person") => i18n::t(language, "approvals.origin_person").to_string(),
        (_, actor) => actor.to_owned(),
    };
    let tool = match detail("tool") {
        tool if tool.is_empty() => detail("label"),
        tool => tool,
    };
    let key = match entry.action.as_str() {
        "approval.created" => Some("approvals.did_created"),
        "approval.approved" => Some("approvals.did_approved"),
        "approval.denied" => Some("approvals.did_denied"),
        "approval.expired" => Some("approvals.did_expired"),
        "provider.add" => Some("approvals.did_provider_add"),
        "provider.delete" => Some("approvals.did_provider_delete"),
        _ => None,
    };
    let what = key.map_or_else(
        || entry.action.clone(),
        |key| i18n::t(language, key).to_string(),
    );
    (origin, tool, what)
}

/// When an audit row was written, in the person's language and time zone.
fn audit_time(language: &str, at: i64) -> String {
    js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64 * 1000.0))
        .to_locale_string(language, &wasm_bindgen::JsValue::UNDEFINED)
        .as_string()
        .unwrap_or_default()
}

/// The recent audit log, read each time it is opened.
fn history(chat: Chat) -> impl IntoView {
    let Chat {
        tasks, language, ..
    } = chat;
    let rows = RwSignal::new(None::<Result<Vec<AuditEntry>, String>>);
    let load = Latest::new();
    view! {
        <details
            class="approval-history"
            on:toggle=move |ev| {
                let opened = event_target::<web_sys::HtmlDetailsElement>(&ev).open();
                if !opened {
                    return;
                }
                let ticket = load.ticket();
                tasks.spawn(async move {
                    let answer = ai_api::audit_log(50).await;
                    if ticket.current() {
                        rows.set(Some(answer));
                    }
                });
            }
        >
            <summary>{move || i18n::t(&language.get(), "approvals.history")}</summary>
            {move || {
                let language = language.get();
                match rows.get() {
                    None => ().into_any(),
                    Some(Err(error)) => view! { <div class="muted">{error}</div> }.into_any(),
                    Some(Ok(list)) if list.is_empty() => view! {
                        <div class="muted">{i18n::t(&language, "approvals.history_empty")}</div>
                    }.into_any(),
                    Some(Ok(list)) => view! {
                        <ul class="audit-log">
                            {list.into_iter().map(|entry| {
                                let (origin, tool, what) = audit_line(&language, &entry);
                                let when = audit_time(&language, entry.at);
                                view! {
                                    <li class="audit-row">
                                        <span class="muted">{when}</span>
                                        " · " {origin} " · "
                                        <span class="tool-chip">{tool}</span>
                                        " · " {what}
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any(),
                }
            }}
        </details>
    }
}

/// The toolbar button that opens the queue, with its count.
pub(super) fn toggle(approvals: Approvals, language: RwSignal<String>) -> impl IntoView {
    let Approvals {
        open: approvals_open,
        assistant,
        message: approvals_msg,
        load_error: approvals_load_error,
        revision: refresh_approvals,
        ..
    } = approvals;
    let approvals = assistant.pending_approvals;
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
                format!("{} ({})", i18n::t(&language.get(), "approvals.title"), approvals.with(Vec::len))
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
        assistant,
        message: approvals_msg,
        load_error: approvals_load_error,
        revision: refresh_approvals,
        grants: in_app_grants,
    } = approvals;
    let board_written = move || approvals.board_written(None);
    let approvals = assistant.pending_approvals;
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
                                                    if applied_a_write(&resolved) {
                                                        board_written();
                                                    }
                                                    let language = language.get_untracked();
                                                    let applied = resolved
                                                        .result
                                                        .map(|result| {
                                                            let key = if result.ok { "approvals.applied" } else { "approvals.refused" };
                                                            i18n::tf(&language, key, &[("summary", result.summary)])
                                                        })
                                                        .unwrap_or_else(|| i18n::t(&language, "approvals.did_approved").to_string());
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
                                    match ai_api::resolve_approval(&id, true).await {
                                        Ok(resolved) if applied_a_write(&resolved) => board_written(),
                                        Ok(_) => {}
                                        Err(_) => failed += 1,
                                    }
                                }
                                refresh_approvals.update(|revision| *revision += 1);
                                if failed > 0 {
                                    msg.set(i18n::tn(
                                        &language.get_untracked(),
                                        failed,
                                        "approvals.unanswered_one",
                                        "approvals.unanswered_many",
                                        &[],
                                    ));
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
                {history(chat)}
            </div>
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_audit_row_names_its_origin_tool_and_what_happened() {
        let entry = |actor: &str, action: &str, detail: serde_json::Value| AuditEntry {
            actor: actor.into(),
            action: action.into(),
            detail,
            ..AuditEntry::default()
        };
        let asked = entry(
            "approval",
            "approval.created",
            serde_json::json!({"tool": "play_move", "origin": "mcp"}),
        );
        assert_eq!(
            audit_line("en", &asked),
            (
                "MCP agent".into(),
                "play_move".into(),
                "asked to run".into()
            )
        );
        let added = entry(
            "person",
            "provider.add",
            serde_json::json!({"label": "OpenAI"}),
        );
        assert_eq!(
            audit_line("es", &added),
            ("Tú".into(), "OpenAI".into(), "proveedor añadido".into())
        );
        let unknown = entry("agent", "rewind", serde_json::Value::Null);
        assert_eq!(
            audit_line("en", &unknown),
            ("agent".into(), String::new(), "rewind".into())
        );
    }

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
