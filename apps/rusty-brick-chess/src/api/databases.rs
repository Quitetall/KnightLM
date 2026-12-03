use super::*;

#[derive(Serialize)]
pub struct DatabaseInfo {
    pub name: String,
    pub path: String,
    pub current: bool,
}

pub(super) fn canonical(path: &std::path::Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

pub async fn databases(State(state): State<AppState>) -> Result<Json<Vec<DatabaseInfo>>, ApiError> {
    let current = canonical(std::path::Path::new(&state.db.path()));
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&state.db_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("db") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            out.push(DatabaseInfo {
                name: name.to_owned(),
                path: canonical(&path),
                current: canonical(&path) == current,
            });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct DatabaseBody {
    pub name: String,
}

fn database_path(state: &AppState, name: &str) -> Result<std::path::PathBuf, ApiError> {
    let name = name.trim();
    let safe = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ');
    if !safe {
        return Err(ApiError::Internal(anyhow::anyhow!(
            "database names may use letters, digits, spaces, '-' and '_'"
        )));
    }
    Ok(state.db_dir.join(format!("{name}.db")))
}

pub async fn create_database(
    State(state): State<AppState>,
    Json(body): Json<DatabaseBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = database_path(&state, &body.name)?;
    let _action = state.tournament_actions.lock().await;
    state.db.switch_to(&path)?;
    Ok(Json(serde_json::json!({
        "name": body.name.trim(),
        "path": path.display().to_string(),
    })))
}

pub async fn switch_database(
    State(state): State<AppState>,
    Json(body): Json<DatabaseBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = database_path(&state, &body.name)?;
    if !path.exists() {
        return Err(ApiError::NotFound);
    }
    let _action = state.tournament_actions.lock().await;
    state.db.switch_to(&path)?;
    Ok(Json(serde_json::json!({
        "name": body.name.trim(),
        "path": path.display().to_string(),
    })))
}
