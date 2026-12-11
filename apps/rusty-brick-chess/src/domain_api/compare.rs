use axum::response::{IntoResponse, Response};
use rbc_wire::{CompareMarkdown, CompareQuery, CompareScope, ScopeState};

use super::*;

/// The compact directory the assistant sees while a scope is set.
///
/// One line per study, not the diff itself: a directory tells the model what it
/// is looking at, and the tools are how it reads any of it.
pub(super) fn compare_directory(db: &rbc_db::Db) -> Vec<rbc_context::BoardSummary> {
    let Some(CompareScope { left, right }) = db.compare_scope().ok().flatten() else {
        return Vec::new();
    };
    let mut summaries = Vec::new();
    for id in [left, right] {
        if let Ok(Some(study)) = db.study(&id) {
            let chapters = db.chapters(&id).unwrap_or_default();
            summaries.push(rbc_context::BoardSummary {
                id: study.id.clone(),
                title: format!(
                    "{} ({} chapters, {} version{})",
                    study.title,
                    chapters.len(),
                    study.current_version,
                    if study.current_version == 1 { "" } else { "s" }
                ),
                fen: String::new(),
                ply: None,
                note: Some(format!("version {}", study.current_version)),
            });
        }
    }
    summaries
}

/// `GET /api/compare/scope` — what is being compared, if anything.
pub async fn get_compare_scope(
    State(state): State<AppState>,
) -> Result<Json<ScopeState>, ApiError> {
    let scope = state.with_db(|db| db.compare_scope()).await?;
    Ok(Json(ScopeState {
        active: scope.is_some(),
        scope,
    }))
}

/// `PUT /api/compare/scope` — compare these two studies.
pub async fn set_compare_scope(
    State(state): State<AppState>,
    Json(scope): Json<CompareScope>,
) -> Result<Json<ScopeState>, ApiError> {
    let stored = scope.clone();
    state
        .with_db(move |db| db.set_compare_scope(&stored))
        .await?;
    Ok(Json(ScopeState {
        active: true,
        scope: Some(scope),
    }))
}

/// `DELETE /api/compare/scope` — stop comparing.
pub async fn clear_compare_scope(
    State(state): State<AppState>,
) -> Result<Json<ScopeState>, ApiError> {
    state.with_db(|db| db.clear_compare_scope()).await?;
    Ok(Json(ScopeState {
        active: false,
        scope: None,
    }))
}

/// `GET /api/compare?left=…&right=…&user=…` — the structural diff of two studies.
///
/// Read-only by construction: `rbc_ai::diff` takes `&Db` and has no write path.
pub async fn compare_studies(
    State(state): State<AppState>,
    Query(query): Query<CompareQuery>,
) -> Result<Response, ApiError> {
    let CompareQuery {
        left,
        right,
        user,
        format,
    } = query;
    let report = state
        .with_db(move |db| rbc_ai::diff::diff_studies(db, &left, &right, user.as_deref()))
        .await?;
    if format.as_deref() == Some(CompareQuery::MARKDOWN) {
        let markdown = rbc_ai::diff::to_markdown(&report);
        return Ok(Json(CompareMarkdown { markdown }).into_response());
    }
    Ok(Json(report).into_response())
}
