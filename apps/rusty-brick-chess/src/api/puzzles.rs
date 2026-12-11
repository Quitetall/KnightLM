use super::*;

pub async fn stats(State(state): State<AppState>) -> Result<Json<rbc_db::Stats>, ApiError> {
    Ok(Json(state.with_db(|db| db.stats()).await?))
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
    let limit = q.limit.unwrap_or(10).min(100);
    Ok(Json(
        state.with_db(move |db| db.puzzle_attempts(limit)).await?,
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
    let rating = match q.rating {
        Some(rating) => rating,
        None => effective(&state).await?.puzzle_rating,
    };
    Ok(Json(
        state
            .with_db(move |db| db.next_puzzle(Some(rating), q.theme.as_deref()))
            .await?,
    ))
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
        .with_db(|db| db.puzzle_themes())
        .await?
        .into_iter()
        .map(|(theme, count)| ThemeCount { theme, count })
        .collect();
    Ok(Json(themes))
}

#[derive(Deserialize)]
pub struct PuzzleAttemptBody {
    pub puzzle_id: String,
    pub solved: bool,
}

pub async fn puzzle_attempt(
    State(state): State<AppState>,
    Json(body): Json<PuzzleAttemptBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (before, after) = state
        .with_db(move |db| db.record_puzzle_attempt(&body.puzzle_id, body.solved))
        .await?;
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
    let n = state
        .with_db(move |db| db.import_puzzles_csv(&body.csv))
        .await?;
    Ok(Json(serde_json::json!({ "imported": n })))
}
