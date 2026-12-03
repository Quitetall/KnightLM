use super::*;

pub async fn stats(State(state): State<AppState>) -> Result<Json<rbc_db::Stats>, ApiError> {
    Ok(Json(state.db.stats()?))
}

#[derive(Deserialize)]
pub struct LimitQuery {
    #[serde(default)]
    pub limit: Option<u32>,
}

pub async fn puzzle_attempts(
    State(state): State<AppState>,
    Query(q): Query<LimitQuery>,
) -> Result<Json<Vec<rbc_db::PuzzleAttempt>>, ApiError> {
    Ok(Json(
        state.db.puzzle_attempts(q.limit.unwrap_or(10).min(100))?,
    ))
}

#[derive(Deserialize)]
pub struct PuzzleQuery {
    #[serde(default)]
    pub rating: Option<i32>,
    #[serde(default)]
    pub theme: Option<String>,
}

pub async fn next_puzzle(
    State(state): State<AppState>,
    Query(q): Query<PuzzleQuery>,
) -> Result<Json<Option<rbc_db::Puzzle>>, ApiError> {
    let rating = q.rating.or(Some(effective(&state).puzzle_rating));
    Ok(Json(state.db.next_puzzle(rating, q.theme.as_deref())?))
}

pub async fn get_puzzle(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<rbc_db::Puzzle>, ApiError> {
    state
        .db
        .get_puzzle(&id)?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Serialize)]
pub struct ThemeCount {
    pub theme: String,
    pub count: i64,
}

pub async fn puzzle_themes(
    State(state): State<AppState>,
) -> Result<Json<Vec<ThemeCount>>, ApiError> {
    let themes = state
        .db
        .puzzle_themes()?
        .into_iter()
        .map(|(theme, count)| ThemeCount { theme, count })
        .collect();
    Ok(Json(themes))
}

#[derive(Deserialize)]
pub struct PuzzleAttemptBody {
    pub puzzle_id: String,
    pub puzzle_rating: i32,
    pub solved: bool,
}

pub async fn puzzle_attempt(
    State(state): State<AppState>,
    Json(body): Json<PuzzleAttemptBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (before, after) =
        state
            .db
            .record_puzzle_attempt(&body.puzzle_id, body.puzzle_rating, body.solved)?;
    Ok(Json(serde_json::json!({
        "rating_before": before,
        "rating_after": after,
    })))
}

#[derive(Deserialize)]
pub struct PuzzleImport {
    pub csv: String,
}

pub async fn import_puzzles(
    State(state): State<AppState>,
    Json(body): Json<PuzzleImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let n = state.db.import_puzzles_csv(&body.csv)?;
    Ok(Json(serde_json::json!({ "imported": n })))
}
