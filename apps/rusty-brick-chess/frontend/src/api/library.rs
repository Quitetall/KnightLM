//! Collections, databases, stats and external imports.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub games: i64,
}

pub async fn collections() -> Result<Vec<Collection>, String> {
    get("/api/collections").json().await
}

pub async fn create_collection(name: &str) -> Result<Collection, String> {
    post("/api/collections", &json!({ "name": name }))
        .json()
        .await
}

pub async fn add_to_collection(collection_id: i64, game_id: i64) -> Result<(), String> {
    post_empty(&format!("/api/collections/{collection_id}/games/{game_id}"))
        .done()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatabaseInfo {
    pub name: String,
    pub current: bool,
}

pub async fn databases() -> Result<Vec<DatabaseInfo>, String> {
    get("/api/databases").json().await
}

pub async fn create_database(name: &str) -> Result<(), String> {
    post("/api/databases", &json!({ "name": name }))
        .done()
        .await
}

pub async fn switch_database(name: &str) -> Result<(), String> {
    post("/api/databases/switch", &json!({ "name": name }))
        .done()
        .await
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Stats {
    pub games: i64,
    pub white_wins: i64,
    pub draws: i64,
    pub black_wins: i64,
    pub unfinished: i64,
    pub players: i64,
    pub events: i64,
    pub collections: i64,
    pub puzzles: i64,
    pub top_players: Vec<PlayerRow>,
    pub top_events: Vec<EventRow>,
}

pub async fn stats() -> Result<Stats, String> {
    get("/api/stats").json().await
}

/// Imports a public account's games: (imported, skipped). `provider` is
/// "lichess" or "chesscom"; the server reads `max` as a number of games for the
/// first and as a number of monthly archives for the second.
pub async fn import_online(
    provider: &str,
    username: &str,
    max: u32,
) -> Result<(usize, usize), String> {
    let v: Value = post(
        &format!("/api/import/{provider}"),
        &json!({ "username": username, "max": max }),
    )
    .json()
    .await?;
    Ok((
        v["imported"].as_u64().unwrap_or(0) as usize,
        v["skipped"].as_u64().unwrap_or(0) as usize,
    ))
}

pub async fn rename_collection(id: i64, name: &str) -> Result<(), String> {
    patch(&format!("/api/collections/{id}"), &json!({ "name": name }))
        .done()
        .await
}

pub async fn delete_collection(id: i64) -> Result<(), String> {
    delete(&format!("/api/collections/{id}")).done().await
}
