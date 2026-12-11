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
    let current = state.with_db(|db| Ok(db.path())).await?;
    let current = canonical(std::path::Path::new(&current));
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

/// Whether `name` (trimmed) can name a database. It becomes `<name>.db` in the
/// database folder, so it may hold nothing that leads out of it.
pub fn database_name_ok(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
}

fn database_path(state: &AppState, name: &str) -> Result<std::path::PathBuf, ApiError> {
    if !database_name_ok(name) {
        return Err(ApiError::BadRequest(
            "database names may use letters, digits, spaces, '-' and '_'".into(),
        ));
    }
    Ok(state.db_dir.join(format!("{}.db", name.trim())))
}

pub async fn create_database(
    State(state): State<AppState>,
    Json(body): Json<DatabaseBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = database_path(&state, &body.name)?;
    let _action = state.tournament_actions.lock().await;
    // Opening migrates, which takes minutes for a large database from an old build.
    let target = path.clone();
    state.with_db(move |db| db.switch_to(&target)).await?;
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
    // Opening migrates, which takes minutes for a large database from an old build.
    let target = path.clone();
    state.with_db(move |db| db.switch_to(&target)).await?;
    Ok(Json(serde_json::json!({
        "name": body.name.trim(),
        "path": path.display().to_string(),
    })))
}

#[cfg(test)]
mod tests {
    use super::database_name_ok;

    #[test]
    fn a_database_name_stays_inside_the_folder() {
        for name in ["games", "my games", " Club-2_b "] {
            assert!(database_name_ok(name), "{name:?}");
        }
        for name in ["", "  ", "games.db", "../x", "a/b", "a\\b"] {
            assert!(!database_name_ok(name), "{name:?}");
        }
    }
}
