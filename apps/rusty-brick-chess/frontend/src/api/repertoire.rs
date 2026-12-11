//! Repertoires and their review cards.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Repertoire {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub cards: i64,
    pub due: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepertoireCard {
    pub id: i64,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub interval_days: f64,
    pub ease: f64,
    pub reviews: i64,
    pub lapses: i64,
}

pub async fn repertoires() -> Result<Vec<Repertoire>, String> {
    get("/api/repertoires").json().await
}

pub async fn create_repertoire(name: &str, color: &str) -> Result<Repertoire, String> {
    post("/api/repertoires", &json!({ "name": name, "color": color }))
        .json()
        .await
}

pub async fn delete_repertoire(id: i64) -> Result<(), String> {
    delete(&format!("/api/repertoires/{id}")).done().await
}

pub async fn import_repertoire_pgn(id: i64, pgn: &str) -> Result<usize, String> {
    let v: Value = post(
        &format!("/api/repertoires/{id}/import"),
        &json!({ "pgn": pgn }),
    )
    .json()
    .await?;
    Ok(v["imported"].as_u64().unwrap_or(0) as usize)
}

pub async fn next_repertoire_card(id: i64) -> Result<Option<RepertoireCard>, String> {
    get(&format!("/api/repertoires/{id}/next")).json().await
}

pub async fn review_repertoire_card(card_id: i64, correct: bool) -> Result<RepertoireCard, String> {
    post(
        "/api/repertoires/review",
        &json!({ "card_id": card_id, "correct": correct }),
    )
    .json()
    .await
}

pub async fn import_repertoire_game(repertoire_id: i64, game_id: i64) -> Result<usize, String> {
    let v: Value = post_empty(&format!(
        "/api/repertoires/{repertoire_id}/import-game/{game_id}"
    ))
    .json()
    .await?;
    Ok(v["imported"].as_u64().unwrap_or(0) as usize)
}
