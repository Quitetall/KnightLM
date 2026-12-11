use axum::response::{IntoResponse, Response};
use rbc_wire::{CompareMarkdown, CompareScope, ScopeState};

use super::*;

/// The setting the compare scope lives under.
const COMPARE_SCOPE: &str = "compare_scope";

/// The two studies currently being compared, if any. A cleared scope is
/// stored as "", which reads as none.
fn compare_scope(db: &rbc_db::Db) -> Option<CompareScope> {
    let raw = db.setting(COMPARE_SCOPE).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

/// The compact directory the assistant sees while a scope is set.
///
/// One line per study, not the diff itself: a directory tells the model what it
/// is looking at, and the tools are how it reads any of it.
pub(super) fn compare_directory(db: &rbc_db::Db) -> Vec<rbc_context::BoardSummary> {
    let Some(CompareScope { left, right }) = compare_scope(db) else {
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
    let scope = state.with_db(|db| Ok(compare_scope(db))).await?;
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
    if scope.left == scope.right {
        return Err(ApiError::BadRequest(
            "a study cannot be compared with itself".into(),
        ));
    }
    let stored = serde_json::to_string(&scope)?;
    let (left, right) = (scope.left.clone(), scope.right.clone());
    let saved = state
        .with_db(move |db| {
            // Both must exist, so a scope cannot name a study that was deleted.
            for id in [&left, &right] {
                if db.study(id)?.is_none() {
                    return Ok(false);
                }
            }
            db.set_setting(COMPARE_SCOPE, &stored)?;
            Ok(true)
        })
        .await?;
    if !saved {
        return Err(ApiError::NotFound);
    }
    Ok(Json(ScopeState {
        active: true,
        scope: Some(scope),
    }))
}

/// `DELETE /api/compare/scope` — stop comparing.
pub async fn clear_compare_scope(
    State(state): State<AppState>,
) -> Result<Json<ScopeState>, ApiError> {
    state
        .with_db(|db| db.set_setting(COMPARE_SCOPE, ""))
        .await?;
    Ok(Json(ScopeState {
        active: false,
        scope: None,
    }))
}

#[derive(Deserialize)]
pub struct CompareQuery {
    pub left: String,
    pub right: String,
    /// Whose progress to show beside each chapter.
    pub user: Option<String>,
    /// `markdown` is what a person pastes into a review; the default is the
    /// structured document a UI reads.
    pub format: Option<String>,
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
    if format.as_deref() == Some("markdown") {
        let markdown = rbc_ai::diff::to_markdown(&report);
        return Ok(Json(CompareMarkdown { markdown }).into_response());
    }
    Ok(Json(report).into_response())
}
