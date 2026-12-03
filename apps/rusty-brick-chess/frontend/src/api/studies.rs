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
    pub metadata_json: String,
    pub created: i64,
    pub updated: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChapterInfo {
    pub id: String,
    pub study_id: String,
    pub ordinal: i64,
    pub title: String,
    pub primary_board_id: String,
    pub board_ids_json: String,
    pub notes_md: String,
    pub metadata_json: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyVersionInfo {
    pub id: String,
    pub study_id: String,
    pub version: i64,
    pub bundle_json: String,
    pub provenance: Option<String>,
    pub created: i64,
    pub published: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyProgressInfo {
    pub study_id: String,
    pub chapter_id: String,
    pub board_id: String,
    pub user: String,
    pub completed: bool,
    pub attempts: i64,
    pub score: Option<f64>,
    pub hints: i64,
    pub mastery: Option<f64>,
    pub last_seen: i64,
}

pub async fn list_studies() -> Result<Vec<StudyInfo>, String> {
    json_or_error(
        Request::get("/api/studies")
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn create_study(title: &str, description_md: &str) -> Result<StudyInfo, String> {
    let resp = Request::post("/api/studies")
        .json(&serde_json::json!({"title": title, "description_md": description_md}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn list_chapters(study_id: &str) -> Result<Vec<ChapterInfo>, String> {
    json_or_error(
        Request::get(&format!("/api/studies/{study_id}/chapters"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn create_chapter(
    study_id: &str,
    title: &str,
    start_fen: &str,
) -> Result<serde_json::Value, String> {
    let resp = Request::post(&format!("/api/studies/{study_id}/chapters"))
        .json(&serde_json::json!({"title": title, "start_fen": start_fen}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Duplicate a chapter; the boards are shared, so an edit shows in both.
pub async fn duplicate_chapter(
    study_id: &str,
    chapter_id: &str,
) -> Result<serde_json::Value, String> {
    json_or_error(
        Request::post(&format!(
            "/api/studies/{study_id}/chapters/{chapter_id}/duplicate"
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?,
    )
    .await
}

/// Delete a chapter; its boards stay in the database.
pub async fn delete_chapter(study_id: &str, chapter_id: &str) -> Result<serde_json::Value, String> {
    json_or_error(
        Request::delete(&format!("/api/studies/{study_id}/chapters/{chapter_id}"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

/// Save a chapter's markdown notes, or its title.
pub async fn update_chapter(
    study_id: &str,
    chapter_id: &str,
    title: Option<&str>,
    notes_md: Option<&str>,
) -> Result<serde_json::Value, String> {
    let mut body = serde_json::Map::new();
    if let Some(title) = title {
        body.insert("title".into(), serde_json::json!(title));
    }
    if let Some(notes) = notes_md {
        body.insert("notes_md".into(), serde_json::json!(notes));
    }
    let resp = Request::put(&format!("/api/studies/{study_id}/chapters/{chapter_id}"))
        .json(&serde_json::Value::Object(body))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// The full chapter order, as ids.
pub async fn reorder_chapters(
    study_id: &str,
    chapter_ids: &[String],
) -> Result<serde_json::Value, String> {
    let resp = Request::post(&format!("/api/studies/{study_id}/chapters/reorder"))
        .json(&serde_json::json!({"chapter_ids": chapter_ids}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// A new board inside a chapter, which joins the strip.
pub async fn add_chapter_board(
    study_id: &str,
    chapter_id: &str,
    title: &str,
    fen: Option<&str>,
) -> Result<serde_json::Value, String> {
    let mut body = serde_json::json!({"title": title});
    if let Some(fen) = fen {
        body["fen"] = serde_json::json!(fen);
    }
    let resp = Request::post(&format!(
        "/api/studies/{study_id}/chapters/{chapter_id}/boards"
    ))
    .json(&body)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Make one board of a chapter its primary.
pub async fn set_chapter_primary(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
) -> Result<serde_json::Value, String> {
    let resp = Request::post(&format!(
        "/api/studies/{study_id}/chapters/{chapter_id}/primary"
    ))
    .json(&serde_json::json!({"board_id": board_id}))
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Change a study's own fields.
pub async fn update_study(
    study_id: &str,
    title: Option<&str>,
    description_md: Option<&str>,
) -> Result<StudyInfo, String> {
    let mut body = serde_json::Map::new();
    if let Some(title) = title {
        body.insert("title".into(), serde_json::json!(title));
    }
    if let Some(description) = description_md {
        body.insert("description_md".into(), serde_json::json!(description));
    }
    let resp = Request::put(&format!("/api/studies/{study_id}"))
        .json(&serde_json::Value::Object(body))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Replace a study's tags.
pub async fn update_study_tags(study_id: &str, tags: &[String]) -> Result<StudyInfo, String> {
    let resp = Request::put(&format!("/api/studies/{study_id}"))
        .json(&serde_json::json!({"tags": tags}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn delete_study(study_id: &str) -> Result<serde_json::Value, String> {
    json_or_error(
        Request::delete(&format!("/api/studies/{study_id}"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn publish_study(
    study_id: &str,
    expected_version: i64,
) -> Result<StudyVersionInfo, String> {
    let resp = Request::post(&format!("/api/studies/{study_id}/publish"))
        .json(&serde_json::json!({"expected_version": expected_version}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn copy_study(study_id: &str) -> Result<StudyInfo, String> {
    let resp = Request::post(&format!("/api/studies/{study_id}/copy"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

/// Remember the chapter last opened in a study.
///
/// Kept in the browser rather than the database: it is a personal cursor, not
/// something another reader of the same study should see.
pub fn remember_chapter(study_id: &str, chapter_id: &str) {
    if let Some(storage) =
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    {
        let _ = storage.set_item(&format!("rbc.study.{study_id}.chapter"), chapter_id);
    }
}

pub fn last_chapter(study_id: &str) -> Option<String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item(&format!("rbc.study.{study_id}.chapter"))
                .ok()
                .flatten()
        })
}

pub async fn study_progress(study_id: &str, user: &str) -> Result<Vec<StudyProgressInfo>, String> {
    json_or_error(
        Request::get(&format!("/api/studies/{study_id}/progress?user={user}"))
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

pub async fn set_study_progress(
    study_id: &str,
    chapter_id: &str,
    board_id: &str,
    user: &str,
    completed: bool,
) -> Result<(), String> {
    let resp = Request::put(&format!("/api/studies/{study_id}/progress"))
        .json(&serde_json::json!({
            "chapter_id": chapter_id,
            "board_id": board_id,
            "user": user,
            "completed": completed,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

/// The studies currently being compared, if any.
pub async fn compare_scope() -> Result<serde_json::Value, String> {
    json_or_error(
        Request::get("/api/compare/scope")
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

/// Compare these two studies from now on: the assistant sees the scope too.
pub async fn set_compare_scope(left: &str, right: &str) -> Result<serde_json::Value, String> {
    let resp = Request::put("/api/compare/scope")
        .json(&serde_json::json!({"left": left, "right": right}))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(resp).await
}

pub async fn clear_compare_scope() -> Result<serde_json::Value, String> {
    json_or_error(
        Request::delete("/api/compare/scope")
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

/// The structural diff of two studies.
pub async fn compare(left: &str, right: &str, user: &str) -> Result<serde_json::Value, String> {
    json_or_error(
        Request::get(&format!(
            "/api/compare?left={left}&right={right}&user={user}"
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?,
    )
    .await
}

/// The same comparison as Markdown, for pasting into a review.
pub async fn compare_markdown(left: &str, right: &str, user: &str) -> Result<String, String> {
    let value: serde_json::Value = json_or_error(
        Request::get(&format!(
            "/api/compare?left={left}&right={right}&user={user}&format=markdown"
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?,
    )
    .await?;
    Ok(value
        .get("markdown")
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_string())
}
