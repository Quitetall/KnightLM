//! Studies, chapters, progress and comparison.

use super::*;

impl StudyInfo {
    /// The tags as a comma-separated line, which is how the editor shows them.
    pub fn tags_text(&self) -> String {
        serde_json::from_str::<Vec<String>>(&self.tags_json)
            .map(|tags| tags.join(", "))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyInfo {
    pub id: String,
    pub title: String,
    pub description_md: String,
    pub lifecycle: String,
    pub current_version: i64,
    pub tags_json: String,
    pub updated: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChapterInfo {
    pub id: String,
    pub title: String,
    pub primary_board_id: String,
    pub board_ids_json: String,
    pub notes_md: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyVersionInfo {
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyProgressInfo {
    pub chapter_id: String,
    pub completed: bool,
}

/// Progress rows are kept under this user, so changing it loses sight of the
/// saved ones.
const PROGRESS_USER: &str = "you";

pub async fn list_studies() -> Result<Vec<StudyInfo>, String> {
    get("/api/studies").json().await
}

pub async fn create_study(title: &str, description_md: &str) -> Result<StudyInfo, String> {
    post(
        "/api/studies",
        &json!({ "title": title, "description_md": description_md }),
    )
    .json()
    .await
}

pub async fn list_chapters(study_id: &str) -> Result<Vec<ChapterInfo>, String> {
    get(&format!("/api/studies/{study_id}/chapters"))
        .json()
        .await
}

pub async fn create_chapter(study_id: &str, title: &str, start_fen: &str) -> Result<Value, String> {
    post(
        &format!("/api/studies/{study_id}/chapters"),
        &json!({ "title": title, "start_fen": start_fen }),
    )
    .json()
    .await
}

/// Duplicate a chapter; the boards are shared, so an edit shows in both.
pub async fn duplicate_chapter(study_id: &str, chapter_id: &str) -> Result<Value, String> {
    post_empty(&format!(
        "/api/studies/{study_id}/chapters/{chapter_id}/duplicate"
    ))
    .json()
    .await
}

/// Delete a chapter; its boards stay in the database.
pub async fn delete_chapter(study_id: &str, chapter_id: &str) -> Result<Value, String> {
    delete(&format!("/api/studies/{study_id}/chapters/{chapter_id}"))
        .json()
        .await
}

/// Save a chapter's markdown notes, or its title.
pub async fn update_chapter(
    study_id: &str,
    chapter_id: &str,
    title: Option<&str>,
    notes_md: Option<&str>,
) -> Result<Value, String> {
    let mut body = serde_json::Map::new();
    if let Some(title) = title {
        body.insert("title".into(), json!(title));
    }
    if let Some(notes) = notes_md {
        body.insert("notes_md".into(), json!(notes));
    }
    put(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}"),
        &body,
    )
    .json()
    .await
}

/// The full chapter order, as ids.
pub async fn reorder_chapters(study_id: &str, chapter_ids: &[String]) -> Result<Value, String> {
    post(
        &format!("/api/studies/{study_id}/chapters/reorder"),
        &json!({ "chapter_ids": chapter_ids }),
    )
    .json()
    .await
}

/// A new board inside a chapter, which joins the strip.
pub async fn add_chapter_board(
    study_id: &str,
    chapter_id: &str,
    title: &str,
    fen: Option<&str>,
) -> Result<Value, String> {
    let mut body = json!({ "title": title });
    if let Some(fen) = fen {
        body["fen"] = json!(fen);
    }
    post(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}/boards"),
        &body,
    )
    .json()
    .await
}

/// Make one board of a chapter its primary.
pub async fn set_chapter_primary(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
) -> Result<Value, String> {
    post(
        &format!("/api/studies/{study_id}/chapters/{chapter_id}/primary"),
        &json!({ "board_id": board_id }),
    )
    .json()
    .await
}

/// Change a study's own fields.
pub async fn update_study(
    study_id: &str,
    title: Option<&str>,
    description_md: Option<&str>,
) -> Result<StudyInfo, String> {
    let mut body = serde_json::Map::new();
    if let Some(title) = title {
        body.insert("title".into(), json!(title));
    }
    if let Some(description) = description_md {
        body.insert("description_md".into(), json!(description));
    }
    put(&format!("/api/studies/{study_id}"), &body).json().await
}

/// Replace a study's tags.
pub async fn update_study_tags(study_id: &str, tags: &[String]) -> Result<StudyInfo, String> {
    put(
        &format!("/api/studies/{study_id}"),
        &json!({ "tags": tags }),
    )
    .json()
    .await
}

pub async fn publish_study(
    study_id: &str,
    expected_version: i64,
) -> Result<StudyVersionInfo, String> {
    post(
        &format!("/api/studies/{study_id}/publish"),
        &json!({ "expected_version": expected_version }),
    )
    .json()
    .await
}

#[expect(dead_code, reason = "the Study page has no Copy button yet")]
pub async fn copy_study(study_id: &str) -> Result<StudyInfo, String> {
    post_empty(&format!("/api/studies/{study_id}/copy"))
        .json()
        .await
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

pub async fn study_progress(study_id: &str) -> Result<Vec<StudyProgressInfo>, String> {
    get(&format!(
        "/api/studies/{study_id}/progress?user={PROGRESS_USER}"
    ))
    .json()
    .await
}

pub async fn set_study_progress(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
    completed: bool,
) -> Result<(), String> {
    let body = json!({
        "chapter_id": chapter_id,
        "board_id": board_id,
        "user": PROGRESS_USER,
        "completed": completed,
    });
    put(&format!("/api/studies/{study_id}/progress"), &body)
        .done()
        .await
}

/// The studies currently being compared, if any.
pub async fn compare_scope() -> Result<Value, String> {
    get("/api/compare/scope").json().await
}

/// Compare these two studies from now on: the assistant sees the scope too.
pub async fn set_compare_scope(left: &str, right: &str) -> Result<Value, String> {
    put(
        "/api/compare/scope",
        &json!({ "left": left, "right": right }),
    )
    .json()
    .await
}

pub async fn clear_compare_scope() -> Result<Value, String> {
    delete("/api/compare/scope").json().await
}

fn compare_url(left: &str, right: &str) -> String {
    format!(
        "/api/compare?left={}&right={}&user={PROGRESS_USER}",
        encode(left),
        encode(right)
    )
}

/// The structural diff of two studies.
pub async fn compare(left: &str, right: &str) -> Result<Value, String> {
    get(&compare_url(left, right)).json().await
}

/// The same comparison as Markdown, for pasting into a review.
pub async fn compare_markdown(left: &str, right: &str) -> Result<String, String> {
    let value: Value = get(&format!("{}&format=markdown", compare_url(left, right)))
        .json()
        .await?;
    Ok(value["markdown"].as_str().unwrap_or_default().to_owned())
}
