//! Accounts on chess websites a person links to import their games.

use serde::{Deserialize, Serialize};

/// `POST /api/accounts/link`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkAccount {
    pub provider: String,
    pub username: String,
    /// A token REFERENCE: an environment variable name or
    /// `keyring:<service>/<account>`. A raw token is refused and never stored.
    #[serde(default)]
    pub token_ref: Option<String>,
}

/// `POST /api/accounts/unlink`: the website to forget.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnlinkAccount {
    pub provider: String,
}

/// `POST /api/accounts/import`: the linked account's latest games.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountImport {
    pub provider: String,
    #[serde(default)]
    pub max: Option<u32>,
}

/// What an account import did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountImported {
    pub imported: usize,
    pub skipped: usize,
    pub provider: String,
}
