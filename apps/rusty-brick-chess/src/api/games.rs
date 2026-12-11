use super::*;

#[derive(Deserialize)]
pub struct ProfileQuery {
    pub player: String,
}

#[derive(Serialize)]
pub struct Profile {
    pub name: String,
    pub games: i64,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub unfinished: i64,
    pub score_pct: f32,
}

pub async fn profile(
    State(state): State<AppState>,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<Profile>, ApiError> {
    let name = q.player.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::BadRequest("player is required".into()));
    }
    let names = vec![name.clone()];
    let record = state.with_db(move |db| db.player_record(&names)).await?;
    let mut out = Profile {
        name,
        games: record.games as _,
        as_white: record.as_white as _,
        as_black: record.as_black as _,
        wins: record.wins as _,
        draws: record.draws as _,
        losses: record.losses as _,
        unfinished: record.unfinished as _,
        score_pct: 0.0,
    };
    let decided = out.wins + out.draws + out.losses;
    if decided > 0 {
        out.score_pct = (out.wins as f32 + out.draws as f32 * 0.5) / decided as f32 * 100.0;
    }
    Ok(Json(out))
}

pub async fn list_games(
    State(state): State<AppState>,
    Query(q): Query<GameQuery>,
) -> Result<Json<QueryResponse>, ApiError> {
    Ok(Json(state.with_db(move |db| db.query(&q)).await?))
}

pub async fn get_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Game>, ApiError> {
    state
        .with_db(move |db| db.get(id))
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

/// The game as `edit` left it; `edit` says whether it found the game.
async fn edited(
    state: &AppState,
    id: i64,
    edit: impl FnOnce(&Db) -> anyhow::Result<bool> + Send + 'static,
) -> Result<Json<Game>, ApiError> {
    state
        .with_db(move |db| if edit(db)? { db.get(id) } else { Ok(None) })
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn update_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(tags): Json<GameTags>,
) -> Result<Json<Game>, ApiError> {
    edited(&state, id, move |db| db.update_tags(id, &tags)).await
}

#[derive(Deserialize)]
pub struct TreeBody {
    pub pgn: String,
}

#[derive(Deserialize)]
pub struct PathBody {
    pub path: String,
}

#[derive(Deserialize)]
pub struct AddMoveBody {
    pub parent: String,
    pub san: String,
    #[serde(default)]
    pub clock: Option<String>,
}

pub async fn add_tree_move(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<AddMoveBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (game, path) = state
        .with_db(move |db| db.add_tree_move(id, &body.parent, &body.san, body.clock.as_deref()))
        .await?;
    Ok(Json(serde_json::json!({ "game": game, "path": path })))
}

pub async fn update_tree(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TreeBody>,
) -> Result<Json<Game>, ApiError> {
    edited(&state, id, move |db| db.update_pgn_tree(id, &body.pgn)).await
}

pub async fn delete_tree_node(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathBody>,
) -> Result<Json<Game>, ApiError> {
    edited(&state, id, move |db| db.delete_tree_node(id, &body.path)).await
}

pub async fn promote_variation(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathBody>,
) -> Result<Json<Game>, ApiError> {
    edited(&state, id, move |db| db.promote_variation(id, &body.path)).await
}

#[derive(Deserialize)]
pub struct TruncateBody {
    pub ply: usize,
}

pub async fn truncate_moves(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TruncateBody>,
) -> Result<Json<Game>, ApiError> {
    edited(&state, id, move |db| db.truncate_mainline(id, body.ply)).await
}

pub async fn game_pgn(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let pgn = state
        .with_db(move |db| db.export_pgn(id))
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "application/x-chess-pgn")], pgn).into_response())
}

pub async fn delete_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.with_db(move |db| db.delete_game(id)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn game_evals(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Vec<rbc_db::EvalRow>>, ApiError> {
    let rows = state
        .with_db(move |db| match q.depth {
            Some(depth) => db.evals(id, depth),
            None => db.evals_latest(id),
        })
        .await?;
    Ok(Json(rows))
}
