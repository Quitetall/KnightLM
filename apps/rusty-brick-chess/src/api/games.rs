use super::*;

#[derive(Deserialize)]
pub struct ProfileQuery {
    pub player: String,
    #[serde(default)]
    pub limit: Option<u32>,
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
    pub recent: Vec<rbc_db::Game>,
}

pub async fn profile(
    State(state): State<AppState>,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<Profile>, ApiError> {
    let name = q.player.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::BadRequest("player is required".into()));
    }
    let query = rbc_db::GameQuery {
        player: Some(name.clone()),
        sort: Some("newest".into()),
        limit: Some(q.limit.unwrap_or(12).clamp(1, 100)),
        ..Default::default()
    };
    let all = state.db.query(&rbc_db::GameQuery {
        player: Some(name.clone()),
        limit: Some(100_000),
        ..Default::default()
    })?;
    let mut out = Profile {
        name,
        games: all.total,
        as_white: 0,
        as_black: 0,
        wins: 0,
        draws: 0,
        losses: 0,
        unfinished: 0,
        score_pct: 0.0,
        recent: state.db.query(&query)?.games,
    };
    for game in &all.games {
        let white = game.white.eq_ignore_ascii_case(&out.name);
        if white {
            out.as_white += 1;
        } else if game.black.eq_ignore_ascii_case(&out.name) {
            out.as_black += 1;
        }
        match game.result.as_str() {
            "1-0" if white => out.wins += 1,
            "0-1" if !white => out.wins += 1,
            "1/2-1/2" => out.draws += 1,
            "*" => out.unfinished += 1,
            _ => out.losses += 1,
        }
    }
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
    Ok(Json(state.db.query(&q)?))
}

pub async fn get_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Game>, ApiError> {
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn update_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(tags): Json<GameTags>,
) -> Result<Json<Game>, ApiError> {
    if !state.db.update_tags(id, &tags)? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
pub struct MovesBody {
    pub moves: String,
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
    let (game, path) =
        state
            .db
            .add_tree_move(id, &body.parent, &body.san, body.clock.as_deref())?;
    Ok(Json(serde_json::json!({ "game": game, "path": path })))
}

pub async fn update_tree(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TreeBody>,
) -> Result<Json<Game>, ApiError> {
    if !state.db.update_pgn_tree(id, &body.pgn)? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn delete_tree_node(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathBody>,
) -> Result<Json<Game>, ApiError> {
    if !state.db.delete_tree_node(id, &body.path)? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn promote_variation(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathBody>,
) -> Result<Json<Game>, ApiError> {
    if !state.db.promote_variation(id, &body.path)? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn update_moves(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<MovesBody>,
) -> Result<Json<Game>, ApiError> {
    if !state.db.update_moves(id, &body.moves)? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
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
    let game = state.db.get(id)?.ok_or(ApiError::NotFound)?;
    let kept: Vec<&str> = game.moves.split_whitespace().take(body.ply).collect();
    if !state.db.update_moves(id, &kept.join(" "))? {
        return Err(ApiError::NotFound);
    }
    state.db.get(id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn game_pgn(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let pgn = state.db.export_pgn(id)?.ok_or(ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "application/x-chess-pgn")], pgn).into_response())
}

pub async fn delete_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.db.delete_game(id)? {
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
    let rows = match q.depth {
        Some(depth) => state.db.evals(id, depth)?,
        None => state.db.evals_latest(id)?,
    };
    Ok(Json(rows))
}
