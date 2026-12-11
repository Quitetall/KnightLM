use serde::Serialize;

use super::*;

/// The setting the compare scope lives under.
const COMPARE_SCOPE: &str = "compare_scope";

/// Two studies to compare, as stored and as a client sends them.
#[derive(Serialize, Deserialize)]
pub struct CompareScope {
    pub left: String,
    pub right: String,
}

/// The two studies currently being compared, if any. A cleared scope is
/// stored as "", which reads as none.
fn compare_scope(db: &rbc_db::Db) -> Option<(String, String)> {
    let raw = db.setting(COMPARE_SCOPE).ok().flatten()?;
    let scope: CompareScope = serde_json::from_str(&raw).ok()?;
    Some((scope.left, scope.right))
}

/// The compact directory the assistant sees while a scope is set.
///
/// One line per study, not the diff itself: a directory tells the model what it
/// is looking at, and the tools are how it reads any of it.
pub(super) fn compare_directory(db: &rbc_db::Db) -> Vec<rbc_context::BoardSummary> {
    let Some((left, right)) = compare_scope(db) else {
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
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(
        match state.with_db(|db| Ok(compare_scope(db))).await? {
            Some((left, right)) => {
                serde_json::json!({"left": left, "right": right, "active": true})
            }
            None => serde_json::json!({"active": false}),
        },
    ))
}

/// `PUT /api/compare/scope` — compare these two studies.
pub async fn set_compare_scope(
    State(state): State<AppState>,
    Json(scope): Json<CompareScope>,
) -> Result<Json<serde_json::Value>, ApiError> {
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
    Ok(Json(
        serde_json::json!({"left": scope.left, "right": scope.right, "active": true}),
    ))
}

/// `DELETE /api/compare/scope` — stop comparing.
pub async fn clear_compare_scope(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .with_db(|db| db.set_setting(COMPARE_SCOPE, ""))
        .await?;
    Ok(Json(serde_json::json!({"active": false})))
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
) -> Result<Json<serde_json::Value>, ApiError> {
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
        return Ok(Json(serde_json::json!({
            "markdown": rbc_ai::diff::to_markdown(&report),
        })));
    }
    Ok(Json(serde_json::to_value(&report)?))
}
