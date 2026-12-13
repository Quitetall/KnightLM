use crate::latest::spawn_detached;
use brick_chess::Shape;
use leptos::prelude::*;
use serde_json::Value;

use crate::ai_api;
use crate::api;
use crate::i18n;
use crate::model::{BoardRef, variant_label};
use crate::views::AppState;
use crate::views::AssistantState;
use crate::views::SettingsState;
use crate::views::ShellState;
use rbc_wire::BoardRevision;

/// Where the assistant's target board lives, for the badge that leads there.
#[derive(Clone, PartialEq)]
struct TargetPlace {
    board_id: String,
    board_title: String,
    /// The server workspace holding it, with its title; None for a board in a
    /// study chapter, which the badge only names.
    workspace: Option<(String, String)>,
}

/// The board strip above the board.
///
/// A workspace can hold several stored boards; this is how a person sees which
/// one is open and switches between them. The chips are also the board list —
/// the strip sits directly above the board, so a second copy in a rail would be
/// a second place to look for the same thing.
///
/// The actions mirror the repository: a new board is created in the workspace's
/// server workspace, a copy gets a new id and keeps its provenance, and a
/// locked board refuses edits until it is unlocked or copied.
pub fn boards_bar(ctx: AppState) -> impl IntoView {
    let copy_active_board = crate::handlers::copy_active_board(ctx);
    let keep_line_as_board = crate::handlers::keep_line_as_board(ctx);
    let move_active_board = crate::handlers::move_active_board(ctx);
    let new_board = crate::handlers::new_board(ctx);
    let open_revision_copy = crate::handlers::open_revision_copy(ctx);
    let open_target_board = crate::handlers::open_target_board(ctx);
    let select_board = crate::handlers::select_board(ctx);
    let toggle_active_board_lock = crate::handlers::toggle_active_board_lock(ctx);
    let ShellState {
        active_ws,
        board_move_target,
        boards_busy,
        boards_msg,
        workspaces,
        ..
    } = ctx.shell;
    let AssistantState {
        ai_session_id,
        ai_target_board,
        boards_changed,
        ..
    } = ctx.assistant;
    let SettingsState { language, .. } = ctx.settings;
    let shapes = ctx.analysis.shapes;
    let tree_ply = ctx.analysis.tree_ply;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);

    let current = move || {
        workspaces
            .get()
            .into_iter()
            .find(|ws| ws.key == active_ws.get())
    };
    let open = Memo::new(move |_| current().and_then(|ws| ws.open_board().cloned()));

    // The open board's shapes at the position on screen, as it stores them.
    Effect::new(move |_| {
        if let Some(board) = open.get() {
            shapes.set(board_shapes(&board, tree_ply.get()));
        }
    });

    // The open board's history, while it is shown: read when opened, and
    // closed when another board opens.
    let history_open = RwSignal::new(false);
    let history = RwSignal::new(None::<Result<Vec<BoardRevision>, String>>);
    let open_id = Memo::new(move |_| open.with(|board| board.as_ref().map(|b| b.id.clone())));
    // Read, not only tracked: a toggle reads `open_id` untracked, and a memo
    // that was only tracked could still hold an earlier board's id (or none),
    // which left the first History press doing nothing. Only a change of
    // board closes the history.
    Effect::new(move |before: Option<Option<String>>| {
        let id = open_id.get();
        if before.is_some_and(|before| before != id) {
            history_open.set(false);
            history.set(None);
        }
        id
    });
    let toggle_history = move || {
        if history_open.get_untracked() {
            history_open.set(false);
            history.set(None);
            return;
        }
        let Some(id) = open_id.get_untracked() else {
            return;
        };
        history_open.set(true);
        spawn_detached(async move {
            let rows = api::board_revisions(&id).await;
            if history_open.get_untracked() && open_id.get_untracked().as_deref() == Some(&id) {
                history.set(Some(rows));
            }
        });
    };

    // The target board may sit in another workspace, or in no open tab.
    let target_place = RwSignal::new(None::<TargetPlace>);
    Effect::new(move |_| {
        boards_changed.track();
        let Some(id) = ai_target_board.get() else {
            target_place.set(None);
            return;
        };
        spawn_detached(async move {
            let Ok(board) = api::get_board(&id).await else {
                return;
            };
            let workspace = if board.parent_kind == "workspace" {
                let open = workspaces.with_untracked(|list| {
                    list.iter()
                        .find(|ws| ws.server_id.as_deref() == Some(board.parent_id.as_str()))
                        .map(|ws| ws.title.clone())
                });
                let title = match open {
                    Some(title) => title,
                    None => api::get_workspace(&board.parent_id)
                        .await
                        .map(|ws| ws.title)
                        .unwrap_or_default(),
                };
                Some((board.parent_id.clone(), title))
            } else {
                None
            };
            if ai_target_board.get_untracked().as_deref() == Some(board.id.as_str()) {
                target_place.set(Some(TargetPlace {
                    board_id: board.id,
                    board_title: board.title,
                    workspace,
                }));
            }
        });
    });

    let chips = move || {
        let Some(ws) = current() else {
            return ().into_any();
        };
        let open = ws.open_board().map(|board| board.id.clone());
        let lang = language.get();
        ws.boards
            .iter()
            .map(|board| {
                let target = ai_target_board.get().as_deref() == Some(board.id.as_str());
                let active = open.as_deref() == Some(board.id.as_str());
                chip(board, active, target, &lang, select_board)
            })
            .collect_view()
            .into_any()
    };

    view! {
        <div class="boards" role="group" aria-label=move || tr("boards.label")>
            <span class="boards-label">{move || tr("boards.label")}</span>
            {chips}
            {move || {
                // The board the assistant is writing to, which may not be the one on screen.
                let place = target_place.get()?;
                if ai_target_board.get().as_deref() != Some(place.board_id.as_str())
                    || open.get().is_some_and(|board| board.id == place.board_id)
                {
                    return None;
                }
                let label = match &place.workspace {
                    Some((_, workspace)) if !workspace.is_empty() => i18n::tf(
                        &language.get(),
                        "boards.target_in",
                        &[("board", place.board_title.clone()), ("workspace", workspace.clone())],
                    ),
                    _ => i18n::tf(
                        &language.get(),
                        "boards.target_named",
                        &[("board", place.board_title.clone())],
                    ),
                };
                let reachable = place.workspace.is_some();
                Some(view! {
                    <button
                        class="board-target-badge"
                        title=move || tr("boards.target_badge")
                        disabled=!reachable
                        on:click=move |_| {
                            // Switching to it is the explicit request; the
                            // badge is only a prompt until then.
                            if let Some((server, title)) = place.workspace.clone() {
                                open_target_board(place.board_id.clone(), server, title);
                            }
                        }
                    >
                        {label}
                    </button>
                })
            }}
            <span class="boards-empty">
                {move || {
                    let empty = current().map(|ws| ws.boards.is_empty()).unwrap_or(true);
                    if empty { tr("boards.empty").to_string() } else { String::new() }
                }}
            </span>
            <button
                class="board-action board-actions-start"
                disabled=move || boards_busy.get() || current().is_none_or(|ws| ws.backend().is_none())
                on:click=move |_| new_board()
            >
                {move || tr("boards.new")}
            </button>
            <button
                class="board-action board-set-target"
                disabled=move || ai_session_id.get().is_none() || boards_busy.get() || open.get().is_none()
                title=move || tr("boards.set_target")
                on:click=move |_| {
                    let Some(session) = ai_session_id.get_untracked() else { return };
                    let Some(board) = open.get_untracked().map(|board| board.id) else {
                        return;
                    };
                    // Outlives the view: a write is finished even if the view closes.
                    spawn_detached(async move {
                        match ai_api::set_ai_target(&session, Some(&board)).await {
                            Ok(_) => {
                                ai_target_board.set(Some(board));
                                boards_msg.set(String::new());
                            }
                            Err(error) => boards_msg.set(error),
                        }
                    });
                }
            >
                {move || tr("boards.set_target")}
            </button>
            <button
                class="board-action"
                disabled=move || boards_busy.get() || open.get().is_none()
                on:click=move |_| copy_active_board()
            >
                {move || tr("boards.copy")}
            </button>
            <button
                class="board-action"
                disabled=move || boards_busy.get() || open.get().is_none()
                on:click=move |_| toggle_active_board_lock()
            >
                {move || {
                    let locked = open.get().is_some_and(|board| board.locked());
                    tr(if locked { "boards.unlock" } else { "boards.lock" })
                }}
            </button>
            <select
                class="board-move-target"
                aria-label=move || tr("boards.move_to")
                on:change=move |event| board_move_target.set(event_target_value(&event))
            >
                <option value="">{move || tr("boards.move_to")}</option>
                {move || {
                    let current = active_ws.get();
                    workspaces
                        .get()
                        .into_iter()
                        .filter(|ws| ws.key != current)
                        .map(|ws| {
                            view! { <option value=ws.key.to_string()>{ws.title.clone()}</option> }
                        })
                        .collect_view()
                }}
            </select>
            <button
                class="board-action"
                disabled=move || boards_busy.get() || board_move_target.get().is_empty() || open.get().is_none()
                on:click=move |_| move_active_board()
            >
                {move || tr("boards.move")}
            </button>
            <button
                class="board-action board-history-toggle"
                aria-expanded=move || history_open.get().to_string()
                disabled=move || open.get().is_none()
                on:click=move |_| toggle_history()
            >
                {move || tr("boards.history")}
            </button>
            // The tab's own line, which no board stores: after a refused write
            // this is the way to keep it, as a board of its own.
            {move || {
                current().is_some_and(|ws| ws.unsaved_line() && ws.backend().is_some()).then(|| view! {
                    <button
                        class="board-action board-keep-line"
                        disabled=move || boards_busy.get()
                        on:click=move |_| keep_line_as_board()
                    >
                        {move || tr("boards.keep_line")}
                    </button>
                })
            }}
            <span class="boards-msg" role="status" aria-live="polite">{move || boards_msg.get()}</span>
        </div>
        {move || {
            if !history_open.get() {
                return None;
            }
            let rows = history.get()?;
            let lang = language.get();
            let list = match rows {
                Err(error) => view! { <p class="muted">{error}</p> }.into_any(),
                Ok(rows) if rows.is_empty() => view! {
                    <p class="muted">{i18n::t(&lang, "boards.history_empty")}</p>
                }.into_any(),
                Ok(rows) => view! { <ul>{rows.into_iter().map(|row| {
                    let text = format!(
                        "r{} · {} · {}",
                        row.revision,
                        actor_label(&lang, row.actor.as_deref()),
                        when(&lang, row.created),
                    );
                    let revision = row.revision;
                    view! {
                        <li class="board-revision">
                            <span>{text}</span>
                            <button
                                class="board-action board-revision-copy"
                                disabled=move || boards_busy.get()
                                on:click=move |_| open_revision_copy(revision)
                            >
                                {move || tr("boards.open_copy")}
                            </button>
                        </li>
                    }
                }).collect_view()}</ul> }.into_any(),
            };
            Some(view! {
                <section class="board-history" aria-label=move || tr("boards.history_label")>
                    {list}
                </section>
            })
        }}
        {move || {
            let board = open.get()?;
            let content: Value = serde_json::from_str(&board.content_json).ok()?;
            let note = tree_ply
                .get()
                .checked_sub(1)
                .map(|index| annotation(&content, index))
                .unwrap_or_default();
            let notes = content
                .get("notes_md")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if note.is_empty() && notes.is_empty() {
                return None;
            }
            Some(view! {
                <div class="board-notes" role="note" aria-label=move || tr("boards.notes")>
                    {(!note.is_empty()).then(|| view! { <p class="board-note-ply">{note}</p> })}
                    {(!notes.is_empty()).then(|| view! { <p class="board-note-text">{notes}</p> })}
                </div>
            })
        }}
    }
}

/// Who made a revision, as a person reads it.
fn actor_label(lang: &str, actor: Option<&str>) -> String {
    match actor {
        None | Some("person") => i18n::t(lang, "boards.actor_person").to_string(),
        Some("assistant") => i18n::t(lang, "boards.actor_assistant").to_string(),
        Some("mcp") => i18n::t(lang, "boards.actor_mcp").to_string(),
        Some(other) => other.to_string(),
    }
}

/// A revision's time, in the person's language and time zone.
fn when(lang: &str, at: i64) -> String {
    js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64 * 1000.0))
        .to_locale_string(lang, &wasm_bindgen::JsValue::UNDEFINED)
        .as_string()
        .unwrap_or_default()
}

/// One board chip: title, revision and whether it refuses writes.
fn chip(
    board: &BoardRef,
    active: bool,
    target: bool,
    lang: &str,
    select: impl Fn(String) + Copy + 'static,
) -> impl IntoView {
    let class = match (active, target) {
        (true, true) => "board-chip active target",
        (true, false) => "board-chip active",
        (false, true) => "board-chip target",
        (false, false) => "board-chip",
    };
    let mut label = format!("{}  r{}", board.title, board.revision);
    if board.variant != "standard" {
        label.push_str(&format!(" · {}", variant_label(lang, &board.variant)));
    }
    if board.locked() {
        label.push_str(&format!(" · {}", i18n::t(lang, "boards.chip_locked")));
    }
    if target {
        label.push_str(&format!("  · {}", i18n::t(lang, "boards.chip_target")));
    }
    let text = label.clone();
    let id = board.id.clone();
    view! {
        <button
            class=class
            title=label
            aria-pressed=if active { "true" } else { "false" }
            on:click=move |_| select(id.clone())
        >
            {text}
        </button>
    }
}

/// The shapes a board stores for position `pos`: the ones kept for that
/// position and the older ones kept for the whole board.
fn board_shapes(board: &BoardRef, pos: usize) -> Vec<Shape> {
    let Ok(content) = serde_json::from_str::<Value>(&board.content_json) else {
        return Vec::new();
    };
    let mut shapes = crate::board::shapes_from_content(&content);
    if let Some(at) = content
        .get("ply_shapes")
        .and_then(|map| map.get(pos.to_string()))
        .and_then(|list| serde_json::from_value::<Vec<Shape>>(list.clone()).ok())
    {
        shapes.extend(at);
    }
    shapes
}

/// Move `index`'s mark and comment ("!? Develops with tempo"), or "".
fn annotation(content: &Value, index: usize) -> String {
    let Some(item) = content
        .get("annotations")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("ply").and_then(Value::as_u64) == Some(index as u64))
        })
    else {
        return String::new();
    };
    let text = |key| item.get(key).and_then(Value::as_str).unwrap_or_default();
    [text("nag"), text("comment")]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_draws_its_shapes_for_the_position_shown() {
        let board = BoardRef {
            id: "b".into(),
            title: "B".into(),
            kind: "analysis".into(),
            start_fen: String::new(),
            content_json: r#"{"moves":["e4"],"arrows":[{"from":"e2","to":"e4"}],
                "ply_shapes":{"1":[{"kind":"circle","square":"e4","color":"green"}]}}"#
                .into(),
            revision: 2,
            mutability: "mutable".into(),
            lifecycle: "draft".into(),
            variant: "standard".into(),
        };
        assert_eq!(board_shapes(&board, 0).len(), 1, "the board-wide arrow");
        assert_eq!(
            board_shapes(&board, 1).len(),
            2,
            "and the circle kept at ply 1"
        );
    }

    #[test]
    fn a_move_annotation_reads_mark_then_comment() {
        let content =
            serde_json::json!({"annotations": [{"ply": 0, "nag": "!?", "comment": "Sharp"}]});
        assert_eq!(annotation(&content, 0), "!? Sharp");
        assert_eq!(annotation(&content, 1), "");
    }
}
