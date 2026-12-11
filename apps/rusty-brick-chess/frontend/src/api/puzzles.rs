//! Puzzles and attempts.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: String,
    pub moves_san: String,
    pub rating: i32,
    pub themes: Option<String>,
}

pub async fn next_puzzle(
    rating: Option<i32>,
    theme: Option<&str>,
) -> Result<Option<Puzzle>, String> {
    let mut url = "/api/puzzles/next".to_owned();
    let mut sep = '?';
    if let Some(r) = rating {
        url.push_str(&format!("{sep}rating={r}"));
        sep = '&';
    }
    if let Some(theme) = theme.filter(|t| !t.is_empty()) {
        url.push_str(&format!("{sep}theme={}", encode(theme)));
    }
    get(&url).json().await
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThemeCount {
    pub theme: String,
    pub count: i64,
}

pub async fn puzzle_themes() -> Result<Vec<ThemeCount>, String> {
    get("/api/puzzles/themes").json().await
}

pub async fn puzzle_attempt(
    puzzle_id: &str,
    puzzle_rating: i32,
    solved: bool,
) -> Result<(i32, i32), String> {
    let body = json!({
        "puzzle_id": puzzle_id,
        "puzzle_rating": puzzle_rating,
        "solved": solved,
    });
    let v: Value = post("/api/puzzles/attempt", &body).json().await?;
    Ok((
        v["rating_before"].as_i64().unwrap_or(0) as i32,
        v["rating_after"].as_i64().unwrap_or(0) as i32,
    ))
}

pub async fn import_puzzles(csv: &str) -> Result<usize, String> {
    #[derive(Deserialize)]
    struct Imported {
        imported: usize,
    }
    let r: Imported = post("/api/puzzles/import", &json!({ "csv": csv }))
        .json()
        .await?;
    Ok(r.imported)
}

#[derive(Debug, Clone, Deserialize)]
pub struct PuzzleAttempt {
    pub puzzle_id: String,
    pub solved: bool,
    pub rating_before: i32,
    pub rating_after: i32,
}

pub async fn puzzle_attempts(limit: u32) -> Result<Vec<PuzzleAttempt>, String> {
    get(&format!("/api/puzzles/attempts?limit={limit}"))
        .json()
        .await
}
