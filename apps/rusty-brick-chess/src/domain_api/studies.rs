use knightlm_core::state::START_FEN;

use super::*;

#[derive(Deserialize)]
pub struct CreateStudy {
    pub title: String,
    #[serde(default)]
    pub description_md: String,
}

pub async fn list_studies(State(state): State<AppState>) -> Result<Json<Vec<Study>>, ApiError> {
    Ok(Json(state.with_db(|db| db.studies()).await?))
}

pub async fn create_study(
    State(state): State<AppState>,
    Json(body): Json<CreateStudy>,
) -> Result<Json<Study>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.create_study(&body.title, &body.description_md))
            .await?,
    ))
}

pub async fn list_chapters(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Chapter>>, ApiError> {
    Ok(Json(state.with_db(move |db| db.chapters(&id)).await?))
}

#[derive(Deserialize)]
pub struct CreateChapter {
    pub title: String,
    /// Defaults to the start position.
    #[serde(default)]
    pub start_fen: Option<String>,
    #[serde(default)]
    pub notes_md: String,
}

pub async fn create_chapter(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CreateChapter>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // The start position is the default: a person adding a chapter rarely wants
    // to spell out the opening FEN, and the UI never sends it.
    let start_fen = body
        .start_fen
        .filter(|fen| !fen.trim().is_empty())
        .unwrap_or_else(|| START_FEN.to_string());
    let (chapter, board) = state
        .with_db(move |db| db.add_chapter(&id, &body.title, &start_fen, &body.notes_md))
        .await?;
    Ok(Json(serde_json::json!({
        "chapter": chapter,
        "board": board,
    })))
}

#[derive(Deserialize)]
pub struct PublishStudy {
    pub expected_version: i64,
}

pub async fn publish_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PublishStudy>,
) -> Result<Json<StudyVersion>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.publish_study(&id, body.expected_version))
            .await?,
    ))
}

pub async fn copy_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Study>, ApiError> {
    Ok(Json(state.with_db(move |db| db.copy_study(&id)).await?))
}

#[derive(Deserialize)]
pub struct ProgressQuery {
    #[serde(default = "default_user")]
    pub user: String,
}

fn default_user() -> String {
    "local".into()
}

pub async fn get_progress(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ProgressQuery>,
) -> Result<Json<Vec<StudyProgress>>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.study_progress(&id, &query.user))
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct ProgressBody {
    pub chapter_id: String,
    pub board_id: String,
    #[serde(default = "default_user")]
    pub user: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub attempts: i64,
    pub score: Option<f64>,
    #[serde(default)]
    pub hints: i64,
    pub mastery: Option<f64>,
}

pub async fn put_progress(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProgressBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .with_db(move |db| {
            db.set_study_progress(
                &id,
                &body.chapter_id,
                &body.board_id,
                &body.user,
                body.completed,
                body.attempts,
                body.score,
                body.hints,
                body.mastery,
            )
        })
        .await?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

// --- studies: editor operations -------------------------------------------

/// A study's own fields; an absent one is left as it is.
#[derive(Deserialize)]
pub struct UpdateStudy {
    pub title: Option<String>,
    pub description_md: Option<String>,
    pub tags: Option<Vec<String>>,
}

/// `PUT /api/studies/{id}` — a study's own fields.
pub async fn update_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateStudy>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                db.update_study(
                    &id,
                    body.title.as_deref(),
                    body.description_md.as_deref(),
                    body.tags.as_deref(),
                )
            })
            .await?,
    ))
}

/// `DELETE /api/studies/{id}`.
pub async fn delete_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.with_db(move |db| db.delete_study(&id)).await?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

/// A chapter's title and notes; an absent one is left as it is.
#[derive(Deserialize)]
pub struct UpdateChapter {
    pub title: Option<String>,
    pub notes_md: Option<String>,
}

/// `PUT /api/studies/{id}/chapters/{chapter_id}` — title and notes.
pub async fn update_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<UpdateChapter>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                db.update_chapter(
                    &id,
                    &chapter_id,
                    body.title.as_deref(),
                    body.notes_md.as_deref(),
                )
            })
            .await?,
    ))
}

/// `DELETE /api/studies/{id}/chapters/{chapter_id}`.
pub async fn delete_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state
        .with_db(move |db| db.delete_chapter(&id, &chapter_id))
        .await?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/duplicate`.
pub async fn duplicate_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.duplicate_chapter(&id, &chapter_id))
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct ReorderChapters {
    pub chapter_ids: Vec<String>,
}

/// `POST /api/studies/{id}/chapters/reorder` — the listed chapters first, the
/// rest after them in their order.
pub async fn reorder_chapters(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ReorderChapters>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let chapter_ids = state
        .with_db(move |db| {
            db.reorder_chapters(&id, &body.chapter_ids)?;
            Ok(body.chapter_ids)
        })
        .await?;
    Ok(Json(serde_json::json!({ "chapter_ids": chapter_ids })))
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/boards` — a board in the strip.
#[derive(serde::Deserialize)]
pub struct ChapterBoardBody {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub content_json: Option<String>,
}

pub async fn add_chapter_board(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<ChapterBoardBody>,
) -> Result<Json<rbc_db::Board>, ApiError> {
    let title = body.title.unwrap_or_else(|| "Board".to_string());
    let fen = body.fen.unwrap_or_else(|| START_FEN.to_string());
    let content = body.content_json.unwrap_or_else(|| "{}".to_string());
    Ok(Json(
        state
            .with_db(move |db| db.add_board_to_chapter(&id, &chapter_id, &title, &fen, &content))
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct SetPrimary {
    pub board_id: String,
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/primary`.
pub async fn set_chapter_primary(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<SetPrimary>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_chapter_primary_board(&id, &chapter_id, &body.board_id))
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct LockStudy {
    /// Absent locks.
    pub locked: Option<bool>,
}

/// `POST /api/studies/{id}/lock` — a manual lock, independent of publishing.
pub async fn lock_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<LockStudy>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.lock_study(&id, body.locked.unwrap_or(true)))
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct BranchStudy {
    /// Absent, or not a version, branches from the latest.
    pub version: Option<i64>,
}

/// `POST /api/studies/{id}/branch` — a new draft from a published version.
pub async fn branch_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<BranchStudy>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                let version = match body.version.filter(|version| *version > 0) {
                    Some(version) => version,
                    None => db
                        .study(&id)?
                        .map(|study| study.current_version)
                        .unwrap_or(0),
                };
                db.branch_study_from_version(&id, version)
            })
            .await?,
    ))
}

/// `GET /api/studies/{id}/versions` — the versions a study has.
pub async fn list_study_versions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>, ApiError> {
    let versions = state.with_db(move |db| db.study_versions(&id)).await?;
    Ok(Json(
        versions
            .into_iter()
            .map(|version| {
                serde_json::json!({
                    "id": version.id,
                    "version": version.version,
                    "created": version.created,
                })
            })
            .collect(),
    ))
}

/// `GET /api/studies/{id}/bundle` — the study as a `.rbcstudy` document.
pub async fn export_study_bundle(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<axum::response::Response, ApiError> {
    let bundle = state
        .with_db(move |db| rbc_ai::study_bundle::export(db, &id))
        .await?;
    let body = serde_json::to_string_pretty(&bundle)?;
    let mut response = axum::response::IntoResponse::into_response(body);
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
    );
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static("attachment; filename=\"study.rbcstudy\""),
    );
    Ok(response)
}

/// `POST /api/studies/import` — create a study from a `.rbcstudy` document.
pub async fn import_study_bundle(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let parsed = rbc_ai::study_bundle::parse(&body)
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    let db = state.db.clone();
    // A study is many writes; they run off the async workers.
    let imported = blocking(move || -> Result<serde_json::Value, ApiError> {
        let study = db.create_study(&parsed.title, &parsed.description_md)?;
        let mut imported_chapters = 0usize;
        let mut imported_boards = 0usize;
        for chapter in &parsed.chapters {
            let (added, _) =
                db.add_chapter(&study.id, &chapter.title, START_FEN, &chapter.notes_md)?;
            imported_chapters += 1;
            for board in &chapter.boards {
                // The bundle carries moves as PGN; the tokens are what a board stores.
                let san: Vec<String> = board
                    .pgn
                    .lines()
                    .filter(|line| !line.starts_with('['))
                    .flat_map(|line| line.split_whitespace())
                    .filter(|token| !token.chars().all(|c| c.is_ascii_digit() || c == '.'))
                    .filter(|token| !matches!(*token, "1-0" | "0-1" | "1/2-1/2" | "*"))
                    .map(str::to_string)
                    .collect();
                let content = serde_json::json!({
                    "moves": san,
                    "arrows": board.arrows,
                    "circles": board.circles,
                    "notes_md": board.notes_md,
                });
                let created = db.add_board_to_chapter(
                    &study.id,
                    &added.id,
                    "Imported",
                    board.fen.as_deref().unwrap_or(START_FEN),
                    "{}",
                )?;
                db.update_board_content(&created.id, 1, &content.to_string(), Some("import"))
                    .map_err(write_error)?;
                imported_boards += 1;
            }
        }
        Ok(serde_json::json!({
            "study_id": study.id,
            "title": study.title,
            "chapters": imported_chapters,
            "boards": imported_boards,
            "unknown_fields": parsed.other.keys().collect::<Vec<_>>(),
        }))
    })
    .await??;
    Ok(Json(imported))
}

/// `POST /api/studies/import-pgn` — a Lichess study export, or any PGN with one
/// game per chapter.
///
/// A Lichess study exports as PGN with the chapters numbered, so the adapter is
/// "one game, one chapter": the game's headers become the chapter title and its
/// movetext becomes the chapter board. Reading a study over Lichess's API instead
/// needs a token and a network call, which belongs to a settings-driven fetch
/// rather than to an import that must work offline.
#[derive(serde::Deserialize)]
pub struct ImportStudyPgn {
    pub pgn: String,
    #[serde(default)]
    pub title: Option<String>,
}

pub async fn import_study_pgn(
    State(state): State<AppState>,
    Json(body): Json<ImportStudyPgn>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let games = knightlm_notation::pgn::parse_all(body.pgn.as_bytes())
        .map_err(|error| ApiError::BadRequest(format!("not a PGN: {error}")))?;
    if games.is_empty() {
        return Err(ApiError::BadRequest("the PGN carries no games".into()));
    }
    let title = body
        .title
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "Imported study".to_string());
    let db = state.db.clone();
    // A study is many writes; they run off the async workers.
    let imported = blocking(move || -> Result<serde_json::Value, ApiError> {
        let study = db.create_study(&title, "")?;
        for (index, raw) in games.iter().enumerate() {
            let headers = &raw.tags;
            let chapter_title = headers
                .get("Event")
                .map(|event| event.to_string())
                .filter(|event| !event.trim().is_empty() && event != "?")
                .unwrap_or_else(|| format!("Chapter {}", index + 1));
            let start_fen = headers
                .get("FEN")
                .map(|fen| fen.to_string())
                .unwrap_or_else(|| START_FEN.to_string());
            let (_, board) = db.add_chapter(&study.id, &chapter_title, &start_fen, "")?;
            // The movetext is the board's content, as SAN.
            let movetext = raw
                .movetext
                .iter()
                .map(|node| node.san.clone())
                .collect::<Vec<_>>();
            let content =
                serde_json::json!({"moves": movetext, "arrows": [], "circles": [], "notes_md": ""});
            db.update_board_content(&board.id, 1, &content.to_string(), Some("import"))
                .map_err(write_error)?;
        }
        Ok(serde_json::json!({
            "study_id": study.id,
            "title": study.title,
            "chapters": games.len(),
        }))
    })
    .await??;
    Ok(Json(imported))
}
