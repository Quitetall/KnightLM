//! The Compare tab: pick two studies; the diff is a list of what changed, and
//! the chapter you open shows how, board by board.
//!
//! The scope is server-side on purpose. It is the same selection the assistant
//! sees as a compact directory, so the question you ask about a comparison is
//! about the comparison you are looking at.

use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api::{self, BoardDiff, DiffReport, Study};
use crate::i18n;
use crate::model::Tab;
use crate::views::AppState;
use rbc_wire::{ChapterDiff, FieldChange, TextDiff};

/// Two sides of one board, as the two boards show them: where the moves part,
/// and how many plies the longer side has.
#[derive(Clone, Debug, PartialEq)]
struct Pair {
    left_pgn: String,
    right_pgn: String,
    divergence: usize,
    plies: usize,
}

impl Pair {
    fn of(board: &BoardDiff) -> Self {
        Self {
            left_pgn: board.left_pgn.clone(),
            right_pgn: board.right_pgn.clone(),
            divergence: board.first_divergence.unwrap_or(0),
            plies: board.left_plies.max(board.right_plies),
        }
    }
}

/// Every board of a chapter's diff, changed ones first.
fn boards_of(chapter: &ChapterDiff) -> impl Iterator<Item = &BoardDiff> {
    (chapter.boards_changed.iter())
        .chain(&chapter.boards_added)
        .chain(&chapter.boards_removed)
}

/// What opening a chapter puts on the two boards: its first board that
/// changed, or its first board when none did.
fn first_pair(chapter: &ChapterDiff) -> Option<Pair> {
    boards_of(chapter)
        .find(|board| board.change.is_a_change())
        .or_else(|| boards_of(chapter).next())
        .map(Pair::of)
}

/// A field's name as the reader's language says it; one this build does not
/// know is shown as the server named it.
fn field_name(language: &str, field: &str) -> String {
    let key = match field {
        "title" => "compare.field_title",
        "ordinal" => "compare.field_ordinal",
        "primary board" => "compare.field_primary",
        "start position" => "compare.field_start",
        "description" => "compare.field_description",
        "lifecycle" => "compare.field_lifecycle",
        "tags" => "compare.field_tags",
        _ => return field.to_owned(),
    };
    i18n::t(language, key).to_owned()
}

fn field_rows(language: &str, fields: &[FieldChange]) -> impl IntoView + use<> {
    let shown = |value: &str| {
        if value.is_empty() {
            "—".to_owned()
        } else {
            value.to_owned()
        }
    };
    fields
        .iter()
        .map(|field| {
            view! {
                <li class="diff-field">
                    {field_name(language, &field.field)}": "
                    <code>{shown(&field.left)}</code>" → "<code>{shown(&field.right)}</code>
                </li>
            }
        })
        .collect_view()
}

fn note_lines(notes: &TextDiff) -> impl IntoView + use<> {
    let lines = |lines: &[String], class: &'static str, sign: &'static str| {
        lines
            .iter()
            .map(|line| view! { <li class=class>{sign}" "{line.clone()}</li> })
            .collect_view()
    };
    view! {
        {lines(&notes.removed, "line-removed", "−")}
        {lines(&notes.added, "line-added", "+")}
    }
}

/// What changed on one board, and a button that puts it on the two boards.
fn board_details(
    language: &str,
    board: &BoardDiff,
    ply: RwSignal<usize>,
    shown: RwSignal<Option<Pair>>,
) -> impl IntoView + use<> {
    let t = |key: &'static str| i18n::t(language, key);
    let list = |key: &'static str, items: &[String]| {
        (!items.is_empty())
            .then(|| view! { <li>{i18n::tf(language, key, &[("items", items.join("; "))])}</li> })
    };
    let status = match board.change.as_str() {
        "added" => t("compare.board_added"),
        "removed" => t("compare.board_removed"),
        _ => t("compare.board_changed"),
    };
    let pair = Pair::of(board);
    view! {
        <li class=format!("diff-board {}", board.change.as_str())>
            <p>
                <strong class="diff-board-title">{board.title.clone()}</strong>" "
                <span class="muted">{status}</span>" "
                <button
                    class="diff-board-show"
                    on:click=move |_| {
                        ply.set(pair.divergence);
                        shown.set(Some(pair.clone()));
                    }
                >{t("compare.show_boards")}</button>
            </p>
            <ul class="diff-board-changes">
                {board.first_divergence.map(|at| view! {
                    <li class="diff-moves">
                        {i18n::tf(language, "compare.moves_from", &[("ply", at.to_string())])}
                        {(!board.moves_removed.is_empty()).then(|| view! {
                            " "<span class="moves-removed">{i18n::tf(language, "compare.moves_removed", &[("moves", board.moves_removed.join(" "))])}</span>
                        })}
                        {(!board.moves_added.is_empty()).then(|| view! {
                            " "<span class="moves-added">{i18n::tf(language, "compare.moves_added", &[("moves", board.moves_added.join(" "))])}</span>
                        })}
                    </li>
                })}
                {list("compare.shapes_left", &board.shapes_left_only)}
                {list("compare.shapes_right", &board.shapes_right_only)}
                {list("compare.comments_left", &board.annotations_left_only)}
                {list("compare.comments_right", &board.annotations_right_only)}
                {field_rows(language, &board.fields)}
                {board.notes.as_ref().map(note_lines)}
            </ul>
        </li>
    }
}

/// What changed in one chapter: its own fields and notes, the practice score
/// on each side, and each board that changed.
fn chapter_details(
    language: &str,
    chapter: &ChapterDiff,
    ply: RwSignal<usize>,
    shown: RwSignal<Option<Pair>>,
) -> impl IntoView + use<> {
    let t = |key: &'static str| i18n::t(language, key);
    let percent = |score: Option<f64>| {
        score.map_or_else(|| "—".to_owned(), |score| format!("{:.0}%", score * 100.0))
    };
    let score = chapter
        .progress
        .as_ref()
        .filter(|progress| progress.left_score.is_some() || progress.right_score.is_some())
        .map(|progress| {
            let args = [
                ("left", percent(progress.left_score)),
                ("right", percent(progress.right_score)),
            ];
            view! { <p class="diff-score">{i18n::tf(language, "compare.score", &args)}</p> }
        });
    let boards: Vec<&BoardDiff> = boards_of(chapter)
        .filter(|board| board.change.is_a_change())
        .collect();
    let quiet = chapter.fields.is_empty() && chapter.notes.is_none() && boards.is_empty();
    view! {
        <section class="diff-details" aria-live="polite">
            <h3>{chapter.title.clone()}</h3>
            {quiet.then(|| view! { <p class="muted">{t("compare.nothing_here")}</p> })}
            {(!chapter.fields.is_empty()).then(|| view! {
                <ul class="diff-fields">{field_rows(language, &chapter.fields)}</ul>
            })}
            {chapter.notes.as_ref().map(|notes| view! {
                <p class="panel-sub">{t("compare.notes")}</p>
                <ul class="diff-notes">{note_lines(notes)}</ul>
            })}
            {score}
            {(!boards.is_empty()).then(|| view! {
                <p class="panel-sub">{t("compare.boards")}</p>
                <ul class="diff-boards">
                    {boards.into_iter().map(|board| board_details(language, board, ply, shown)).collect_view()}
                </ul>
            })}
        </section>
    }
}

#[component]
pub fn CompareView(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let language = ctx.settings.language;
    let message = ctx.shell.status;
    let studies = RwSignal::new(Vec::<Study>::new());
    let left = RwSignal::new(None::<String>);
    let right = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<DiffReport>);
    let active_scope = RwSignal::new(None::<(String, String)>);
    // The filter is what makes a long comparison readable: show only the kinds of
    // change you are interested in.
    let filter = RwSignal::new("changed".to_string());
    let focused = RwSignal::new(None::<ChapterDiff>);
    // Both boards follow one ply: the point of a side-by-side comparison is that
    // the same move number means the same thing on both sides.
    let ply = RwSignal::new(0usize);
    let focused_pair = RwSignal::new(None::<Pair>);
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
        if let Ok(Some(scope)) = scope {
            left.set(Some(scope.left.clone()));
            right.set(Some(scope.right.clone()));
            active_scope.set(Some((scope.left, scope.right)));
        }
    });

    let say =
        move |key: &'static str| message.set(i18n::t(&language.get_untracked(), key).to_owned());
    let run = move || {
        let (Some(l), Some(r)) = (left.get_untracked(), right.get_untracked()) else {
            say("compare.need_two");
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
                                // An open chapter belonged to the comparison this replaces.
                                focused.set(None);
                                focused_pair.set(None);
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
            <aside class="panel compare-pick">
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
                            say("compare.need_scope");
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
                        assistant_draft.set(i18n::tf(
                            &language.get_untracked(),
                            "compare.ask_prompt",
                            &[("left", name(&l)), ("right", name(&r))],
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
                            say("compare.need_scope");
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
                <button
                    class="compare-export-json"
                    on:click=move |_| {
                        let Some((l, r)) = active_scope.get_untracked() else {
                            say("compare.need_scope");
                            return;
                        };
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            let json = api::compare(&l, &r)
                                .await
                                .and_then(|diff| serde_json::to_string_pretty(&diff).map_err(|error| error.to_string()));
                            match json {
                                Ok(json) => crate::model::download("diff.json", &json),
                                Err(error) => message.set(error),
                            }
                        });
                    }
                >
                    {move || t("compare.export_json")}
                </button>
            </aside>

            <section class="panel compare-result">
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
                        let language_now = language.get();
                        view! {
                            <p class="compare-summary">
                                {if diff.identical { t("compare.same") } else { t("compare.different") }}
                            </p>
                            {(!diff.fields.is_empty()).then(|| view! {
                                <p class="panel-sub">{t("compare.study_fields")}</p>
                                <ul class="diff-study-fields">{field_rows(&language_now, &diff.fields)}</ul>
                            })}
                            <ul class="diff-rows">
                                {diff.chapters.into_iter().filter(|chapter| {
                                    _current_filter == "all" || chapter.change.is_a_change()
                                }).map(|chapter| {
                                    let change = chapter.change.as_str();
                                    let change_name = i18n::t(&language_now, match change {
                                        "added" => "compare.change_added",
                                        "removed" => "compare.change_removed",
                                        "changed" => "compare.change_changed",
                                        _ => "compare.change_unchanged",
                                    });
                                    let boards_changed = chapter
                                        .boards_changed
                                        .iter()
                                        .filter(|board| board.change.is_a_change())
                                        .count();
                                    let id = chapter
                                        .left_id
                                        .clone()
                                        .or(chapter.right_id.clone())
                                        .unwrap_or_default();
                                    let is_focused = move || {
                                        focused.with(|open| {
                                            open.as_ref().is_some_and(|open| {
                                                open.left_id.as_ref().or(open.right_id.as_ref()) == Some(&id)
                                            })
                                        })
                                    };
                                    let done = chapter
                                        .progress
                                        .as_ref()
                                        .is_some_and(|progress| progress.right_completed);
                                    let title = chapter.title.clone();
                                    let pair = first_pair(&chapter);
                                    // Opening a row shows its details and puts its
                                    // first changed board on the two boards.
                                    let open = move || {
                                        ply.set(pair.as_ref().map_or(0, |pair| pair.divergence));
                                        focused_pair.set(pair.clone());
                                        focused.set(Some(chapter.clone()));
                                    };
                                    let open_by_key = open.clone();
                                    view! {
                                        <li
                                            class=format!("diff-row {change}")
                                            class:focused=is_focused.clone()
                                            tabindex="0"
                                            role="button"
                                            aria-pressed=move || is_focused().to_string()
                                            on:click=move |_| open()
                                            on:keydown=move |ev| {
                                                if ev.key() == "Enter" || ev.key() == " " {
                                                    ev.prevent_default();
                                                    open_by_key();
                                                }
                                            }
                                        >
                                            <span class="diff-change">{change_name}</span>
                                            <span class="diff-title">{title}</span>
                                            <span class="diff-detail">
                                                {i18n::tf(&language_now, "compare.boards_changed", &[("count", boards_changed.to_string())])}
                                            </span>
                                            // A badge, not a bar: the reader wants
                                            // to know whether this chapter is done,
                                            // not how done.
                                            {move || done.then(|| view! {
                                                <span class="progress-badge">{t("compare.done")}</span>
                                            })}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                            {move || focused.with(|open| open.as_ref().map(|chapter| {
                                chapter_details(&language.get(), chapter, ply, focused_pair)
                            }))}
                            {move || focused_pair.get().map(|Pair { left_pgn, right_pgn, divergence: at, plies: max }| {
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
                                                {move || i18n::tf(&language.get(), "compare.ply_of", &[("ply", ply.get().min(max).to_string()), ("count", max.to_string())])}
                                                " "
                                                {move || i18n::tf(&language.get(), "compare.first_divergence", &[("ply", at.to_string())])}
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

#[cfg(test)]
mod tests {
    use super::*;
    use rbc_wire::Change;

    fn board(change: Change, pgn: &str, divergence: Option<usize>, plies: usize) -> BoardDiff {
        BoardDiff {
            change,
            title: pgn.to_owned(),
            left_id: None,
            right_id: None,
            first_divergence: divergence,
            moves_removed: Vec::new(),
            moves_added: Vec::new(),
            shapes_left_only: Vec::new(),
            shapes_right_only: Vec::new(),
            annotations_left_only: Vec::new(),
            annotations_right_only: Vec::new(),
            fields: Vec::new(),
            notes: None,
            left_plies: plies,
            right_plies: plies + 1,
            left_pgn: format!("{pgn} left"),
            right_pgn: format!("{pgn} right"),
        }
    }

    fn chapter(changed: Vec<BoardDiff>, added: Vec<BoardDiff>) -> ChapterDiff {
        ChapterDiff {
            change: Change::Changed,
            left_id: Some("c".into()),
            right_id: Some("c".into()),
            title: "Openings".into(),
            boards_removed: Vec::new(),
            boards_added: added,
            boards_changed: changed,
            fields: Vec::new(),
            notes: None,
            progress: None,
        }
    }

    /// Both boards show the two sides of one board, and the ply range is that
    /// board's moves, never PGN text with its headers counted.
    #[test]
    fn a_chapter_opens_on_both_sides_of_its_first_changed_board() {
        let opened = chapter(
            vec![
                board(Change::Unchanged, "[SetUp \"1\"] same", None, 9),
                board(Change::Changed, "moved", Some(2), 2),
            ],
            vec![board(Change::Added, "new", None, 0)],
        );
        let pair = Pair {
            left_pgn: "moved left".into(),
            right_pgn: "moved right".into(),
            divergence: 2,
            plies: 3,
        };
        assert_eq!(first_pair(&opened), Some(pair));

        let quiet = chapter(vec![board(Change::Unchanged, "same", None, 4)], Vec::new());
        assert_eq!(first_pair(&quiet).map(|pair| pair.plies), Some(5));
        assert_eq!(first_pair(&chapter(Vec::new(), Vec::new())), None);
    }
}
