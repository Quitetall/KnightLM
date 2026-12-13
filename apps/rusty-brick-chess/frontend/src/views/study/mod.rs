//! The Study tab: chapters on the left, the chapter's boards in the middle,
//! its markdown on the right.
//!
//! A study is a document about positions, not a pile of boards, so the layout
//! follows the design's three columns. The rules the editor enforces come from
//! the model, not from here: a published study refuses writes in the repository,
//! and duplicating a chapter shares its boards rather than cloning them.

mod board;
mod chapters;
mod import;
mod lifecycle;
mod moves;
mod notes;
mod position;
mod practice;

use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api::{self, Chapter, Study, StudyProgress};
use crate::i18n;
use crate::views::AppState;
use moves::Notes;

/// The page's state, which its parts share.
#[derive(Clone, Copy)]
struct Page {
    ctx: AppState,
    tasks: Tasks,
    /// Every study as the server last listed it: the one copy of each study's
    /// fields the page holds, the open one's too.
    studies: RwSignal<Vec<Study>>,
    /// The open study (`ShellState::study_id`).
    study_id: RwSignal<Option<String>>,
    /// The open study's id and whether it is published, while the list holds
    /// it: what the columns are built from.
    shown: Memo<Option<(String, bool)>>,
    /// Whether the open study is locked. Apart from `shown`, so locking it
    /// disables controls without rebuilding the columns.
    locked: Memo<bool>,
    chapters: RwSignal<Vec<Chapter>>,
    active_chapter: RwSignal<Option<String>>,
    active_board: RwSignal<Option<String>>,
    /// The notes the person typed, and the chapter they typed them into: the
    /// editor shows them instead of the chapter's stored notes until a save
    /// of them lands, or another chapter or study is chosen. A chapters load
    /// is never given them (`take_chapters`).
    typed_notes: RwSignal<Option<(String, String)>>,
    preview: RwSignal<bool>,
    new_chapter: RwSignal<String>,
    /// The start positions typed for the next chapter and the next board.
    new_chapter_fen: RwSignal<String>,
    new_board_fen: RwSignal<String>,
    board: RwSignal<Option<api::Board>>,
    board_moves: RwSignal<Vec<String>>,
    board_arrows: RwSignal<Vec<brick_chess::Shape>>,
    board_ply: RwSignal<usize>,
    goto_ply: RwSignal<Option<usize>>,
    /// The selected board's content and revision, for comments, marks and shapes.
    move_notes: Notes,
    practising: RwSignal<bool>,
    /// Bumped when a chapter is chosen. The board effect watches it as well as
    /// the selection, so choosing a chapter again brings a new revision of a
    /// board whose id has not changed.
    board_tick: RwSignal<u32>,
    /// Progress is per chapter and per user, so it is loaded with the chapters and
    /// never mixed into the study's content.
    progress: RwSignal<Vec<StudyProgress>>,
    /// Only the newest list and chapter loads apply their answers, and none
    /// once the view is gone.
    studies_load: Latest,
    chapters_load: Latest,
}

pub fn study(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let studies = RwSignal::new(Vec::new());
    let study_id = ctx.shell.study_id;
    let page = Page {
        ctx,
        tasks,
        studies,
        study_id,
        shown: shown(studies, study_id),
        locked: Memo::new(move |_| {
            study_id.with(|id| {
                studies.with(|list| open_in(list, id.as_deref()).is_some_and(|s| s.locked))
            })
        }),
        chapters: RwSignal::new(Vec::new()),
        active_chapter: RwSignal::new(None),
        active_board: RwSignal::new(None),
        typed_notes: RwSignal::new(None),
        preview: RwSignal::new(false),
        new_chapter: RwSignal::new(String::new()),
        new_chapter_fen: RwSignal::new(String::new()),
        new_board_fen: RwSignal::new(String::new()),
        board: RwSignal::new(None),
        board_moves: RwSignal::new(Vec::new()),
        board_arrows: RwSignal::new(Vec::new()),
        board_ply: RwSignal::new(0),
        goto_ply: RwSignal::new(None),
        move_notes: Notes::new(ctx.shell.status),
        practising: RwSignal::new(false),
        board_tick: RwSignal::new(0),
        progress: RwSignal::new(Vec::new()),
        studies_load: Latest::new(),
        chapters_load: Latest::new(),
    };
    page.reload_studies();
    // The chapters and progress shown belong to the study open: another one
    // starts from nothing, the same one again reloads.
    Effect::new(move |before: Option<Option<String>>| {
        let id = study_id.get();
        if before.is_some_and(|before| before != id) {
            page.chapters.set(Vec::new());
            page.progress.set(Vec::new());
            page.active_chapter.set(None);
            page.typed_notes.set(None);
        }
        page.load_chapters();
        id
    });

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
        let ticket = self.studies_load.ticket();
        self.tasks.spawn(async move {
            let answer = api::list_studies().await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(list) => studies.set(list),
                Err(error) => message.set(error),
            }
        });
    }

    /// Takes a study a write returned: it replaces the list's row at once, and
    /// the list is read again, so a list sent before the write cannot bring
    /// the old row back.
    fn adopt(self, updated: Study) {
        adopt_study(self.studies, updated);
        self.reload_studies();
    }

    /// Opens a study a write made (a copy, a draft), and says so with `done`,
    /// a message naming its title.
    fn open_new(self, study: Study, done: &'static str) {
        let said = i18n::tf(
            &self.ctx.settings.language.get_untracked(),
            done,
            &[("title", study.title.clone())],
        );
        self.study_id.set(Some(study.id.clone()));
        self.adopt(study);
        self.ctx.shell.status.set(said);
    }

    /// Copies the open study to a new draft, which opens.
    fn copy_open_study(self) {
        let Some(id) = self.study_id.get_untracked() else {
            return;
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::copy_study(&id).await {
                Ok(copy) => self.open_new(copy, "study.copied"),
                Err(error) => self.ctx.shell.status.set(error),
            }
        });
    }

    /// Loads the open study's chapters and progress.
    fn load_chapters(self) {
        let Page {
            tasks,
            chapters,
            active_chapter,
            active_board,
            progress,
            chapters_load,
            ..
        } = self;
        let message = self.ctx.shell.status;
        let Some(study_id) = self.study_id.get_untracked() else {
            return;
        };
        let ticket = chapters_load.ticket();
        let study_for_progress = study_id.clone();
        tasks.spawn(async move {
            if let Ok(rows) = api::study_progress(&study_for_progress).await
                && ticket.current()
            {
                progress.set(rows);
            }
        });
        tasks.spawn(async move {
            let answer = api::list_chapters(&study_id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(list) => take_chapters(
                    list,
                    api::last_chapter(&study_id).as_deref(),
                    chapters,
                    active_chapter,
                    active_board,
                ),
                Err(error) => message.set(error),
            }
        });
    }

    /// A chapter write landed: reload the chapters while its study is open,
    /// or say why it failed.
    fn reload_after(self, study_id: String, result: Result<(), String>) {
        match result {
            Ok(_) if self.study_id.get_untracked() == Some(study_id) => self.load_chapters(),
            Ok(_) => {}
            Err(error) => self.ctx.shell.status.set(error),
        }
    }

    /// The open study's `field`, as the server last gave it. A memo of its
    /// own: an answer that changes another field leaves an input showing this
    /// one alone, rather than putting the stored text back over a typed one.
    fn field<T>(self, field: impl Fn(&Study) -> T + Send + Sync + 'static) -> Memo<T>
    where
        T: Default + PartialEq + Send + Sync + 'static,
    {
        let Page {
            studies, study_id, ..
        } = self;
        Memo::new(move |_| {
            study_id.with(|id| {
                studies.with(|list| open_in(list, id.as_deref()).map(&field).unwrap_or_default())
            })
        })
    }

    /// Whether the open study refuses changes to its fields, chapters and
    /// notes, and publishing: it is published, or locked.
    fn frozen(self, published: bool) -> impl Fn() -> bool + Copy + Send + Sync + 'static {
        let locked = self.locked;
        move || published || locked.get()
    }

    /// A published study, or a locked board, takes no notes: the server refuses them.
    fn notes_locked(self) -> bool {
        let Page { shown, board, .. } = self;
        shown.with(|s| s.as_ref().is_some_and(|(_, published)| *published))
            || board.with(|b| {
                b.as_ref()
                    .is_some_and(|b| b.mutability == "locked" || b.lifecycle == "published")
            })
    }
}

/// The left column: every study, and a button that starts one.
fn rail(page: Page) -> impl IntoView {
    let Page {
        studies, study_id, ..
    } = page;
    let message = page.ctx.shell.status;
    let t = move |key: &'static str| page.t(key);
    view! {
        <aside class="study-list">
            <h3>{move || t("study.studies")}</h3>
            <div class="study-create">
                <button
                    class="study-new"
                    on:click=move |_| {
                        let (title, chapter) = (t("study.new_title"), t("study.first_chapter"));
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            match api::create_study(title, "").await {
                                Ok(study) => {
                                    // It opens with the chapter it needs to be worked in.
                                    if let Err(error) = api::create_chapter(&study.id, chapter, "").await {
                                        message.set(error);
                                    }
                                    study_id.set(Some(study.id.clone()));
                                    page.adopt(study);
                                }
                                Err(error) => message.set(error),
                            }
                        });
                    }
                >
                    {move || t("study.new")}
                </button>
            </div>
            {import::panel(page)}
            <ul class="study-rows">
                {move || studies.get().into_iter().map(|study| {
                    let id = study.id.clone();
                    let title = study.title.clone();
                    let selected = move || study_id.get().as_deref() == Some(id.as_str());
                    view! {
                        <li
                            class="study-row"
                            class:selected=selected
                            on:click={
                                let id = study.id.clone();
                                move |_| study_id.set(Some(id.clone()))
                            }
                        >
                            <span class="study-row-title">{title.clone()}</span>
                            <span class="study-row-state" data-locked=study.locked.to_string()>
                                {
                                    let (published, version, locked) =
                                        (study.lifecycle == "published", study.current_version, study.locked);
                                    move || row_state(&page.ctx.settings.language.get(), published, version, locked)
                                }
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </aside>
    }
}

/// A study's state in the list: " v2" or " draft", and " · locked".
fn row_state(language: &str, published: bool, version: i64, locked: bool) -> String {
    let mut state = if published {
        i18n::tf(
            language,
            "study.version",
            &[("version", version.to_string())],
        )
    } else {
        i18n::t(language, "study.draft").to_owned()
    };
    if locked {
        state = format!("{state} · {}", i18n::t(language, "study.locked"));
    }
    format!(" {state}")
}

/// Takes a chapters list the server sent. It changes nothing the person chose
/// or typed: the chapter and board on screen stay while the study has them,
/// each is set only when it changes (the columns are drawn from the chapter,
/// the board on screen from the board), and typed notes are not given to it.
fn take_chapters(
    list: Vec<Chapter>,
    remembered: Option<&str>,
    chapters: RwSignal<Vec<Chapter>>,
    active_chapter: RwSignal<Option<String>>,
    active_board: RwSignal<Option<String>>,
) {
    let chosen = reselect(
        &list,
        active_chapter.get_untracked().as_deref(),
        remembered,
        active_board.get_untracked().as_deref(),
    );
    let chapter = chosen.as_ref().map(|(chapter, _)| chapter.clone());
    active_chapter.maybe_update(|shown| replace(shown, chapter));
    if let Some((_, board)) = chosen {
        active_board.maybe_update(|shown| replace(shown, Some(board)));
    }
    chapters.set(list);
}

/// The server took `text` as `chapter`'s notes: the row holds it at once, and
/// typed notes that are that text give way to the row, so a later load shows
/// a newer version saved elsewhere rather than hiding it under an old typed
/// copy that a second Save would write back. Text typed while the save was
/// out is newer than it and stays.
fn take_saved_notes(
    chapters: RwSignal<Vec<Chapter>>,
    typed_notes: RwSignal<Option<(String, String)>>,
    chapter: &str,
    text: String,
) {
    typed_notes.maybe_update(|typed| {
        let saved = typed
            .as_ref()
            .is_some_and(|(id, typed)| id == chapter && *typed == text);
        if saved {
            *typed = None;
        }
        saved
    });
    chapters.maybe_update(|list| match list.iter_mut().find(|c| c.id == chapter) {
        Some(row) => replace(&mut row.notes_md, text),
        None => false,
    });
}

/// After a chapters load, the chapter to show and its board: the chapter on
/// screen while the study still has it, else the one last opened here, else
/// the first; and the board on screen while that chapter still shows it, else
/// the chapter's first. None when the study has no chapters.
fn reselect(
    list: &[Chapter],
    chapter: Option<&str>,
    remembered: Option<&str>,
    board: Option<&str>,
) -> Option<(String, String)> {
    let find = |id: Option<&str>| list.iter().find(|c| Some(c.id.as_str()) == id);
    let (kept, chosen) = match find(chapter) {
        Some(same) => (true, same),
        None => (false, find(remembered).or(list.first())?),
    };
    let board = board
        .filter(|board| {
            kept && (chosen.board_ids().iter().any(|id| id == board)
                || chosen.primary_board_id == **board)
        })
        .map_or_else(|| first_board(chosen), str::to_owned);
    Some((chosen.id.clone(), board))
}

/// Puts `next` in `slot`, and says whether that changed it.
fn replace<T: PartialEq>(slot: &mut T, next: T) -> bool {
    let changed = *slot != next;
    *slot = next;
    changed
}

/// The notes the editor shows for `chapter`: what the person typed into it,
/// else what the server holds.
fn notes_for(
    typed_notes: RwSignal<Option<(String, String)>>,
    chapters: RwSignal<Vec<Chapter>>,
    chapter: &str,
) -> String {
    typed_notes.with(|typed| match typed {
        Some((id, text)) if id == chapter => text.clone(),
        _ => chapters.with(|list| {
            list.iter()
                .find(|c| c.id == chapter)
                .map(|c| c.notes_md.clone())
                .unwrap_or_default()
        }),
    })
}

/// The board a chapter opens on: its first listed board, else its primary.
fn first_board(chapter: &Chapter) -> String {
    chapter
        .board_ids()
        .into_iter()
        .next()
        .unwrap_or_else(|| chapter.primary_board_id.clone())
}

/// The study `id` names in `list`, if it lists it.
fn open_in<'a>(list: &'a [Study], id: Option<&str>) -> Option<&'a Study> {
    list.iter().find(|s| Some(s.id.as_str()) == id)
}

/// The open study's id and whether it is published. The columns are built
/// from it, so they are rebuilt only when the study or its lifecycle changes:
/// a rebuild restarts the board and a practice run, and an edited title,
/// description or tag list is already on screen.
fn shown(
    studies: RwSignal<Vec<Study>>,
    study_id: RwSignal<Option<String>>,
) -> Memo<Option<(String, bool)>> {
    Memo::new(move |_| {
        study_id.with(|id| {
            studies.with(|list| {
                open_in(list, id.as_deref()).map(|s| (s.id.clone(), s.lifecycle == "published"))
            })
        })
    })
}

/// Takes a study the server returned into the list, in place of its old row.
fn adopt_study(studies: RwSignal<Vec<Study>>, updated: Study) {
    studies.update(|list| match list.iter_mut().find(|s| s.id == updated.id) {
        Some(row) => *row = updated,
        None => list.push(updated),
    });
}

/// Takes a progress write that landed on one board of a chapter, if its study
/// is still the one open: the list holds the open study's rows. `change`
/// edits the board's row, or a new one when it has none.
fn record_progress(
    progress: RwSignal<Vec<StudyProgress>>,
    study_id: RwSignal<Option<String>>,
    study: &str,
    (chapter, board): (&str, &str),
    change: impl FnOnce(&mut StudyProgress),
) {
    if study_id.get_untracked().as_deref() != Some(study) {
        return;
    }
    progress.update(|rows| {
        let at = rows
            .iter()
            .position(|row| row.chapter_id == chapter && row.board_id == board)
            .unwrap_or_else(|| {
                rows.push(StudyProgress {
                    study_id: study.to_owned(),
                    chapter_id: chapter.to_owned(),
                    board_id: board.to_owned(),
                    user: String::new(),
                    completed: false,
                    attempts: 0,
                    score: None,
                    hints: 0,
                    mastery: None,
                    last_seen: 0,
                });
                rows.len() - 1
            });
        change(&mut rows[at]);
    });
}

/// Whether `chapter` is done: any of its boards is.
fn chapter_done(progress: &[StudyProgress], chapter: &str) -> bool {
    progress
        .iter()
        .any(|row| row.chapter_id == chapter && row.completed)
}

/// How many of `chapters` are ticked done. Progress rows of chapters no longer
/// in the study, or a chapter ticked on two boards, count once at most.
fn chapters_done(chapters: &[Chapter], progress: &[StudyProgress]) -> usize {
    chapters
        .iter()
        .filter(|chapter| chapter_done(progress, &chapter.id))
        .count()
}

/// The chapter's last practice score, from the board practised most recently.
fn chapter_score(progress: &[StudyProgress], chapter: &str) -> Option<f64> {
    progress
        .iter()
        .filter(|row| row.chapter_id == chapter && row.score.is_some())
        .max_by_key(|row| row.last_seen)
        .and_then(|row| row.score)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(id: &str) -> Chapter {
        Chapter {
            id: id.to_owned(),
            board_ids_json: "[]".to_owned(),
            ..Default::default()
        }
    }

    fn study(id: &str) -> Study {
        Study {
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
            let study_id = RwSignal::new(Some("a".to_owned()));
            let shown = shown(studies, study_id);
            // Counts the builds of a column that renders the open study.
            let builds = StoredValue::new(0);
            let column = Memo::new(move |_| {
                shown.get();
                builds.update_value(|n| *n += 1);
            });
            column.get();

            let tagged = Study {
                tags_json: r#"["endgame"]"#.to_owned(),
                ..study("a")
            };
            adopt_study(studies, tagged.clone());
            column.get();
            assert_eq!(builds.get_value(), 1, "a tag edit keeps the columns");
            assert_eq!(studies.get_untracked()[0].tags_json, tagged.tags_json);

            let published = Study {
                lifecycle: "published".to_owned(),
                ..tagged
            };
            adopt_study(studies, published);
            column.get();
            assert_eq!(builds.get_value(), 2, "publishing rebuilds them");

            let renamed = Study {
                title: "renamed".to_owned(),
                ..study("b")
            };
            adopt_study(studies, renamed);
            column.get();
            assert_eq!(builds.get_value(), 2, "another study's edit keeps them");
            assert_eq!(shown.get_untracked(), Some(("a".to_owned(), true)));
            assert_eq!(studies.get_untracked()[1].title, "renamed");

            adopt_study(studies, study("new"));
            study_id.set(Some("new".to_owned()));
            assert_eq!(shown.get_untracked(), Some(("new".to_owned(), false)));
        });
    }

    #[test]
    fn a_progress_answer_applies_only_to_the_study_still_open() {
        Owner::new().with(|| {
            let progress = RwSignal::new(Vec::new());
            let study_id = RwSignal::new(Some("b".to_owned()));
            record_progress(progress, study_id, "a", ("a1", "x"), |r| r.completed = true);
            assert!(progress.get_untracked().is_empty(), "study a was left");
            record_progress(progress, study_id, "b", ("b1", "x"), |r| r.completed = true);
            assert!(chapter_done(&progress.get_untracked(), "b1"));
            record_progress(progress, study_id, "b", ("b1", "x"), |r| {
                r.completed = false
            });
            let rows = progress.get_untracked();
            assert_eq!(rows.len(), 1);
            assert!(!chapter_done(&rows, "b1"));
        });
    }

    fn row(
        chapter: &str,
        board: &str,
        completed: bool,
        score: Option<f64>,
        last_seen: i64,
    ) -> StudyProgress {
        StudyProgress {
            study_id: "s".into(),
            chapter_id: chapter.into(),
            board_id: board.into(),
            user: "you".into(),
            completed,
            attempts: 1,
            score,
            hints: 0,
            mastery: None,
            last_seen,
        }
    }

    #[test]
    fn a_chapter_shows_the_score_of_its_board_practised_last() {
        let rows = [
            row("a", "a1", true, Some(0.5), 10),
            row("a", "a2", true, Some(1.0), 20),
            row("a", "a3", true, None, 30),
            row("b", "b1", false, None, 5),
        ];
        assert_eq!(chapter_score(&rows, "a"), Some(1.0));
        assert_eq!(chapter_score(&rows, "b"), None);
    }

    fn chapter_with(id: &str, boards: &[&str], notes: &str) -> Chapter {
        Chapter {
            id: id.to_owned(),
            board_ids_json: serde_json::to_string(boards).unwrap(),
            primary_board_id: boards.first().copied().unwrap_or_default().to_owned(),
            notes_md: notes.to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn a_chapters_load_keeps_the_chapter_and_board_on_screen() {
        let pair = |chapter: &str, board: &str| Some((chapter.to_owned(), board.to_owned()));
        let list = [
            chapter_with("a", &["a1", "a2"], ""),
            chapter_with("b", &["b1"], ""),
        ];
        assert_eq!(
            reselect(&list, Some("a"), None, Some("a2")),
            pair("a", "a2")
        );
        assert_eq!(
            reselect(&list, Some("a"), Some("b"), Some("b1")),
            pair("a", "a1"),
            "a board of another chapter is not this one's"
        );
        let a_lost_a2 = [
            chapter_with("a", &["a1"], ""),
            chapter_with("b", &["b1"], ""),
        ];
        assert_eq!(
            reselect(&a_lost_a2, Some("a"), None, Some("a2")),
            pair("a", "a1")
        );
        let a_deleted = [
            chapter_with("b", &["b1"], ""),
            chapter_with("c", &["c1"], ""),
        ];
        assert_eq!(
            reselect(&a_deleted, Some("a"), Some("c"), Some("a2")),
            pair("c", "c1")
        );
        assert_eq!(
            reselect(&a_deleted, None, None, Some("a2")),
            pair("b", "b1")
        );
        assert_eq!(reselect(&[], Some("a"), None, Some("a2")), None);
    }

    #[test]
    fn typed_notes_outlive_a_chapters_load_that_answers_late() {
        Owner::new().with(|| {
            let chapters = RwSignal::new(vec![
                chapter_with("a", &["a1", "a2"], "old"),
                chapter_with("b", &["b1"], "b's"),
            ]);
            let active_chapter = RwSignal::new(Some("a".to_owned()));
            let active_board = RwSignal::new(Some("a2".to_owned()));
            let typed_notes = RwSignal::new(Some(("a".to_owned(), "## New".to_owned())));
            // A load sent before the notes were typed (the reload after "Set
            // primary") answers now, carrying the old notes.
            let late = chapters.get_untracked();
            take_chapters(late, None, chapters, active_chapter, active_board);
            assert_eq!(notes_for(typed_notes, chapters, "a"), "## New");
            assert_eq!(
                notes_for(typed_notes, chapters, "b"),
                "b's",
                "typed into a, not b"
            );
            assert_eq!(
                (active_chapter.get_untracked(), active_board.get_untracked()),
                (Some("a".to_owned()), Some("a2".to_owned())),
                "the chapter and board on screen stay"
            );
        });
    }

    #[test]
    fn saved_notes_give_way_to_a_version_saved_later_elsewhere() {
        Owner::new().with(|| {
            let chapters = RwSignal::new(vec![
                chapter_with("a", &["a1", "a2"], "old"),
                chapter_with("b", &["b1"], "b's"),
            ]);
            let active_chapter = RwSignal::new(Some("a".to_owned()));
            let active_board = RwSignal::new(Some("a2".to_owned()));
            let typed_notes = RwSignal::new(Some(("a".to_owned(), "A".to_owned())));
            take_saved_notes(chapters, typed_notes, "a", "A".to_owned());
            assert_eq!(
                notes_for(typed_notes, chapters, "a"),
                "A",
                "what was saved stays"
            );

            // Another window saves "B"; this one's next load shows it.
            let later = vec![
                chapter_with("a", &["a1", "a2"], "B"),
                chapter_with("b", &["b1"], "b's"),
            ];
            take_chapters(later, None, chapters, active_chapter, active_board);
            assert_eq!(notes_for(typed_notes, chapters, "a"), "B");

            // Typed on while the save was out: the newer text stays, and the
            // chapter holds what was saved for when it is chosen again.
            typed_notes.set(Some(("a".to_owned(), "B, and more".to_owned())));
            take_saved_notes(chapters, typed_notes, "a", "B,".to_owned());
            assert_eq!(notes_for(typed_notes, chapters, "a"), "B, and more");
            typed_notes.set(None);
            assert_eq!(notes_for(typed_notes, chapters, "a"), "B,");
        });
    }

    #[test]
    fn done_counts_each_chapter_still_in_the_study_once() {
        let chapters = [chapter("a"), chapter("b")];
        let progress = [
            row("a", "a1", true, None, 0),
            row("a", "a2", true, None, 0),
            row("b", "b1", false, None, 0),
            row("deleted", "d1", true, None, 0),
        ];
        assert_eq!(chapters_done(&chapters, &progress), 1);
    }
}
