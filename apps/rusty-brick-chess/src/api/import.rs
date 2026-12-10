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
    #[serde(default)]
    pub collection_id: Option<i64>,
}

pub async fn import_game(
    State(state): State<AppState>,
    Json(body): Json<ImportBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let ids = state.db.import_pgn(&body.pgn, body.collection_id)?;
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

fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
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

pub(super) fn stored_lichess_token(state: &AppState) -> Option<String> {
    crate::accounts::resolve_lichess_token(&state.db.settings().ok()?)
}

fn fetch_lichess_pgn(username: &str, max: u32, token: Option<&str>) -> anyhow::Result<String> {
    let url = format!(
        "https://lichess.org/api/games/user/{username}?max={}&pgnInJson=false&clocks=false&evals=false",
        max.clamp(1, 200)
    );
    let agent = crate::net::agent(crate::net::ARCHIVE);
    let mut request = agent.get(&url).header("Accept", "application/x-chess-pgn");
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut resp = request.call()?;
    Ok(resp.body_mut().read_to_string()?)
}

fn fetch_chesscom_pgn(username: &str, months: u32) -> anyhow::Result<String> {
    let agent = crate::net::agent(crate::net::ARCHIVE);
    let archives_url = format!("https://api.chess.com/pub/player/{username}/games/archives");
    let mut resp = agent.get(&archives_url).call()?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let urls: Vec<String> = v
        .get("archives")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|u| u.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let take = months.clamp(1, 12) as usize;
    let mut out = String::new();
    for url in urls.iter().rev().take(take) {
        let mut resp = agent.get(&format!("{url}/pgn")).call()?;
        out.push_str(&resp.body_mut().read_to_string()?);
        out.push_str("\n\n");
    }
    Ok(out)
}

pub async fn import_lichess(
    State(state): State<AppState>,
    Json(body): Json<OnlineImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_username(body.username.trim()) {
        return Err(ApiError::Internal(anyhow::anyhow!("invalid username")));
    }
    let username = body.username.trim().to_owned();
    let max = body.max.unwrap_or(30);
    let token = stored_lichess_token(&state);
    let has_token = token.is_some();
    let pgn =
        tokio::task::spawn_blocking(move || fetch_lichess_pgn(&username, max, token.as_deref()))
            .await
            .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?
            .map_err(|e| match lichess_auth_hint(&e, "game import", has_token) {
                Some(message) => ApiError::Upstream(message),
                None => ApiError::Internal(e),
            })?;
    let (ids, skipped) = state.db.import_pgn_lenient(&pgn, None)?;
    Ok(Json(
        serde_json::json!({ "imported": ids.len(), "skipped": skipped }),
    ))
}

pub async fn import_chesscom(
    State(state): State<AppState>,
    Json(body): Json<OnlineImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_username(body.username.trim()) {
        return Err(ApiError::Internal(anyhow::anyhow!("invalid username")));
    }
    let username = body.username.trim().to_owned();
    let months = body.months.or(body.max).unwrap_or(1);
    let pgn = tokio::task::spawn_blocking(move || fetch_chesscom_pgn(&username, months))
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    let (ids, skipped) = state.db.import_pgn_lenient(&pgn, None)?;
    Ok(Json(
        serde_json::json!({ "imported": ids.len(), "skipped": skipped }),
    ))
}
