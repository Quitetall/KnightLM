//! Repertoires and their review cards.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Repertoire {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub cards: i64,
    pub due: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepertoireCard {
    pub id: i64,
    pub repertoire_id: i64,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub due_at: String,
    pub interval_days: f64,
    pub ease: f64,
    pub reviews: i64,
    pub lapses: i64,
}

pub async fn repertoires() -> Result<Vec<Repertoire>, String> {
    let resp = Request::get("/api/repertoires")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn create_repertoire(name: &str, color: &str) -> Result<Repertoire, String> {
    let resp = Request::post("/api/repertoires")
        .json(&serde_json::json!({ "name": name, "color": color }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn delete_repertoire(id: i64) -> Result<(), String> {
    let resp = Request::delete(&format!("/api/repertoires/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

pub async fn import_repertoire_pgn(id: i64, pgn: &str) -> Result<usize, String> {
    let resp = Request::post(&format!("/api/repertoires/{id}/import"))
        .json(&serde_json::json!({ "pgn": pgn }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(v["imported"].as_u64().unwrap_or(0) as usize)
}

pub async fn next_repertoire_card(id: i64) -> Result<Option<RepertoireCard>, String> {
    let resp = Request::get(&format!("/api/repertoires/{id}/next"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn review_repertoire_card(card_id: i64, correct: bool) -> Result<RepertoireCard, String> {
    let resp = Request::post("/api/repertoires/review")
        .json(&serde_json::json!({ "card_id": card_id, "correct": correct }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn import_repertoire_game(repertoire_id: i64, game_id: i64) -> Result<usize, String> {
    let resp = Request::post(&format!(
        "/api/repertoires/{repertoire_id}/import-game/{game_id}"
    ))
    .send()
    .await
    .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(v["imported"].as_u64().unwrap_or(0) as usize)
}
