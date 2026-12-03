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
    pub game_url: Option<String>,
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
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThemeCount {
    pub theme: String,
    pub count: i64,
}

pub async fn puzzle_themes() -> Result<Vec<ThemeCount>, String> {
    let resp = Request::get("/api/puzzles/themes")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn puzzle_attempt(
    puzzle_id: &str,
    puzzle_rating: i32,
    solved: bool,
) -> Result<(i32, i32), String> {
    let resp = Request::post("/api/puzzles/attempt")
        .json(&serde_json::json!({
            "puzzle_id": puzzle_id,
            "puzzle_rating": puzzle_rating,
            "solved": solved,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok((
        v["rating_before"].as_i64().unwrap_or(0) as i32,
        v["rating_after"].as_i64().unwrap_or(0) as i32,
    ))
}

pub async fn import_puzzles(csv: &str) -> Result<usize, String> {
    let resp = Request::post("/api/puzzles/import")
        .json(&serde_json::json!({ "csv": csv }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    #[derive(Deserialize)]
    struct Imported {
        imported: usize,
    }
    let r: Imported = resp.json().await.map_err(|e| e.to_string())?;
    Ok(r.imported)
}

#[derive(Debug, Clone, Deserialize)]
pub struct PuzzleAttempt {
    pub id: i64,
    pub puzzle_id: String,
    pub solved: bool,
    pub rating_before: i32,
    pub rating_after: i32,
    pub at: String,
}

pub async fn puzzle_attempts(limit: u32) -> Result<Vec<PuzzleAttempt>, String> {
    let resp = Request::get(&format!("/api/puzzles/attempts?limit={limit}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}
