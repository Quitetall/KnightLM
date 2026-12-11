use super::*;

#[derive(Serialize)]
pub struct AccountView {
    pub provider: String,
    pub linked: bool,
    pub username: Option<String>,
    pub has_token: bool,
    pub profile: Option<crate::accounts::Profile>,
}

fn accounts_view(db: &Db) -> anyhow::Result<Vec<AccountView>> {
    let stored = db.settings()?;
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
    Ok(vec![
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
    ])
}

pub async fn accounts(State(state): State<AppState>) -> Result<Json<Vec<AccountView>>, ApiError> {
    Ok(Json(state.with_db(accounts_view).await?))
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

/// Whether `provider` is Lichess (or else Chess.com); anything else is refused.
fn is_lichess(provider: &str) -> Result<bool, ApiError> {
    match provider.to_lowercase().as_str() {
        "lichess" => Ok(true),
        "chesscom" => Ok(false),
        other => Err(ApiError::BadRequest(format!("unknown provider: {other}"))),
    }
}

pub async fn link_account(
    State(state): State<AppState>,
    Json(body): Json<LinkBody>,
) -> Result<Json<Vec<AccountView>>, ApiError> {
    let lichess = is_lichess(&body.provider)?;
    let reference = body
        .token_ref
        .filter(|value| lichess && !value.trim().is_empty());
    // A keyring reference runs secret-tool, which can wait on an unlock prompt,
    // and the profile is a network call: both stay off the async workers.
    let (token_ref, profile) = tokio::task::spawn_blocking(move || {
        let (token_ref, token) = reference
            .map(|reference| crate::accounts::validate_token_ref(&reference))
            .transpose()
            .map_err(ApiError::BadRequest)?
            .unzip();
        let profile = if lichess {
            crate::accounts::lichess_profile(&body.username, token.as_deref())
                .map_err(|e| lichess_error(e, "linking this account", token.is_some()))?
        } else {
            crate::accounts::chesscom_profile(&body.username)?
        };
        Ok::<_, ApiError>((token_ref, profile))
    })
    .await??;
    let (user_key, profile_key) = if lichess {
        ("lichess_user", "lichess_profile")
    } else {
        ("chesscom_user", "chesscom_profile")
    };
    let mut changes = vec![
        (user_key, Some(profile.username.clone())),
        (profile_key, Some(serde_json::to_string(&profile)?)),
    ];
    if let Some(reference) = token_ref {
        changes.push((crate::accounts::TOKEN_REF_SETTING, Some(reference)));
        changes.push((crate::accounts::LEGACY_TOKEN_SETTING, None));
    }
    let view = state
        .with_db(move |db| {
            let changes: Vec<_> = changes.iter().map(|(k, v)| (*k, v.as_deref())).collect();
            db.set_settings(&changes)?;
            accounts_view(db)
        })
        .await?;
    Ok(Json(view))
}

#[derive(Deserialize)]
pub struct ProviderBody {
    pub provider: String,
}

pub async fn unlink_account(
    State(state): State<AppState>,
    Json(body): Json<ProviderBody>,
) -> Result<Json<Vec<AccountView>>, ApiError> {
    let changes: &[(&str, Option<&str>)] = match body.provider.to_lowercase().as_str() {
        "lichess" => &[
            ("lichess_user", Some("")),
            (crate::accounts::TOKEN_REF_SETTING, None),
            (crate::accounts::LEGACY_TOKEN_SETTING, None),
            ("lichess_profile", Some("")),
        ],
        "chesscom" => &[("chesscom_user", Some("")), ("chesscom_profile", Some(""))],
        _ => &[],
    };
    let view = state
        .with_db(move |db| {
            db.set_settings(changes)?;
            accounts_view(db)
        })
        .await?;
    Ok(Json(view))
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
    let lichess = is_lichess(&body.provider)?;
    let max = body.max.unwrap_or(50).clamp(1, 500);
    let (username, token) = state
        .with_db(move |db| {
            let stored = db.settings()?;
            let user_key = if lichess {
                "lichess_user"
            } else {
                "chesscom_user"
            };
            let username = stored.get(user_key).map(|u| u.trim().to_owned());
            let token = lichess
                .then(|| crate::accounts::resolve_lichess_token(&stored))
                .flatten();
            Ok((username.unwrap_or_default(), token))
        })
        .await?;
    if username.is_empty() {
        return Err(ApiError::BadRequest("link an account first".into()));
    }
    let has_token = token.as_deref().is_some_and(|t| !t.trim().is_empty());
    let (imported, skipped) = fetch_and_import(
        &state,
        move || {
            if lichess {
                crate::accounts::lichess_games(&username, token.as_deref(), max)
            } else {
                crate::accounts::chesscom_pgn(&username, 1)
                    .map(|pgn| crate::accounts::trim_games(&pgn, max))
            }
        },
        lichess.then_some(has_token),
    )
    .await?;
    Ok(Json(serde_json::json!({
        "imported": imported,
        "skipped": skipped,
        "provider": body.provider.to_lowercase(),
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
    let payload = state.with_db(move |db| db.load_session(&q.client)).await?;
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
    let legacy = state.with_db(|db| db.legacy_session_count()).await?;
    Ok(Json(serde_json::json!({
        "reset": legacy > 0,
        "legacy_sessions": legacy,
    })))
}

/// The largest saved session (the open boards and tabs, as JSON).
pub const MAX_SESSION_PAYLOAD: usize = 2_000_000;
/// The request body limit of `PUT /api/session`. The payload travels as a JSON
/// string, and escaping JSON text in a string at most doubles it.
pub const SESSION_BODY_LIMIT: usize = 2 * MAX_SESSION_PAYLOAD + 64 * 1024;

pub async fn put_session(
    State(state): State<AppState>,
    Json(body): Json<SessionBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_client(&body.client) {
        return Err(ApiError::BadRequest("invalid client id".into()));
    }
    if body.payload.len() > MAX_SESSION_PAYLOAD {
        return Err(ApiError::BadRequest("session payload is too large".into()));
    }
    state
        .with_db(move |db| db.save_session(&body.client, &body.payload))
        .await?;
    Ok(Json(serde_json::json!({ "saved": true })))
}
