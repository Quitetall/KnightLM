use knightlm_core::state::START_FEN;

use super::*;
use rbc_wire::{
    BranchStudy, CreateChapter, CreateStudy, ImportStudyPgn, LockStudy, NewChapterBoard,
    PracticeRun, PrimaryBoard, ProgressQuery, PublishStudy, ReorderChapters, SetProgress,
    StudyImported, StudyVersionSummary, UpdateChapter, UpdateStudy,
};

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

pub async fn put_progress(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetProgress>,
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

/// `POST /api/studies/{id}/practice` — a finished practice run on one board:
/// the attempt, the hints taken and the first-try score.
pub async fn record_practice(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PracticeRun>,
) -> Result<Json<StudyProgress>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.record_practice(&id, &body))
            .await?,
    ))
}

// --- studies: editor operations -------------------------------------------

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

/// `DELETE /api/studies/{id}` — the study, and the boards that are its alone.
/// A locked study is refused.
pub async fn delete_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.with_db(move |db| db.delete_study(&id)).await?;
    Ok(Json(serde_json::json!({ "removed": removed })))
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

pub async fn add_chapter_board(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<NewChapterBoard>,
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

/// `POST /api/studies/{id}/chapters/{chapter_id}/primary`.
pub async fn set_chapter_primary(
    State(state): State<AppState>,
    Path((id, chapter_id)): Path<(String, String)>,
    Json(body): Json<PrimaryBoard>,
) -> Result<Json<rbc_db::Chapter>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_chapter_primary_board(&id, &chapter_id, &body.board_id))
            .await?,
    ))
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

/// `POST /api/studies/{id}/reopen` — a published study back to a draft, to
/// publish its next version.
pub async fn reopen_study(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_db::Study>, ApiError> {
    Ok(Json(state.with_db(move |db| db.reopen_study(&id)).await?))
}

/// `POST /api/studies/{id}/branch` — a new draft from a published version,
/// the latest one unless the body names another.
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
                    None => {
                        let latest = db.study_version_list(&id)?.pop();
                        latest.map(|latest| latest.version).ok_or_else(|| {
                            rbc_db::Refusal::Invalid(
                                "this study has no published version to branch from; copy it instead"
                                    .into(),
                            )
                        })?
                    }
                };
                db.branch_study_from_version(&id, version)
            })
            .await?,
    ))
}

/// `GET /api/studies/{id}/versions` — the versions a study has published.
pub async fn list_study_versions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<StudyVersionSummary>>, ApiError> {
    Ok(Json(
        state.with_db(move |db| db.study_version_list(&id)).await?,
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

/// `GET /api/studies/{id}/pgn` — the study as PGN, one game per chapter board.
pub async fn export_study_pgn(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<axum::response::Response, ApiError> {
    let pgn = state.with_db(move |db| db.study_pgn(&id)).await?;
    let mut response = axum::response::IntoResponse::into_response(pgn);
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/x-chess-pgn"),
    );
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static("attachment; filename=\"study.pgn\""),
    );
    Ok(response)
}

/// `POST /api/studies/import` — create a study from a `.rbcstudy` document.
pub async fn import_study_bundle(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<StudyImported>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| rbc_ai::study_bundle::import(db, &body))
            .await?,
    ))
}

/// `POST /api/studies/import-pgn` — a Lichess study export, or any PGN with one
/// game per chapter: each game's main line is its chapter's board, and each
/// variation another board in that chapter.
///
/// Reading a study over Lichess's API instead needs a token and a network call,
/// which belongs to a settings-driven fetch rather than to an import that must
/// work offline.
pub async fn import_study_pgn(
    State(state): State<AppState>,
    Json(body): Json<ImportStudyPgn>,
) -> Result<Json<StudyImported>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                let study = rbc_db::NewStudy::from_pgn(&body.pgn, body.title.as_deref())?;
                let created = db.import_study(&study)?;
                Ok(StudyImported {
                    study_id: created.id,
                    title: created.title,
                    chapters: study.chapters.len(),
                    boards: study.chapters.iter().map(|c| c.boards.len()).sum(),
                    unknown_fields: Vec::new(),
                })
            })
            .await?,
    ))
}
