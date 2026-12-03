use super::*;

#[derive(Serialize)]
pub struct AccountView {
    pub provider: String,
    pub linked: bool,
    pub username: Option<String>,
    pub has_token: bool,
    pub profile: Option<crate::accounts::Profile>,
}

fn accounts_view(state: &AppState) -> Vec<AccountView> {
    let stored = state.db.settings().unwrap_or_default();
    let view = |provider: &str, user_key: &str, token_keys: &[&str], profile_key: &str| {
        let username = stored
            .get(user_key)
            .cloned()
            .filter(|value| !value.trim().is_empty());
        let profile = stored
            .get(profile_key)
            .and_then(|raw| serde_json::from_str(raw).ok());
        // True when a reference (or a not-yet-migrated legacy row) is on file;
        // the value itself is never part of this view.
        let has_token = token_keys.iter().any(|key| {
            stored
                .get(*key)
                .map(|token| !token.trim().is_empty())
                .unwrap_or(false)
        }) && !token_keys.is_empty();
        AccountView {
            provider: provider.to_owned(),
            linked: username.is_some(),
            username,
            has_token,
            profile,
        }
    };
    vec![
        view(
            "lichess",
            "lichess_user",
            &[
                crate::accounts::TOKEN_REF_SETTING,
                crate::accounts::LEGACY_TOKEN_SETTING,
            ],
            "lichess_profile",
        ),
        view("chesscom", "chesscom_user", &[], "chesscom_profile"),
    ]
}

pub async fn accounts(State(state): State<AppState>) -> Result<Json<Vec<AccountView>>, ApiError> {
    Ok(Json(accounts_view(&state)))
}

#[derive(Deserialize)]
pub struct LinkBody {
    pub provider: String,
    pub username: String,
    /// A token REFERENCE: an environment variable name or
    /// `keyring:<service>/<account>`. A raw token is refused and never stored.
    #[serde(default)]
    pub token_ref: Option<String>,
}

pub async fn link_account(
    State(state): State<AppState>,
    Json(body): Json<LinkBody>,
) -> Result<Json<Vec<AccountView>>, ApiError> {
    let provider = body.provider.to_lowercase();
    let username = body.username.trim().to_owned();
    let token_ref = match body.token_ref.filter(|value| !value.trim().is_empty()) {
        Some(reference) if provider == "lichess" => {
            Some(crate::accounts::validate_token_ref(&reference).map_err(ApiError::BadRequest)?)
        }
        _ => None,
    };
    let token = match token_ref.as_deref() {
        Some(reference) => crate::providers::resolve_secret(reference)
            .ok()
            .flatten()
            .map(|(value, _)| value),
        None => None,
    };
    let has_token = token.is_some();
    let is_lichess = provider == "lichess";
    let profile = tokio::task::spawn_blocking({
        let provider = provider.clone();
        let username = username.clone();
        let token = token.clone();
        move || -> anyhow::Result<crate::accounts::Profile> {
            match provider.as_str() {
                "lichess" => crate::accounts::lichess_profile(&username, token.as_deref()),
                "chesscom" => crate::accounts::chesscom_profile(&username),
                other => anyhow::bail!("unknown provider: {other}"),
            }
        }
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?
    .map_err(|e| {
        match is_lichess
            .then(|| lichess_auth_hint(&e, "linking this account", has_token))
            .flatten()
        {
            Some(message) => ApiError::Upstream(message),
            None => ApiError::Internal(e),
        }
    })?;
    match provider.as_str() {
        "lichess" => {
            state.db.set_setting("lichess_user", &profile.username)?;
            if let Some(reference) = token_ref {
                state
                    .db
                    .set_setting(crate::accounts::TOKEN_REF_SETTING, &reference)?;
                state
                    .db
                    .delete_setting(crate::accounts::LEGACY_TOKEN_SETTING)?;
            }
            state
                .db
                .set_setting("lichess_profile", &serde_json::to_string(&profile)?)?;
        }
        "chesscom" => {
            state.db.set_setting("chesscom_user", &profile.username)?;
            state
                .db
                .set_setting("chesscom_profile", &serde_json::to_string(&profile)?)?;
        }
        _ => {}
    }
    Ok(Json(accounts_view(&state)))
}

#[derive(Deserialize)]
pub struct ProviderBody {
    pub provider: String,
}

pub async fn unlink_account(
    State(state): State<AppState>,
    Json(body): Json<ProviderBody>,
) -> Result<Json<Vec<AccountView>>, ApiError> {
    match body.provider.to_lowercase().as_str() {
        "lichess" => {
            state.db.set_setting("lichess_user", "")?;
            state
                .db
                .delete_setting(crate::accounts::TOKEN_REF_SETTING)?;
            state
                .db
                .delete_setting(crate::accounts::LEGACY_TOKEN_SETTING)?;
            state.db.set_setting("lichess_profile", "")?;
        }
        "chesscom" => {
            state.db.set_setting("chesscom_user", "")?;
            state.db.set_setting("chesscom_profile", "")?;
        }
        _ => {}
    }
    Ok(Json(accounts_view(&state)))
}

#[derive(Deserialize)]
pub struct AccountImportBody {
    pub provider: String,
    #[serde(default)]
    pub max: Option<u32>,
}

pub async fn import_account_games(
    State(state): State<AppState>,
    Json(body): Json<AccountImportBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let stored = state.db.settings()?;
    let provider = body.provider.to_lowercase();
    let max = body.max.unwrap_or(50).clamp(1, 500);
    let (username, token) = match provider.as_str() {
        "lichess" => (
            stored
                .get("lichess_user")
                .cloned()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            crate::accounts::resolve_lichess_token(&stored),
        ),
        "chesscom" => (
            stored
                .get("chesscom_user")
                .cloned()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            None,
        ),
        other => return Err(ApiError::BadRequest(format!("unknown provider: {other}"))),
    };
    if username.is_empty() {
        return Err(ApiError::BadRequest("link an account first".into()));
    }
    let has_token = token.as_deref().is_some_and(|t| !t.trim().is_empty());
    let is_lichess = provider == "lichess";
    let pgn = tokio::task::spawn_blocking({
        let provider = provider.clone();
        let username = username.clone();
        move || -> anyhow::Result<String> {
            match provider.as_str() {
                "lichess" => crate::accounts::lichess_games(&username, token.as_deref(), max),
                "chesscom" => crate::accounts::chesscom_latest_pgn(&username)
                    .map(|pgn| crate::accounts::trim_games(&pgn, max)),
                _ => anyhow::bail!("unknown provider"),
            }
        }
    })
    .await
    .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?
    .map_err(|e| {
        match is_lichess
            .then(|| lichess_auth_hint(&e, "game import", has_token))
            .flatten()
        {
            Some(message) => ApiError::Upstream(message),
            None => ApiError::Internal(e),
        }
    })?;
    let db = state.db.clone();
    let (imported, skipped) =
        tokio::task::spawn_blocking(move || db.import_pgn_lenient(&pgn, None))
            .await
            .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(serde_json::json!({
        "imported": imported.len(),
        "skipped": skipped,
        "provider": provider,
    })))
}

#[derive(Deserialize)]
pub struct SessionQuery {
    pub client: String,
}

#[derive(Deserialize)]
pub struct SessionBody {
    pub client: String,
    pub payload: String,
}

fn valid_client(client: &str) -> bool {
    (8..=64).contains(&client.len())
        && client
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub async fn get_session(
    State(state): State<AppState>,
    Query(q): Query<SessionQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_client(&q.client) {
        return Err(ApiError::BadRequest("invalid client id".into()));
    }
    let payload = state.db.load_session(&q.client)?;
    Ok(Json(serde_json::json!({ "payload": payload })))
}

/// `GET /api/session/notice`
///
/// Whether this database was reset into schema v4, and how many old sessions
/// the reset set aside. The app shows this once so nobody wonders where their
/// tabs went.
pub async fn session_notice(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let legacy = state.db.legacy_session_count()?;
    Ok(Json(serde_json::json!({
        "reset": legacy > 0,
        "legacy_sessions": legacy,
    })))
}

pub async fn put_session(
    State(state): State<AppState>,
    Json(body): Json<SessionBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_client(&body.client) {
        return Err(ApiError::BadRequest("invalid client id".into()));
    }
    if body.payload.len() > 2_000_000 {
        return Err(ApiError::BadRequest("session payload is too large".into()));
    }
    state.db.save_session(&body.client, &body.payload)?;
    Ok(Json(serde_json::json!({ "saved": true })))
}
