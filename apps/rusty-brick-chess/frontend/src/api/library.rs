//! Collections, databases, stats and external imports.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub games: i64,
}

pub async fn collections() -> Result<Vec<Collection>, String> {
    let resp = Request::get("/api/collections")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn create_collection(name: &str) -> Result<Collection, String> {
    let resp = Request::post("/api/collections")
        .json(&serde_json::json!({ "name": name }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn add_to_collection(collection_id: i64, game_id: i64) -> Result<(), String> {
    let resp = Request::post(&format!("/api/collections/{collection_id}/games/{game_id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatabaseInfo {
    pub name: String,
    pub path: String,
    pub current: bool,
}

pub async fn databases() -> Result<Vec<DatabaseInfo>, String> {
    let resp = Request::get("/api/databases")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn create_database(name: &str) -> Result<(), String> {
    let resp = Request::post("/api/databases")
        .json(&serde_json::json!({ "name": name }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

pub async fn switch_database(name: &str) -> Result<(), String> {
    let resp = Request::post("/api/databases/switch")
        .json(&serde_json::json!({ "name": name }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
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
    let resp = Request::get("/api/stats")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn import_lichess(username: &str, max: u32) -> Result<(usize, usize), String> {
    let resp = Request::post("/api/import/lichess")
        .json(&serde_json::json!({ "username": username, "max": max }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok((
        v["imported"].as_u64().unwrap_or(0) as usize,
        v["skipped"].as_u64().unwrap_or(0) as usize,
    ))
}

pub async fn import_chesscom(username: &str, months: u32) -> Result<(usize, usize), String> {
    let resp = Request::post("/api/import/chesscom")
        .json(&serde_json::json!({ "username": username, "months": months }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok((
        v["imported"].as_u64().unwrap_or(0) as usize,
        v["skipped"].as_u64().unwrap_or(0) as usize,
    ))
}

pub async fn rename_collection(id: i64, name: &str) -> Result<(), String> {
    let resp = Request::patch(&format!("/api/collections/{id}"))
        .json(&serde_json::json!({ "name": name }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

pub async fn delete_collection(id: i64) -> Result<(), String> {
    let resp = Request::delete(&format!("/api/collections/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}
