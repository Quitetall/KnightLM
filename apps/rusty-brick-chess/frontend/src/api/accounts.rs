//! Linked external accounts.

use super::*;
use rbc_wire::{AccountImport, AccountImported, LinkAccount, UnlinkAccount};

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
    let body = LinkAccount {
        provider: provider.into(),
        username: username.into(),
        token_ref: token_ref.map(str::to_owned),
    };
    post("/api/accounts/link", &body).json().await
}

pub async fn unlink_account(provider: &str) -> Result<Vec<AccountState>, String> {
    let body = UnlinkAccount {
        provider: provider.into(),
    };
    post("/api/accounts/unlink", &body).json().await
}

pub async fn import_account(provider: &str, max: u32) -> Result<usize, String> {
    let body = AccountImport {
        provider: provider.into(),
        max: Some(max),
    };
    let done: AccountImported = post("/api/accounts/import", &body).json().await?;
    Ok(done.imported)
}
