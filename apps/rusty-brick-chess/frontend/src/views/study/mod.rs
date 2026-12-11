//! The Study tab: chapters on the left, the chapter's boards in the middle,
//! its markdown on the right.
//!
//! A study is a document about positions, not a pile of boards, so the layout
//! follows the design's three columns. The rules the editor enforces come from
//! the model, not from here: a published study refuses writes in the repository,
//! and duplicating a chapter shares its boards rather than cloning them.

mod board;
mod chapters;
mod moves;
mod notes;
mod practice;

use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api::{self, ChapterInfo, StudyInfo};
use crate::i18n;
use crate::views::AppState;
use moves::Notes;

thread_local! {
    /// The study to open when the page next loads, asked for from elsewhere.
    static OPEN_NEXT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Open this study the next time the Study page loads.
pub fn open_next(id: &str) {
    OPEN_NEXT.with(|next| *next.borrow_mut() = Some(id.to_owned()));
}

/// The page's state, which its parts share.
#[derive(Clone, Copy)]
struct Page {
    ctx: AppState,
    tasks: Tasks,
    studies: RwSignal<Vec<StudyInfo>>,
    open_study: RwSignal<Option<StudyInfo>>,
    chapters: RwSignal<Vec<ChapterInfo>>,
    active_chapter: RwSignal<Option<String>>,
    active_board: RwSignal<Option<String>>,
    notes: RwSignal<String>,
    preview: RwSignal<bool>,
    new_chapter: RwSignal<String>,
    board: RwSignal<Option<api::BoardInfo>>,
    board_moves: RwSignal<Vec<String>>,
    board_arrows: RwSignal<Vec<brick_chess::Shape>>,
    board_ply: RwSignal<usize>,
    goto_ply: RwSignal<Option<usize>>,
    /// The selected board's content and revision, for comments, marks and shapes.
    move_notes: Notes,
    practising: RwSignal<bool>,
    /// Bumped whenever the chapters reload. The board effect watches it as well as
    /// the selection, because reloading a chapter can bring a new revision of a
    /// board whose id has not changed.
    board_tick: RwSignal<u32>,
    /// Progress is per chapter and per user, so it is loaded with the chapters and
    /// never mixed into the study's content.
    progress: RwSignal<Vec<(String, bool)>>,
    /// Only the newest chapter load applies its answer, and none once the view
    /// is gone.
    chapters_load: Latest,
}

pub fn study(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let page = Page {
        ctx,
        tasks,
        studies: RwSignal::new(Vec::new()),
        open_study: RwSignal::new(None),
        chapters: RwSignal::new(Vec::new()),
        active_chapter: RwSignal::new(None),
        active_board: RwSignal::new(None),
        notes: RwSignal::new(String::new()),
        preview: RwSignal::new(false),
        new_chapter: RwSignal::new(String::new()),
        board: RwSignal::new(None),
        board_moves: RwSignal::new(Vec::new()),
        board_arrows: RwSignal::new(Vec::new()),
        board_ply: RwSignal::new(0),
        goto_ply: RwSignal::new(None),
        move_notes: Notes::new(ctx.shell.status),
        practising: RwSignal::new(false),
        board_tick: RwSignal::new(0),
        progress: RwSignal::new(Vec::new()),
        chapters_load: Latest::new(),
    };
    let Page { open_study, .. } = page;
    page.reload_studies();
    if let Some(id) = OPEN_NEXT.with(|next| next.borrow_mut().take()) {
        tasks.spawn(async move {
            // Unless the person opened a study meanwhile.
            if let Ok(list) = api::list_studies().await
                && open_study.with_untracked(Option::is_none)
                && let Some(study) = list.into_iter().find(|s| s.id == id)
            {
                open_study.set(Some(study));
                page.load_chapters(id);
            }
        });
    }

    view! {
        <div class="study-view">
            {rail(page)}
            {chapters::column(page)}
            {board::column(page)}
            {notes::column(page)}
        </div>
    }
}

impl Page {
    fn t(self, key: &'static str) -> &'static str {
        i18n::t(&self.ctx.settings.language.get(), key)
    }

    fn reload_studies(self) {
        let Page { studies, .. } = self;
        let message = self.ctx.shell.status;
        self.tasks.spawn(async move {
            match api::list_studies().await {
                Ok(list) => studies.set(list),
                Err(error) => message.set(error),
            }
        });
    }

    fn load_chapters(self, study_id: String) {
        let Page {
            tasks,
            open_study,
            chapters,
            active_chapter,
            active_board,
            notes,
            board_tick,
            progress,
            chapters_load,
            ..
        } = self;
        let message = self.ctx.shell.status;
        // A reload for a study that is no longer open has nothing to show: a
        // write finished after the person moved on, or the view is gone. A
        // try_ read never panics.
        if !open_study
            .try_with_untracked(|open| open.as_ref().is_some_and(|s| s.id == study_id))
            .unwrap_or(false)
        {
            return;
        }
        let ticket = chapters_load.ticket();
        let study_for_progress = study_id.clone();
        tasks.spawn(async move {
            if let Ok(rows) = api::study_progress(&study_for_progress).await
                && ticket.current()
            {
                progress.set(
                    rows.into_iter()
                        .map(|row| (row.chapter_id, row.completed))
                        .collect(),
                );
            }
        });
        tasks.spawn(async move {
            let answer = api::list_chapters(&study_id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(list) => {
                    // Keep the selection if it still exists; otherwise take the first.
                    let previous = active_chapter.get_untracked();
                    let still_there = previous
                        .clone()
                        .filter(|id| list.iter().any(|c| &c.id == id));
                    let remembered =
                        api::last_chapter(&study_id).filter(|id| list.iter().any(|c| &c.id == id));
                    let chosen = still_there
                        .or(remembered)
                        .or_else(|| list.first().map(|c| c.id.clone()));
                    if let Some(chapter) = list.iter().find(|c| Some(&c.id) == chosen.as_ref()) {
                        // Notes that differ from the cached copy of the chapter
                        // still open are an edit not saved yet: keep them.
                        let unsaved = previous == chosen
                            && chapters.with_untracked(|old| {
                                old.iter().find(|c| c.id == chapter.id).is_some_and(|c| {
                                    notes.with_untracked(|text| *text != c.notes_md)
                                })
                            });
                        if !unsaved {
                            notes.set(chapter.notes_md.clone());
                        }
                        active_board.set(Some(first_board(chapter)));
                    }
                    active_chapter.set(chosen);
                    chapters.set(list);
                    board_tick.update(|tick| *tick = tick.wrapping_add(1));
                }
                Err(error) => message.set(error),
            }
        });
    }

    /// A chapter write landed: reload the chapters, or say why it failed.
    fn reload_after(self, study_id: String, result: Result<(), String>) {
        match result {
            Ok(_) => self.load_chapters(study_id),
            Err(error) => self.ctx.shell.status.set(error),
        }
    }

    /// A published study, or a locked board, takes no notes: the server refuses them.
    fn notes_locked(self) -> bool {
        let Page {
            open_study, board, ..
        } = self;
        open_study.with(|s| s.as_ref().is_some_and(|s| s.lifecycle == "published"))
            || board.with(|b| {
                b.as_ref()
                    .is_some_and(|b| b.mutability == "locked" || b.lifecycle == "published")
            })
    }
}

/// The left column: every study, and a button that starts one.
fn rail(page: Page) -> impl IntoView {
    let Page {
        studies,
        open_study,
        chapters,
        active_chapter,
        ..
    } = page;
    let message = page.ctx.shell.status;
    let t = move |key: &'static str| page.t(key);
    let reload_studies = move || page.reload_studies();
    let load_chapters = move |study_id: String| page.load_chapters(study_id);
    view! {
        <aside class="study-list">
            <h3>{move || t("study.studies")}</h3>
            <div class="study-create">
                <button
                    class="study-new"
                    on:click=move |_| {
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            match api::create_study("New study", "").await {
                                Ok(study) => {
                                    reload_studies();
                                    open_study.set(Some(study.clone()));
                                    active_chapter.set(None);
                                    chapters.set(Vec::new());
                                    load_chapters(study.id);
                                }
                                Err(error) => message.set(error),
                            }
                        });
                    }
                >
                    {move || t("study.new")}
                </button>
            </div>
            <ul class="study-rows">
                {move || studies.get().into_iter().map(|study| {
                    let id = study.id.clone();
                    let title = study.title.clone();
                    let selected = move || open_study.get().map(|s| s.id == id).unwrap_or(false);
                    view! {
                        <li
                            class="study-row"
                            class:selected=selected
                            on:click=move |_| {
                                let id = study.id.clone();
                                open_study.set(Some(study.clone()));
                                load_chapters(id);
                            }
                        >
                            <span class="study-row-title">{title.clone()}</span>
                            <span class="study-row-state">
                                {if study.lifecycle == "published" {
                                    format!(" v{}", study.current_version)
                                } else {
                                    " draft".to_string()
                                }}
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </aside>
    }
}

/// The board a chapter opens on: its first listed board, else its primary.
fn first_board(chapter: &ChapterInfo) -> String {
    chapter
        .board_ids()
        .into_iter()
        .next()
        .unwrap_or_else(|| chapter.primary_board_id.clone())
}

/// Takes a study the server returned: it replaces the rail's copy and, while
/// it is still the one open, the open copy. The columns are rebuilt only when
/// its lifecycle changed: they already show an edited title, description or
/// tags, and a rebuild restarts the board and a practice run.
fn adopt_study(
    studies: RwSignal<Vec<StudyInfo>>,
    open_study: RwSignal<Option<StudyInfo>>,
    updated: StudyInfo,
) {
    studies.update(|list| {
        if let Some(row) = list.iter_mut().find(|s| s.id == updated.id) {
            *row = updated.clone();
        }
    });
    open_study.maybe_update(|open| match open {
        Some(study) if study.id == updated.id => {
            let rebuild = study.lifecycle != updated.lifecycle;
            *study = updated;
            rebuild
        }
        _ => false,
    });
}

/// Takes a progress write that landed, if its study is still the one open:
/// the list holds the open study's rows.
fn record_progress(
    progress: RwSignal<Vec<(String, bool)>>,
    open_study: RwSignal<Option<StudyInfo>>,
    study: &str,
    chapter: String,
    completed: bool,
) {
    if !open_study
        .try_with_untracked(|open| open.as_ref().is_some_and(|s| s.id == study))
        .unwrap_or(false)
    {
        return;
    }
    progress.update(|rows| match rows.iter_mut().find(|(c, _)| *c == chapter) {
        Some(row) => row.1 = completed,
        None => rows.push((chapter, completed)),
    });
}

/// How many of `chapters` are ticked done. Progress rows of chapters no longer
/// in the study, or a chapter ticked on two boards, count once at most.
fn chapters_done(chapters: &[ChapterInfo], progress: &[(String, bool)]) -> usize {
    chapters
        .iter()
        .filter(|chapter| progress.iter().any(|(id, done)| *id == chapter.id && *done))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(id: &str) -> ChapterInfo {
        ChapterInfo {
            id: id.to_owned(),
            board_ids_json: "[]".to_owned(),
            ..Default::default()
        }
    }

    fn study(id: &str) -> StudyInfo {
        StudyInfo {
            id: id.to_owned(),
            lifecycle: "draft".to_owned(),
            tags_json: "[]".to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn an_edit_answer_rebuilds_the_columns_only_when_the_lifecycle_changed() {
        Owner::new().with(|| {
            let studies = RwSignal::new(vec![study("a"), study("b")]);
            let open_study = RwSignal::new(Some(study("a")));
            // Counts the builds of a column that renders the open study.
            let builds = StoredValue::new(0);
            let column = Memo::new(move |_| {
                open_study.track();
                builds.update_value(|n| *n += 1);
            });
            column.get();

            let tagged = StudyInfo {
                tags_json: r#"["endgame"]"#.to_owned(),
                ..study("a")
            };
            adopt_study(studies, open_study, tagged.clone());
            column.get();
            assert_eq!(builds.get_value(), 1, "a tag edit keeps the columns");
            assert_eq!(
                open_study.get_untracked().unwrap().tags_json,
                tagged.tags_json
            );
            assert_eq!(studies.get_untracked()[0].tags_json, tagged.tags_json);

            let published = StudyInfo {
                lifecycle: "published".to_owned(),
                ..tagged
            };
            adopt_study(studies, open_study, published);
            column.get();
            assert_eq!(builds.get_value(), 2, "publishing rebuilds them");

            let renamed = StudyInfo {
                title: "renamed".to_owned(),
                ..study("b")
            };
            adopt_study(studies, open_study, renamed);
            assert_eq!(open_study.get_untracked().unwrap().id, "a");
            assert_eq!(studies.get_untracked()[1].title, "renamed");
        });
    }

    #[test]
    fn a_progress_answer_applies_only_to_the_study_still_open() {
        Owner::new().with(|| {
            let progress = RwSignal::new(Vec::new());
            let open_study = RwSignal::new(Some(study("b")));
            record_progress(progress, open_study, "a", "a1".to_owned(), true);
            assert!(progress.get_untracked().is_empty(), "study a was left");
            record_progress(progress, open_study, "b", "b1".to_owned(), true);
            record_progress(progress, open_study, "b", "b1".to_owned(), false);
            assert_eq!(progress.get_untracked(), [("b1".to_owned(), false)]);
        });
    }

    #[test]
    fn done_counts_each_chapter_still_in_the_study_once() {
        let chapters = [chapter("a"), chapter("b")];
        let progress = [
            ("a".to_owned(), true),
            ("a".to_owned(), true),
            ("b".to_owned(), false),
            ("deleted".to_owned(), true),
        ];
        assert_eq!(chapters_done(&chapters, &progress), 1);
    }
}
