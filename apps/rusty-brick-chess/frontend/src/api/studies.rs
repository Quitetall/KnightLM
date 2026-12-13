//! Studies, chapters, progress and comparison.

use super::*;

pub use rbc_wire::{
    BoardDiff, Chapter, DiffReport, Study, StudyImported, StudyProgress, StudyVersion,
    StudyVersionSummary,
};
use rbc_wire::{
    BranchStudy, CompareMarkdown, CompareQuery, CompareScope, CreateChapter, CreateStudy,
    ImportStudyPgn, LockStudy, NewChapterBoard, PracticeRun, PrimaryBoard, ProgressQuery,
    PublishStudy, ReorderChapters, ScopeState, SetProgress, UpdateChapter, UpdateStudy,
};

/// Progress rows are kept under this user, so changing it loses sight of the
/// saved ones.
const PROGRESS_USER: &str = "you";

pub async fn list_studies() -> Result<Vec<Study>, String> {
    get("/api/studies").json().await
}

pub async fn create_study(title: &str, description_md: &str) -> Result<Study, String> {
    let body = CreateStudy {
        title: title.into(),
        description_md: description_md.into(),
    };
    post("/api/studies", &body).json().await
}

pub async fn list_chapters(study_id: &str) -> Result<Vec<Chapter>, String> {
    get(&format!("/api/studies/{study_id}/chapters"))
        .json()
        .await
}

pub async fn create_chapter(study_id: &str, title: &str, start_fen: &str) -> Result<(), String> {
    let body = CreateChapter {
        title: title.into(),
        start_fen: Some(start_fen.into()),
        notes_md: String::new(),
    };
    post(&format!("/api/studies/{study_id}/chapters"), &body)
        .done()
        .await
}

/// Duplicate a chapter; the boards are shared, so an edit shows in both.
pub async fn duplicate_chapter(study_id: &str, chapter_id: &str) -> Result<(), String> {
    post_empty(&format!(
        "/api/studies/{study_id}/chapters/{chapter_id}/duplicate"
    ))
    .done()
    .await
}

/// Delete a chapter; its boards stay in the database.
pub async fn delete_chapter(study_id: &str, chapter_id: &str) -> Result<(), String> {
    delete(&format!("/api/studies/{study_id}/chapters/{chapter_id}"))
        .done()
        .await
}

/// Save a chapter's markdown notes, or its title.
pub async fn update_chapter(
    study_id: &str,
    chapter_id: &str,
    title: Option<&str>,
    notes_md: Option<&str>,
) -> Result<(), String> {
    let body = UpdateChapter {
        title: title.map(str::to_owned),
        notes_md: notes_md.map(str::to_owned),
    };
    put(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}"),
        &body,
    )
    .done()
    .await
}

/// The full chapter order, as ids.
pub async fn reorder_chapters(study_id: &str, chapter_ids: &[String]) -> Result<(), String> {
    let body = ReorderChapters {
        chapter_ids: chapter_ids.to_vec(),
    };
    post(&format!("/api/studies/{study_id}/chapters/reorder"), &body)
        .done()
        .await
}

/// A new board inside a chapter, which joins the strip.
pub async fn add_chapter_board(
    study_id: &str,
    chapter_id: &str,
    title: &str,
    fen: Option<&str>,
) -> Result<(), String> {
    let body = NewChapterBoard {
        title: Some(title.into()),
        fen: fen.map(str::to_owned),
        content_json: None,
    };
    post(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}/boards"),
        &body,
    )
    .done()
    .await
}

/// Make one board of a chapter its primary.
pub async fn set_chapter_primary(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
) -> Result<(), String> {
    let body = PrimaryBoard {
        board_id: board_id.into(),
    };
    post(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}/primary"),
        &body,
    )
    .done()
    .await
}

/// Change a study's own fields.
pub async fn update_study(
    study_id: &str,
    title: Option<&str>,
    description_md: Option<&str>,
) -> Result<Study, String> {
    let body = UpdateStudy {
        title: title.map(str::to_owned),
        description_md: description_md.map(str::to_owned),
        tags: None,
    };
    put(&format!("/api/studies/{study_id}"), &body).json().await
}

/// Replace a study's tags.
pub async fn update_study_tags(study_id: &str, tags: &[String]) -> Result<Study, String> {
    let body = UpdateStudy {
        tags: Some(tags.to_vec()),
        ..UpdateStudy::default()
    };
    put(&format!("/api/studies/{study_id}"), &body).json().await
}

pub async fn publish_study(study_id: &str, expected_version: i64) -> Result<StudyVersion, String> {
    post(
        &format!("/api/studies/{study_id}/publish"),
        &PublishStudy { expected_version },
    )
    .json()
    .await
}

/// A new draft with copies of the study's chapters and boards.
pub async fn copy_study(study_id: &str) -> Result<Study, String> {
    post_empty(&format!("/api/studies/{study_id}/copy"))
        .json()
        .await
}

/// The versions a study has published, oldest first.
pub async fn study_versions(study_id: &str) -> Result<Vec<StudyVersionSummary>, String> {
    get(&format!("/api/studies/{study_id}/versions"))
        .json()
        .await
}

/// A new draft from published version `version`.
pub async fn branch_study(study_id: &str, version: i64) -> Result<Study, String> {
    let body = BranchStudy {
        version: Some(version),
    };
    post(&format!("/api/studies/{study_id}/branch"), &body)
        .json()
        .await
}

/// A published study back to a draft, to publish its next version.
pub async fn reopen_study(study_id: &str) -> Result<Study, String> {
    post_empty(&format!("/api/studies/{study_id}/reopen"))
        .json()
        .await
}

pub async fn lock_study(study_id: &str, locked: bool) -> Result<Study, String> {
    let body = LockStudy {
        locked: Some(locked),
    };
    post(&format!("/api/studies/{study_id}/lock"), &body)
        .json()
        .await
}

/// Delete a study with its chapters, versions, progress and the boards only it uses.
pub async fn delete_study(study_id: &str) -> Result<(), String> {
    delete(&format!("/api/studies/{study_id}")).done().await
}

/// The study as a `.rbcstudy` document.
pub async fn study_bundle(study_id: &str) -> Result<String, String> {
    get(&format!("/api/studies/{study_id}/bundle")).text().await
}

/// The study as PGN, one game per chapter board.
pub async fn study_pgn(study_id: &str) -> Result<String, String> {
    get(&format!("/api/studies/{study_id}/pgn")).text().await
}

/// A new study from a `.rbcstudy` document.
pub async fn import_study_bundle(bundle: &serde_json::Value) -> Result<StudyImported, String> {
    post("/api/studies/import", bundle).json().await
}

/// A new study from PGN, one chapter per game.
pub async fn import_study_pgn(pgn: &str, title: Option<&str>) -> Result<StudyImported, String> {
    let body = ImportStudyPgn {
        pgn: pgn.to_owned(),
        title: title.map(str::to_owned),
    };
    post("/api/studies/import-pgn", &body).json().await
}

/// Remember the chapter last opened in a study.
///
/// Kept in the browser rather than the database: it is a personal cursor, not
/// something another reader of the same study should see.
pub fn remember_chapter(study_id: &str, chapter_id: &str) {
    crate::store::set(&chapter_key(study_id), chapter_id);
}

pub fn last_chapter(study_id: &str) -> Option<String> {
    crate::store::get(&chapter_key(study_id))
}

fn chapter_key(study_id: &str) -> String {
    format!("rbc.study.{study_id}.chapter")
}

pub async fn study_progress(study_id: &str) -> Result<Vec<StudyProgress>, String> {
    let query = ProgressQuery {
        user: PROGRESS_USER.into(),
    };
    get_with(&format!("/api/studies/{study_id}/progress"), &query)
        .json()
        .await
}

pub async fn set_study_progress(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
    completed: bool,
) -> Result<(), String> {
    let body = SetProgress {
        chapter_id: chapter_id.into(),
        board_id: board_id.into(),
        user: PROGRESS_USER.into(),
        completed,
        attempts: None,
        score: None,
        hints: None,
        mastery: None,
    };
    put(&format!("/api/studies/{study_id}/progress"), &body)
        .done()
        .await
}

/// A finished practice run on one board: the moves to find, those missed at
/// the first try, and the hints taken.
pub async fn record_practice(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
    (moves, missed, hints): (u32, u32, u32),
) -> Result<StudyProgress, String> {
    let body = PracticeRun {
        chapter_id: chapter_id.into(),
        board_id: board_id.into(),
        user: PROGRESS_USER.into(),
        moves,
        missed,
        hints,
    };
    post(&format!("/api/studies/{study_id}/practice"), &body)
        .json()
        .await
}

/// The studies currently being compared, if any.
pub async fn compare_scope() -> Result<Option<CompareScope>, String> {
    let state: ScopeState = get("/api/compare/scope").json().await?;
    Ok(state.scope)
}

/// Compare these two studies from now on: the assistant sees the scope too.
pub async fn set_compare_scope(left: &str, right: &str) -> Result<(), String> {
    let body = CompareScope {
        left: left.into(),
        right: right.into(),
    };
    put("/api/compare/scope", &body).done().await
}

pub async fn clear_compare_scope() -> Result<(), String> {
    delete("/api/compare/scope").done().await
}

pub(super) fn compare_query(left: &str, right: &str, format: Option<&str>) -> CompareQuery {
    CompareQuery {
        left: left.into(),
        right: right.into(),
        user: Some(PROGRESS_USER.into()),
        format: format.map(str::to_owned),
    }
}

/// The structural diff of two studies.
pub async fn compare(left: &str, right: &str) -> Result<DiffReport, String> {
    get_with("/api/compare", &compare_query(left, right, None))
        .json()
        .await
}

/// The same comparison as Markdown, for pasting into a review.
pub async fn compare_markdown(left: &str, right: &str) -> Result<String, String> {
    let query = compare_query(left, right, Some(CompareQuery::MARKDOWN));
    let reply: CompareMarkdown = get_with("/api/compare", &query).json().await?;
    Ok(reply.markdown)
}
