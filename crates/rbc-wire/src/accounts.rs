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

/// What a website says about a linked account. Kept in the settings table as
/// JSON when the account is linked, so this is stored data as well.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountProfile {
    pub username: String,
    pub name: Option<String>,
    pub url: Option<String>,
    pub rating: Option<i32>,
    pub games: Option<i64>,
    pub status: Option<String>,
}

/// One website's account as `GET /api/accounts` lists it: whether a token
/// reference is on file, never the token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountView {
    pub provider: String,
    pub linked: bool,
    pub username: Option<String>,
    pub has_token: bool,
    pub profile: Option<AccountProfile>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A linked account's profile sits in the settings table as this JSON, so
    /// a renamed field would lose every stored profile.
    #[test]
    fn a_stored_profile_keeps_its_json_shape() {
        let stored = json!({"username": "anna", "name": "Anna", "url": null,
            "rating": 1800, "games": 42, "status": null});
        let profile: AccountProfile = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(
            (profile.username.as_str(), profile.rating, profile.games),
            ("anna", Some(1800), Some(42))
        );
        assert_eq!(serde_json::to_value(&profile).unwrap(), stored);
    }
}
