//! Linked external accounts.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct AccountProfile {
    pub username: String,
    pub name: Option<String>,
    pub url: Option<String>,
    pub rating: Option<i32>,
    pub games: Option<i64>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AccountState {
    pub provider: String,
    pub linked: bool,
    pub username: Option<String>,
    pub has_token: bool,
    pub profile: Option<AccountProfile>,
}

pub async fn accounts() -> Result<Vec<AccountState>, String> {
    let resp = Request::get("/api/accounts")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn link_account(
    provider: &str,
    username: &str,
    token_ref: Option<&str>,
) -> Result<Vec<AccountState>, String> {
    let resp = Request::post("/api/accounts/link")
        .json(&serde_json::json!({
            "provider": provider,
            "username": username,
            "token_ref": token_ref,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn unlink_account(provider: &str) -> Result<Vec<AccountState>, String> {
    let resp = Request::post("/api/accounts/unlink")
        .json(&serde_json::json!({ "provider": provider }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn import_account(provider: &str, max: u32) -> Result<usize, String> {
    let resp = Request::post("/api/accounts/import")
        .json(&serde_json::json!({ "provider": provider, "max": max }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(value["imported"].as_u64().unwrap_or(0) as usize)
}
