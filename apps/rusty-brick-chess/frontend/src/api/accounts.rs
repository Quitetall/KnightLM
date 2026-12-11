//! Linked external accounts.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct AccountProfile {
    pub username: String,
    pub name: Option<String>,
    pub rating: Option<i32>,
    pub games: Option<i64>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AccountState {
    pub provider: String,
    pub linked: bool,
    pub profile: Option<AccountProfile>,
}

pub async fn accounts() -> Result<Vec<AccountState>, String> {
    get("/api/accounts").json().await
}

pub async fn link_account(
    provider: &str,
    username: &str,
    token_ref: Option<&str>,
) -> Result<Vec<AccountState>, String> {
    post(
        "/api/accounts/link",
        &json!({ "provider": provider, "username": username, "token_ref": token_ref }),
    )
    .json()
    .await
}

pub async fn unlink_account(provider: &str) -> Result<Vec<AccountState>, String> {
    post("/api/accounts/unlink", &json!({ "provider": provider }))
        .json()
        .await
}

pub async fn import_account(provider: &str, max: u32) -> Result<usize, String> {
    let value: Value = post(
        "/api/accounts/import",
        &json!({ "provider": provider, "max": max }),
    )
    .json()
    .await?;
    Ok(value["imported"].as_u64().unwrap_or(0) as usize)
}
