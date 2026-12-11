use super::*;

#[derive(Deserialize)]
pub struct PositionQuery {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub partial: bool,
}

pub async fn positions(
    State(state): State<AppState>,
    Query(q): Query<PositionQuery>,
) -> Result<Json<Vec<Game>>, ApiError> {
    let variant = rbc_db::normalize_variant(q.variant.as_deref());
    let games = state
        .with_db(move |db| {
            if q.partial {
                db.search_position_partial(&q.fen)
            } else if variant == "standard" || variant == "chess960" {
                db.search_position(&q.fen)
            } else {
                db.search_position_variant(&q.fen, &variant)
            }
        })
        .await?;
    Ok(Json(games))
}

pub async fn annotations(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Annotation>>, ApiError> {
    Ok(Json(state.with_db(move |db| db.annotations(id)).await?))
}

/// An annotation on the game named in the path; a `game_id` in the body, as
/// older clients sent, is ignored.
#[derive(Deserialize)]
pub struct AnnotationBody {
    pub ply: i64,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub nag: Option<i64>,
    #[serde(default)]
    pub shapes: Option<String>,
}

pub async fn add_annotation(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<AnnotationBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let input = AnnotationInput {
        game_id: id,
        ply: body.ply,
        path: body.path,
        comment: body.comment,
        nag: body.nag,
        shapes: body.shapes,
    };
    let added = state
        .with_db(move |db| match db.get(id)? {
            Some(_) => db.add_annotation(&input).map(Some),
            None => Ok(None),
        })
        .await?;
    let id = added.ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "id": id }))))
}

#[derive(Deserialize)]
pub struct OpeningQuery {
    pub fen: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

fn parse_lichess_explorer(body: &str) -> Option<rbc_db::Explorer> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let opening = v.get("opening");
    Some(rbc_db::Explorer {
        eco: opening
            .and_then(|o| o.get("eco"))
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        name: opening
            .and_then(|o| o.get("name"))
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        continuations: v
            .get("moves")?
            .as_array()?
            .iter()
            .map(|m| {
                let num = |k: &str| m.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
                rbc_db::Continuation {
                    uci: m
                        .get("uci")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    san: m
                        .get("san")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    games: num("white") + num("draws") + num("black"),
                    white: num("white"),
                    draw: num("draws"),
                    black: num("black"),
                }
            })
            .collect(),
    })
}

fn fetch_lichess_explorer(fen: &str, source: &str, token: Option<&str>) -> anyhow::Result<String> {
    let encoded = crate::net::url_component(fen);
    let url = if source == "masters" {
        format!("https://explorer.lichess.ovh/masters?fen={encoded}&moves=12")
    } else {
        format!(
            "https://explorer.lichess.ovh/lichess?fen={encoded}&speeds=blitz,rapid,classical&ratings=1600,1800,2000,2200&moves=12"
        )
    };
    let agent = crate::net::agent(crate::net::LOOKUP);
    let mut request = agent.get(&url).header("Accept", "application/json");
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut resp = request.call()?;
    Ok(resp.body_mut().read_to_string()?)
}

pub async fn openings(
    State(state): State<AppState>,
    Query(q): Query<OpeningQuery>,
) -> Result<Json<rbc_db::Explorer>, ApiError> {
    if let Some(source) = q
        .source
        .as_deref()
        .filter(|s| *s == "lichess" || *s == "masters")
    {
        let fen = q.fen.clone();
        let source = source.to_owned();
        let key = (source.clone(), fen.clone());
        // A cache that cannot be read is a miss: fetch instead.
        let cached = state
            .with_db(move |db| Ok(db.cached_explorer(&key.0, &key.1).ok().flatten()))
            .await?;
        if let Some(e) = cached.as_deref().and_then(parse_lichess_explorer) {
            return Ok(Json(e));
        }
        let db = state.db.clone();
        let token = stored_lichess_token(&state).await?;
        let has_token = token.is_some();
        let fetched = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
            let body = fetch_lichess_explorer(&fen, &source, token.as_deref())?;
            db.cache_explorer(&source, &fen, &body)?;
            Ok(body)
        })
        .await;
        if let Ok(Ok(body)) = &fetched
            && let Some(e) = parse_lichess_explorer(body)
        {
            return Ok(Json(e));
        }
        // A refusal the user can fix (missing or bad token, rate limit) is
        // reported; offline or malformed upstream falls back to the local database.
        if let Ok(Err(e)) = &fetched
            && let Some(message) = lichess_auth_hint(e, "the opening explorer", has_token)
        {
            return Err(ApiError::Upstream(message));
        }
    }
    Ok(Json(state.with_db(move |db| db.explore(&q.fen)).await?))
}
