//! Collections, databases, stats and external imports.

use super::*;

pub use rbc_wire::{Collection, DatabaseInfo, Stats};
use rbc_wire::{Named, OnlineImport, OnlineImported};

pub async fn collections() -> Result<Vec<Collection>, String> {
    get("/api/collections").json().await
}

pub async fn create_collection(name: &str) -> Result<Collection, String> {
    post("/api/collections", &Named { name: name.into() })
        .json()
        .await
}

pub async fn add_to_collection(collection_id: i64, game_id: i64) -> Result<(), String> {
    post_empty(&format!("/api/collections/{collection_id}/games/{game_id}"))
        .on_game()
        .await
        .map(drop)
}

pub async fn databases() -> Result<Vec<DatabaseInfo>, String> {
    get("/api/databases").json().await
}

pub async fn create_database(name: &str) -> Result<(), String> {
    switching(post("/api/databases", &Named { name: name.into() })).await
}

pub async fn switch_database(name: &str) -> Result<(), String> {
    switching(post("/api/databases/switch", &Named { name: name.into() })).await
}

/// A switch is refused with a conflict only while an Assistant reply is
/// being written.
async fn switching(call: Call) -> Result<(), String> {
    let request = call.0.map_err(|e| e.to_string())?;
    let response = request.send().await.map_err(|e| e.to_string())?;
    if response.status() == 409 {
        return Err(i18n::t(&page_lang(), "api.switch_during_reply").into());
    }
    checked(response).await.map(drop)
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
    let body = OnlineImport {
        username: username.into(),
        max: Some(max),
        months: None,
    };
    let done: OnlineImported = post(&format!("/api/import/{provider}"), &body)
        .json()
        .await?;
    Ok((done.imported, done.skipped))
}

pub async fn rename_collection(id: i64, name: &str) -> Result<(), String> {
    patch(
        &format!("/api/collections/{id}"),
        &Named { name: name.into() },
    )
    .done()
    .await
}

pub async fn delete_collection(id: i64) -> Result<(), String> {
    delete(&format!("/api/collections/{id}")).done().await
}
