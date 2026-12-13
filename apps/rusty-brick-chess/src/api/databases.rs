use super::*;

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
    Json(body): Json<rbc_wire::Named>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = database_path(&state, &body.name)?;
    switch_to(&state, path, &body.name).await
}

pub async fn switch_database(
    State(state): State<AppState>,
    Json(body): Json<rbc_wire::Named>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = database_path(&state, &body.name)?;
    if !path.exists() {
        return Err(ApiError::NotFound);
    }
    switch_to(&state, path, &body.name).await
}

/// Held for reading by every edit of a game by id ([`OnOpenDatabase`]) and for
/// writing by a switch, so no edit checks one file and writes the other.
/// Process-wide, like the engine slots: the app has one database handle.
static SWITCH: std::sync::LazyLock<Arc<tokio::sync::RwLock<()>>> =
    std::sync::LazyLock::new(Default::default);

/// The header a page names the file of its games in: the path `GET
/// /api/databases` lists, percent-encoded, since a path need not be ASCII.
pub const DATABASE_HEADER: &str = "x-rbc-database";

async fn switch_to(
    state: &AppState,
    path: std::path::PathBuf,
    name: &str,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _action = state.tournament_actions.lock().await;
    // A turn writes its reply, events and tool results through the shared
    // handle as it goes: after a switch they would land in the other file,
    // and the question in this one would stay unanswered.
    if !lock(&state.turn_cancels).is_empty() {
        return Err(ApiError::Conflict(
            "The Assistant is writing a reply. Wait for it, or stop it, then switch databases."
                .into(),
        ));
    }
    let _switch = SWITCH.write().await;
    // Opening migrates, which takes minutes for a large database from an old build.
    let target = path.clone();
    state.with_db(move |db| db.switch_to(&target)).await?;
    Ok(Json(serde_json::json!({
        "name": name.trim(),
        "path": path.display().to_string(),
    })))
}

/// An edit of a game by id, from a page whose games are in the file named by
/// [`DATABASE_HEADER`]. A game id is a row of one file and names another game,
/// or none, in any other, so a page that has not seen a switch made elsewhere
/// is refused. A request without the header (MCP, scripts) edits the open file.
///
/// Holds a switch off until dropped: move it into the database work, which
/// runs on even after the client has gone.
pub struct OnOpenDatabase {
    _fence: tokio::sync::OwnedRwLockReadGuard<()>,
}

impl axum::extract::FromRequestParts<AppState> for OnOpenDatabase {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Response> {
        let fence = Self {
            _fence: SWITCH.clone().read_owned().await,
        };
        let Some(named) = parts.headers.get(DATABASE_HEADER) else {
            return Ok(fence);
        };
        let open = state
            .with_db(|db| Ok(db.path()))
            .await
            .map_err(IntoResponse::into_response)?;
        let open = percent_encoded(&canonical(std::path::Path::new(&open)));
        if named.as_bytes() == open.as_bytes() {
            return Ok(fence);
        }
        Err((
            StatusCode::CONFLICT,
            [(DATABASE_HEADER, open)],
            Json(serde_json::json!({
                "error": "another database is open now; open the game again from the Library"
            })),
        )
            .into_response())
    }
}

/// Every byte but the unreserved ones as `%XX`, as the frontend's `api::encode`.
fn percent_encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{database_name_ok, percent_encoded};

    #[test]
    fn a_path_is_named_in_ascii() {
        assert_eq!(
            percent_encoded("/home/Zoë/my games.db"),
            "%2Fhome%2FZo%C3%AB%2Fmy%20games.db"
        );
    }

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
