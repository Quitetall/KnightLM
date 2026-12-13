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

/// Held for reading by every edit of a game by id ([`OnOpenDatabase::hold`])
/// and by every running Assistant turn ([`hold_off_switches`]), and for
/// writing by a switch, so no edit checks one file and writes the other and no
/// turn reads its question from one file and stores its reply in the other.
/// Process-wide, like the engine slots: the app has one database handle.
static SWITCH: std::sync::LazyLock<Arc<tokio::sync::RwLock<()>>> =
    std::sync::LazyLock::new(Default::default);

/// The header a page names the file of its games in: the path `GET
/// /api/databases` lists, percent-encoded, since a path need not be ASCII.
pub const DATABASE_HEADER: &str = "x-rbc-database";

/// Keeps the open file open until dropped. A turn takes it once it holds its
/// session's slot and keeps it to its end: it writes its reply, events and
/// tool results through the shared handle as it goes.
pub(crate) async fn hold_off_switches() -> tokio::sync::OwnedRwLockReadGuard<()> {
    SWITCH.clone().read_owned().await
}

fn turn_running(state: &AppState) -> Result<(), ApiError> {
    if lock(&state.turn_cancels).is_empty() {
        return Ok(());
    }
    Err(ApiError::Conflict(
        "The Assistant is writing a reply. Wait for it, or stop it, then switch databases.".into(),
    ))
}

async fn switch_to(
    state: &AppState,
    path: std::path::PathBuf,
    name: &str,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _action = state.tournament_actions.lock().await;
    // Refused up front rather than waited for: a turn can run for minutes.
    turn_running(state)?;
    let _switch = SWITCH.write().await;
    // A turn that claimed its slot since the check waits for this guard, and
    // would run on the file opened here; it goes first instead.
    turn_running(state)?;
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
pub struct OnOpenDatabase {
    named: Option<axum::http::HeaderValue>,
}

impl axum::extract::FromRequestParts<AppState> for OnOpenDatabase {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self {
            named: parts.headers.get(DATABASE_HEADER).cloned(),
        })
    }
}

impl OnOpenDatabase {
    /// Waits out a switch, then refuses unless the page's file is open. Called
    /// in the database work, once the body is read (a stalled upload must not
    /// hold a switch off), and the guard kept until the write ends.
    pub(crate) fn hold(self, db: &Db) -> anyhow::Result<tokio::sync::RwLockReadGuard<'static, ()>> {
        let fence = SWITCH.blocking_read();
        if let Some(named) = self.named {
            let open = percent_encoded(&canonical(std::path::Path::new(&db.path())));
            anyhow::ensure!(
                named.as_bytes() == open.as_bytes(),
                rbc_db::Refusal::Conflict(
                    "another database is open now; open the game again from the Library".into()
                )
            );
        }
        Ok(fence)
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
    use super::*;
    use std::time::Duration;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_turn_that_starts_while_a_switch_waits_makes_the_switch_give_way() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.db");
        let db = Db::open(a.to_str().unwrap()).unwrap();
        let state = AppState::new(db, dir.path().into(), dir.path().into());
        let edit = SWITCH.clone().read_owned().await;
        let b = dir.path().join("b.db");
        let switching = tokio::spawn({
            let (state, b) = (state.clone(), b.clone());
            async move { switch_to(&state, b, "b").await.map(drop) }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        lock(&state.turn_cancels).insert("s".into(), rbc_ai::provider::Cancellation::new());
        drop(edit);
        let refused = switching.await.unwrap();
        assert!(matches!(refused, Err(ApiError::Conflict(_))));
        assert!(!b.exists());
        let open = state.with_db(|db| Ok(db.path())).await.unwrap();
        assert_eq!(canonical(std::path::Path::new(&open)), canonical(&a));
    }

    #[tokio::test]
    async fn a_turn_waits_for_a_switch_under_way() {
        let state = AppState::new(
            Db::open_memory().unwrap(),
            std::env::temp_dir(),
            std::env::temp_dir(),
        );
        let post = |path: String, body: &'static str| {
            let request = axum::http::Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(body))
                .unwrap();
            crate::router(state.clone()).oneshot(request)
        };
        let created = post("/api/ai/sessions".into(), r#"{"title": "Chat"}"#)
            .await
            .unwrap();
        let created = http_body_util::BodyExt::collect(created.into_body())
            .await
            .unwrap()
            .to_bytes();
        let created: serde_json::Value = serde_json::from_slice(&created).unwrap();
        let session = created["id"].as_str().unwrap();
        let switch = SWITCH.write().await;
        let turn = tokio::spawn(post(
            format!("/api/ai/sessions/{session}/send"),
            r#"{"message": "hi"}"#,
        ));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            !turn.is_finished(),
            "the turn ran while the file was switched"
        );
        drop(switch);
        tokio::time::timeout(Duration::from_secs(10), turn)
            .await
            .expect("the turn still waits after the switch")
            .unwrap()
            .unwrap();
    }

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
