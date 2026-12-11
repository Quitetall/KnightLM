use super::*;

#[cfg(test)]
mod lichess_hint_tests {
    use super::lichess_auth_hint;

    fn status(code: u16) -> anyhow::Error {
        anyhow::Error::from(ureq::Error::StatusCode(code))
    }

    #[test]
    fn missing_token_gets_an_actionable_message() {
        let m = lichess_auth_hint(&status(401), "the opening explorer", false).unwrap();
        assert!(
            m.contains("personal access token") && m.contains("Linked accounts"),
            "{m}"
        );
    }

    #[test]
    fn rejected_token_says_so_and_never_echoes_it() {
        let m = lichess_auth_hint(&status(401), "game import", true).unwrap();
        assert!(m.contains("rejected the access token"), "{m}");
    }

    #[test]
    fn other_failures_are_not_rewritten() {
        assert!(lichess_auth_hint(&status(500), "x", true).is_none());
        assert!(lichess_auth_hint(&anyhow::anyhow!("offline"), "x", true).is_none());
    }
}

#[derive(Deserialize)]
pub struct ImportBody {
    pub pgn: String,
}

/// The request body limit of `POST /api/games` (axum's default, named so the
/// desktop shell can refuse a larger file before sending it). A strict import
/// holds the database for its whole run, which is why it stays this small.
pub const PGN_IMPORT_LIMIT: usize = 2 * 1024 * 1024;

pub async fn import_game(
    State(state): State<AppState>,
    Json(body): Json<ImportBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let ids = state
        .with_db(move |db| db.import_pgn(&body.pgn, None))
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "imported": ids })),
    ))
}

#[derive(Deserialize)]
pub struct OnlineImport {
    pub username: String,
    #[serde(default)]
    pub max: Option<u32>,
    #[serde(default)]
    pub months: Option<u32>,
}

/// Explains a Lichess HTTP refusal in terms the user can act on, instead of
/// surfacing the raw status or an HTML error page.
pub(super) fn lichess_auth_hint(
    error: &anyhow::Error,
    what: &str,
    has_token: bool,
) -> Option<String> {
    let status = error.downcast_ref::<ureq::Error>().and_then(|e| match e {
        ureq::Error::StatusCode(code) => Some(*code),
        _ => None,
    })?;
    match status {
        401 | 403 if has_token => Some(format!(
            "Lichess rejected the access token for {what} (HTTP {status}). \
             Link your Lichess account again with a valid personal access token."
        )),
        401 | 403 => Some(format!(
            "Lichess requires a personal access token for {what} (HTTP {status}). \
             Link your Lichess account with a token in User -> Linked accounts, then retry."
        )),
        429 => Some(format!(
            "Lichess is rate limiting {what} (HTTP 429). Wait a minute and retry."
        )),
        _ => None,
    }
}

/// A Lichess failure as the person should see it: an auth or rate-limit hint
/// when there is one, otherwise the error as it is.
pub(super) fn lichess_error(error: anyhow::Error, what: &str, has_token: bool) -> ApiError {
    match lichess_auth_hint(&error, what, has_token) {
        Some(message) => ApiError::Upstream(message),
        None => error.into(),
    }
}

/// The linked Lichess token, if any. A keyring reference runs secret-tool,
/// which can wait on an unlock prompt, so this stays off the async workers.
pub(super) async fn stored_lichess_token(state: &AppState) -> Result<Option<String>, ApiError> {
    state
        .with_db(|db| Ok(crate::accounts::resolve_lichess_token(&db.settings()?)))
        .await
}

/// Download games with `fetch` and add the ones that parse.
pub(super) async fn fetch_and_import(
    state: &AppState,
    fetch: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
    lichess_token: Option<bool>,
) -> Result<(usize, usize), ApiError> {
    let pgn = tokio::task::spawn_blocking(fetch)
        .await?
        .map_err(|error| match lichess_token {
            Some(has_token) => lichess_error(error, "game import", has_token),
            None => error.into(),
        })?;
    let (ids, skipped) = state
        .with_db(move |db| db.import_pgn_lenient(&pgn, None))
        .await?;
    Ok((ids.len(), skipped))
}

pub async fn import_lichess(
    State(state): State<AppState>,
    Json(body): Json<OnlineImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let max = body.max.unwrap_or(30).clamp(1, 200);
    let token = stored_lichess_token(&state).await?;
    let has_token = token.is_some();
    let (imported, skipped) = fetch_and_import(
        &state,
        move || crate::accounts::lichess_games(&body.username, token.as_deref(), max),
        Some(has_token),
    )
    .await?;
    Ok(Json(
        serde_json::json!({ "imported": imported, "skipped": skipped }),
    ))
}

pub async fn import_chesscom(
    State(state): State<AppState>,
    Json(body): Json<OnlineImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let months = body.months.or(body.max).unwrap_or(1);
    let (imported, skipped) = fetch_and_import(
        &state,
        move || crate::accounts::chesscom_pgn(&body.username, months),
        None,
    )
    .await?;
    Ok(Json(
        serde_json::json!({ "imported": imported, "skipped": skipped }),
    ))
}
