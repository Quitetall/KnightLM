//! The Compare tab: pick two studies; the diff is a list of what changed.
//!
//! The scope is server-side on purpose. It is the same selection the assistant
//! sees as a compact directory, so the question you ask about a comparison is
//! about the comparison you are looking at.

use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api::{self, StudyInfo};
use crate::i18n;
use crate::model::Tab;
use crate::views::AppState;

#[component]
pub fn CompareView(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let language = ctx.settings.language;
    let message = ctx.shell.status;
    let studies = RwSignal::new(Vec::<StudyInfo>::new());
    let left = RwSignal::new(None::<String>);
    let right = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<serde_json::Value>);
    let active_scope = RwSignal::new(None::<(String, String)>);
    // The filter is what makes a long comparison readable: show only the kinds of
    // change you are interested in.
    let filter = RwSignal::new("changed".to_string());
    let focused = RwSignal::new(None::<String>);
    // Both boards follow one ply: the point of a side-by-side comparison is that
    // the same move number means the same thing on both sides.
    let ply = RwSignal::new(0usize);
    let focused_pair = RwSignal::new(None::<(String, String, usize)>);
    // Which comparison the view shows: the scope restored on mount, a run or a
    // clear. Only the newest applies, so a slow answer for an earlier pair
    // cannot land under a later pair's chip.
    let shown = Latest::new();

    tasks.spawn(async move {
        match api::list_studies().await {
            Ok(list) => studies.set(list),
            Err(error) => message.set(error),
        }
    });
    let restore = shown.ticket();
    tasks.spawn(async move {
        let scope = api::compare_scope().await;
        // Studies the person picked meanwhile win over the restored scope.
        if !restore.current()
            || left.with_untracked(Option::is_some)
            || right.with_untracked(Option::is_some)
        {
            return;
        }
        if let Ok(scope) = scope
            && scope.get("active").and_then(|a| a.as_bool()) == Some(true)
        {
            let l = scope
                .get("left")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let r = scope
                .get("right")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if let (Some(l), Some(r)) = (l, r) {
                left.set(Some(l.clone()));
                right.set(Some(r.clone()));
                active_scope.set(Some((l, r)));
            }
        }
    });

    let run = move || {
        let (Some(l), Some(r)) = (left.get_untracked(), right.get_untracked()) else {
            message.set("pick two studies".to_string());
            return;
        };
        let ticket = shown.ticket();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::set_compare_scope(&l, &r).await {
                Ok(_) => {
                    if !ticket.current() {
                        return;
                    }
                    active_scope.set(Some((l.clone(), r.clone())));
                    match api::compare(&l, &r).await {
                        Ok(diff) => {
                            if ticket.current() {
                                report.set(Some(diff));
                            }
                        }
                        Err(error) => message.set(error),
                    }
                }
                Err(error) => message.set(error),
            }
        });
    };

    let assistant_draft = ctx.assistant.assistant_draft;

    let t = move |key: &'static str| i18n::t(&language.get(), key);

    view! {
        <div class="compare-view">
            <aside class="compare-pick">
                <h3>{move || t("compare.studies")}</h3>
                <ul class="compare-rows">
                    {move || studies.get().into_iter().map(|study| {
                        let id_left = study.id.clone();
                        let id_right = study.id.clone();
                        let title = study.title.clone();
                        let is_left = {
                            let id = study.id.clone();
                            move || left.get().as_deref() == Some(id.as_str())
                        };
                        let is_right = {
                            let id = study.id.clone();
                            move || right.get().as_deref() == Some(id.as_str())
                        };
                        view! {
                            <li class="compare-row">
                                <span class="compare-title">{title}</span>
                                <button
                                    class="pick-left"
                                    class:selected=is_left
                                    on:click=move |_| left.set(Some(id_left.clone()))
                                >"A"</button>
                                <button
                                    class="pick-right"
                                    class:selected=is_right
                                    on:click=move |_| right.set(Some(id_right.clone()))
                                >"B"</button>
                            </li>
                        }
                    }).collect_view()}
                </ul>
                <button class="compare-run" on:click=move |_| run()>
                    {move || t("compare.run")}
                </button>
                <button
                    class="compare-ask"
                    on:click=move |_| {
                        // The assistant already sees the compare directory in its
                        // context; this puts a question about it in the composer
                        // and switches to the tab it lives in. Read-only: the
                        // comparison is not something an answer can change.
                        let Some((l, r)) = active_scope.get_untracked() else {
                            message.set("compare something first".to_string());
                            return;
                        };
                        let names = studies.get_untracked();
                        let name = |id: &str| {
                            names
                                .iter()
                                .find(|study| study.id == id)
                                .map(|study| study.title.clone())
                                .unwrap_or_else(|| id.to_string())
                        };
                        assistant_draft.set(format!(
                            "Compare {} and {}. What are the substantive differences, and what should I look at first?",
                            name(&l),
                            name(&r)
                        ));
                        crate::handlers::switch_tab(ctx)(Tab::Assistant);
                    }
                >
                    {move || t("compare.ask")}
                </button>
                <button
                    class="compare-export"
                    on:click=move |_| {
                        let Some((l, r)) = active_scope.get_untracked() else {
                            message.set("compare something first".to_string());
                            return;
                        };
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            match api::compare_markdown(&l, &r).await {
                                Ok(markdown) => crate::model::download("diff.md", &markdown),
                                Err(error) => message.set(error),
                            }
                        });
                    }
                >
                    {move || t("compare.export")}
                </button>
            </aside>

            <section class="compare-result">
                <div class="filter-row">
                    {[
                        ("changed", "compare.filter_changed"),
                        ("all", "compare.filter_all"),
                    ]
                    .into_iter()
                    .map(|(value, key)| {
                        let label = i18n::t(&language.get(), key);
                        view! {
                            <button
                                class="filter-button"
                                class:selected=move || filter.get() == value
                                on:click=move |_| filter.set(value.to_string())
                            >
                                {label}
                            </button>
                        }
                    })
                    .collect_view()}
                </div>
                <div class="scope-chip-row">
                    {move || active_scope.get().map(|(l, r)| {
                        let names = studies.get();
                        let name = |id: &str| {
                            names
                                .iter()
                                .find(|study| study.id == id)
                                .map(|study| study.title.clone())
                                .unwrap_or_else(|| id.to_string())
                        };
                        view! {
                            <span class="scope-chip">
                                {format!("{} ↔ {}", name(&l), name(&r))}
                            </span>
                            <button
                                class="scope-clear"
                                on:click=move |_| {
                                    let ticket = shown.ticket();
                                    // Outlives the view: a write is finished even if the view closes.
                                    spawn_detached(async move {
                                        // Clear only what the server cleared, or the
                                        // scope would come back on the next visit.
                                        if let Err(error) = api::clear_compare_scope().await {
                                            message.set(error);
                                            return;
                                        }
                                        if !ticket.current() {
                                            return;
                                        }
                                        active_scope.set(None);
                                        report.set(None);
                                        left.set(None);
                                        right.set(None);
                                    });
                                }
                            >{move || t("compare.clear")}</button>
                        }.into_any()
                    })}
                </div>
                {move || {
                    // Tracked on purpose: the filter is part of what the list
                    // shows, so a render closure that ignores it renders stale
                    // rows.
                    let _current_filter = filter.get();
                    match report.get() {
                    None => view! {
                        <p class="compare-empty">{t("compare.pick")}</p>
                    }.into_any(),
                    Some(diff) => {
                        let identical = diff.get("identical").and_then(|v| v.as_bool()).unwrap_or(false);
                        let chapters = diff
                            .get("chapters")
                            .and_then(|c| c.as_array())
                            .cloned()
                            .unwrap_or_default();
                        view! {
                            <p class="compare-summary">
                                {if identical { t("compare.same") } else { t("compare.different") }}
                            </p>
                            <ul class="diff-rows">
                                {chapters.into_iter().filter(|chapter| {
                                    if _current_filter == "all" {
                                        return true;
                                    }
                                    chapter.get("change").and_then(|c| c.as_str()) != Some("unchanged")
                                }).map(|chapter| {
                                    let change = chapter
                                        .get("change")
                                        .and_then(|c| c.as_str())
                                        .unwrap_or("unchanged")
                                        .to_string();
                                    let title = chapter
                                        .get("title")
                                        .and_then(|t| t.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let boards_changed = chapter
                                        .get("boards_changed")
                                        .and_then(|b| b.as_array())
                                        .map(|boards| {
                                            boards
                                                .iter()
                                                .filter(|board| {
                                                    board.get("change").and_then(|c| c.as_str())
                                                        != Some("unchanged")
                                                })
                                                .count()
                                        })
                                        .unwrap_or(0);
                                    let title_for_click = title.clone();
                                    let id_for_click = chapter
                                        .get("left_id")
                                        .and_then(|v| v.as_str())
                                        .or_else(|| chapter.get("right_id").and_then(|v| v.as_str()))
                                        .unwrap_or_default()
                                        .to_string();
                                    let is_focused = {
                                        let id = id_for_click.clone();
                                        move || focused.get().as_deref() == Some(id.as_str())
                                    };
                                    // The pair this row points at, so clicking it
                                    // fills the two boards.
                                    // Find the first board with a position on either
                                    // side. A changed chapter keeps them in
                                    // boards_changed; an added or removed chapter
                                    // keeps them in boards_added/boards_removed.
                                    let board_entries: Vec<serde_json::Value> = ["boards_changed", "boards_added", "boards_removed"]
                                        .into_iter()
                                        .filter_map(|key| chapter.get(key).and_then(|b| b.as_array()).cloned())
                                        .flatten()
                                        .collect();
                                    let pick = |field: &str| -> String {
                                        board_entries
                                            .iter()
                                            .filter_map(|board| board.get(field).and_then(|p| p.as_str()))
                                            .find(|pgn| !pgn.trim().is_empty())
                                            .unwrap_or_default()
                                            .to_string()
                                    };
                                    let pair_left = pick("left_pgn");
                                    let pair_right = pick("right_pgn");
                                    let divergence = board_entries
                                        .iter()
                                        .filter_map(|board| board.get("first_divergence").and_then(|d| d.as_u64()))
                                        .map(|d| d as usize)
                                        .fold(0usize, |acc, d| acc.max(d));
                                    view! {
                                        <li
                                            class=format!("diff-row {change}")
                                            class:focused=is_focused
                                            on:click={
                                                let id = id_for_click.clone();
                                                move |_| {
                                                    focused.set(Some(id.clone()));
                                                    ply.set(divergence);
                                                    focused_pair.set(Some((
                                                        pair_left.clone(),
                                                        pair_right.clone(),
                                                        divergence,
                                                    )));
                                                }
                                            }
                                        >
                                            <span class="diff-change">{change.clone()}</span>
                                            <span class="diff-title">{title_for_click}</span>
                                            <span class="diff-detail">
                                                {format!("{boards_changed} board change(s)")}
                                            </span>
                                            // A badge, not a bar: the reader wants
                                            // to know whether this chapter is done,
                                            // not how done.
                                            {move || {
                                                let done = chapter
                                                    .get("progress")
                                                    .and_then(|p| p.get("right_completed"))
                                                    .and_then(|c| c.as_bool())
                                                    .unwrap_or(false);
                                                done.then(|| view! {
                                                    <span class="progress-badge">{t("compare.done")}</span>
                                                })
                                            }}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                            {move || focused_pair.get().map(|(left_pgn, right_pgn, at)| {
                                let max = left_pgn
                                    .split_whitespace()
                                    .filter(|token| !token.chars().all(|c| c.is_ascii_digit() || c == '.'))
                                    .count()
                                    .max(
                                        right_pgn
                                            .split_whitespace()
                                            .filter(|token| {
                                                !token.chars().all(|c| c.is_ascii_digit() || c == '.')
                                            })
                                            .count(),
                                    );
                                let goto = Signal::derive(move || Some(ply.get()));
                                view! {
                                    <div class="compare-boards">
                                        <div class="compare-side">
                                            <crate::board::Board
                                                pgn=Signal::derive(move || left_pgn.clone())
                                                goto=goto
                                                animate_last=Signal::derive(|| true)
                                                animation_ms=Signal::derive(|| 100)
                                            />
                                        </div>
                                        <div class="compare-side">
                                            <crate::board::Board
                                                pgn=Signal::derive(move || right_pgn.clone())
                                                goto=goto
                                                animate_last=Signal::derive(|| true)
                                                animation_ms=Signal::derive(|| 100)
                                            />
                                        </div>
                                        <div class="ply-nav">
                                            <button
                                                class="ply-back"
                                                prop:disabled=move || ply.get() == 0
                                                on:click=move |_| {
                                                    let current = ply.get_untracked();
                                                    ply.set(current.saturating_sub(1));
                                                }
                                            >"◀"</button>
                                            <span class="ply-label">
                                                {move || format!("ply {} of {max}", ply.get().min(max))}
                                                {format!(" (first divergence at {at})")}
                                            </span>
                                            <button
                                                class="ply-forward"
                                                prop:disabled=move || ply.get() >= max
                                                on:click=move |_| {
                                                    let next = (ply.get_untracked() + 1).min(max);
                                                    ply.set(next);
                                                }
                                            >"▶"</button>
                                        </div>
                                    </div>
                                }.into_any()
                            })}
                        }.into_any()
                    }
                    }
                }}
            </section>
        </div>
    }
}
