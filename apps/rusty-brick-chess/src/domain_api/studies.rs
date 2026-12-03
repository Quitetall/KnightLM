use super::*;

#[derive(Deserialize)]
pub struct CreateStudy {
    pub title: String,
    #[serde(default)]
    pub description_md: String,
}

pub async fn list_studies(State(state): State<AppState>) -> Result<Json<Vec<Study>>, ApiError> {
    Ok(Json(state.db.studies()?))
}

pub async fn create_study(
    State(state): State<AppState>,
    Json(body): Json<CreateStudy>,
) -> Result<Json<Study>, ApiError> {
    Ok(Json(
        state.db.create_study(&body.title, &body.description_md)?,
    ))
}

pub async fn get_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Study>, ApiError> {
    state.db.study(&id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn list_chapters(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Chapter>>, ApiError> {
    Ok(Json(state.db.chapters(&id)?))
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
        .unwrap_or_else(|| "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string());
    let (chapter, board) = state
        .db
        .add_chapter(&id, &body.title, &start_fen, &body.notes_md)?;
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
    Ok(Json(state.db.publish_study(&id, body.expected_version)?))
}

pub async fn copy_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Study>, ApiError> {
    Ok(Json(state.db.copy_study(&id)?))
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
    Ok(Json(state.db.study_progress(&id, &query.user)?))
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
    state.db.set_study_progress(
        &id,
        &body.chapter_id,
        &body.board_id,
        &body.user,
        body.completed,
        body.attempts,
        body.score,
        body.hints,
        body.mastery,
    )?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

// --- studies: editor operations -------------------------------------------

/// `PUT /api/studies/{id}` — a study's own fields.
pub async fn update_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    let title = body.get("title").and_then(|v| v.as_str());
    let description = body.get("description_md").and_then(|v| v.as_str());
    let lifecycle = body.get("lifecycle").and_then(|v| v.as_str());
    let tags: Option<Vec<String>> = body.get("tags").and_then(|v| v.as_array()).map(|values| {
        values
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    });
    state
        .db
        .update_study(&id, title, description, tags.as_deref(), lifecycle)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `DELETE /api/studies/{id}`.
pub async fn delete_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.db.delete_study(&id).map_err(ApiError::Internal)?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

/// `PUT /api/studies/{id}/chapters/{chapter_id}` — title and notes.
pub async fn update_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    state
        .db
        .update_chapter(
            &id,
            &chapter_id,
            body.get("title").and_then(|v| v.as_str()),
            body.get("notes_md").and_then(|v| v.as_str()),
        )
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `DELETE /api/studies/{id}/chapters/{chapter_id}`.
pub async fn delete_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state
        .db
        .delete_chapter(&id, &chapter_id)
        .map_err(ApiError::Internal)?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/duplicate`.
pub async fn duplicate_chapter(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    state
        .db
        .duplicate_chapter(&id, &chapter_id)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `POST /api/studies/{id}/chapters/reorder` — the full order, as ids.
pub async fn reorder_chapters(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ids: Vec<String> = body
        .get("chapter_ids")
        .and_then(|v| v.as_array())
        .map(|values| {
            values
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    state
        .db
        .reorder_chapters(&id, &ids)
        .map_err(ApiError::Internal)?;
    Ok(Json(serde_json::json!({ "chapter_ids": ids })))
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
    let fen = body
        .fen
        .unwrap_or_else(|| "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string());
    let content = body.content_json.unwrap_or_else(|| "{}".to_string());
    state
        .db
        .add_board_to_chapter(&id, &chapter_id, &title, &fen, &content)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `POST /api/studies/{id}/chapters/{chapter_id}/primary`.
pub async fn set_chapter_primary(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    let board_id = body
        .get("board_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::BadRequest("board_id is required".into()))?;
    state
        .db
        .set_chapter_primary_board(&id, &chapter_id, board_id)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `POST /api/studies/{id}/lock` — a manual lock, independent of publishing.
pub async fn lock_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    let locked = body
        .get("locked")
        .and_then(|value| value.as_bool())
        .unwrap_or(true);
    state
        .db
        .lock_study(&id, locked)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `POST /api/studies/{id}/branch` — a new draft from a published version.
pub async fn branch_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    let version = body
        .get("version")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    let version = if version > 0 {
        version
    } else {
        // The latest version is the useful default.
        state
            .db
            .study(&id)?
            .map(|study| study.current_version)
            .unwrap_or(0)
    };
    state
        .db
        .branch_study_from_version(&id, version)
        .map(Json)
        .map_err(ApiError::Internal)
}

/// `GET /api/studies/{id}/versions` — the versions a study has.
pub async fn list_study_versions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>, ApiError> {
    let versions = state.db.study_versions(&id).map_err(ApiError::Internal)?;
    Ok(Json(
        versions
            .into_iter()
            .map(|version| {
                serde_json::json!({
                    "id": version.id,
                    "version": version.version,
                    "provenance": version.provenance,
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
    let bundle = rbc_ai::study_bundle::export(&state.db, &id).map_err(ApiError::Internal)?;
    let body = serde_json::to_string_pretty(&bundle)
        .map_err(|error| ApiError::Internal(anyhow::Error::new(error)))?;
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
    let study = state
        .db
        .create_study(&parsed.title, &parsed.description_md)
        .map_err(ApiError::Internal)?;
    let mut imported_chapters = 0usize;
    let mut imported_boards = 0usize;
    for chapter in &parsed.chapters {
        let (added, _) = state
            .db
            .add_chapter(
                &study.id,
                &chapter.title,
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                &chapter.notes_md,
            )
            .map_err(ApiError::Internal)?;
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
            let created = state
                .db
                .add_board_to_chapter(
                    &study.id,
                    &added.id,
                    "Imported",
                    board
                        .fen
                        .as_deref()
                        .unwrap_or("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"),
                    "{}",
                )
                .map_err(ApiError::Internal)?;
            state
                .db
                .update_board_content(&created.id, 1, &content.to_string(), Some("import"))
                .map_err(|error| ApiError::Internal(anyhow::Error::new(error)))?;
            imported_boards += 1;
        }
    }
    Ok(Json(serde_json::json!({
        "study_id": study.id,
        "title": study.title,
        "chapters": imported_chapters,
        "boards": imported_boards,
        "unknown_fields": parsed.other.keys().collect::<Vec<_>>(),
    })))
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
    let study = state
        .db
        .create_study(&title, "")
        .map_err(ApiError::Internal)?;
    let mut chapters = 0usize;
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
            .unwrap_or_else(|| {
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string()
            });
        let (chapter, board) = state
            .db
            .add_chapter(&study.id, &chapter_title, &start_fen, "")
            .map_err(ApiError::Internal)?;
        // The movetext is the board's content, as SAN.
        let movetext = raw
            .movetext
            .iter()
            .map(|node| node.san.clone())
            .collect::<Vec<_>>();
        let content =
            serde_json::json!({"moves": movetext, "arrows": [], "circles": [], "notes_md": ""});
        state
            .db
            .update_board_content(&board.id, 1, &content.to_string(), Some("import"))
            .map_err(|error| ApiError::Internal(anyhow::Error::new(error)))?;
        let _ = chapter;
        chapters += 1;
    }
    Ok(Json(serde_json::json!({
        "study_id": study.id,
        "title": study.title,
        "chapters": chapters,
    })))
}
