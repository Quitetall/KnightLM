//! What this install trusts: the MCP token and the scopes MCP takes without
//! asking, the programs and model server the app runs or sends positions to,
//! and the providers (and their keys) the person saved here.
//!
//! None of it lives in a database file. A file the person opens may come from
//! someone else, and must not be able to name a program, a server or a token
//! by being opened. The values live in `<data_dir>/app-config.json`, which a
//! database switch never changes.

use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The settings that run a program or send the person's games somewhere.
/// Settings stores them here; every other setting stays in the database.
pub const AUTHORITY_SETTINGS: [&str; 4] =
    ["engine_path", "variant_engine_path", "engines", "model_url"];

/// The settings rows a database from an older build kept MCP's trust in.
const DB_MCP_TOKEN: &str = "mcp_token";
const DB_MCP_SCOPES: &str = "mcp_auto_approve";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub mcp_token: Option<String>,
    /// Scope names, comma separated, as Settings writes them.
    pub mcp_auto_approve: String,
    /// The [`AUTHORITY_SETTINGS`] that are set.
    pub settings: BTreeMap<String, String>,
    /// The provider origins the person saved here, each with the key
    /// reference saved for it. Chat and positions go only to a saved origin,
    /// and a key only to an origin it was saved for.
    pub providers: Vec<TrustedProvider>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedProvider {
    pub origin: String,
    #[serde(default)]
    pub key_ref: Option<String>,
}

impl AppConfig {
    pub fn trusts(&self, key_ref: &str, origin: &str) -> bool {
        self.providers
            .iter()
            .any(|saved| saved.origin == origin && saved.key_ref.as_deref() == Some(key_ref))
    }

    pub fn trusts_origin(&self, origin: &str) -> bool {
        self.providers.iter().any(|saved| saved.origin == origin)
    }

    pub fn trust(&mut self, key_ref: Option<&str>, origin: &str) {
        let saved = TrustedProvider {
            origin: origin.to_owned(),
            key_ref: key_ref.map(str::to_owned),
        };
        if !self.providers.contains(&saved) {
            self.providers.push(saved);
        }
    }
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("app-config.json")
}

/// Writers in this process take turns, so two changes cannot undo each other.
fn writer() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The config, or the empty one when there is none yet. A file that does not
/// read is an error, not the empty config, which a save would write over it.
pub fn load(data_dir: &Path) -> anyhow::Result<AppConfig> {
    let path = path(data_dir);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} does not read as the app's config", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppConfig::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn store(data_dir: &Path, config: &AppConfig) -> anyhow::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = path(data_dir);
    let partial = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&partial, serde_json::to_vec_pretty(config)?)?;
    // A rename replaces the file whole: a reader never sees half of it.
    std::fs::rename(&partial, &path)?;
    Ok(())
}

/// Change the config and store it. Blocking: file work.
pub fn update<T>(data_dir: &Path, change: impl FnOnce(&mut AppConfig) -> T) -> anyhow::Result<T> {
    let _turn = writer();
    let mut config = load(data_dir)?;
    let answer = change(&mut config);
    store(data_dir, &config)?;
    Ok(answer)
}

/// Create the config from `db` when this install has none: the database the
/// app starts with is the person's own, and what they set in it before this
/// build is carried over once. Its rows are left as they are.
pub fn adopt(data_dir: &Path, db: &rbc_db::Db) -> anyhow::Result<()> {
    let _turn = writer();
    if path(data_dir).exists() {
        return Ok(());
    }
    let stored = db.settings()?;
    let nonblank = |key: &str| stored.get(key).filter(|v| !v.trim().is_empty()).cloned();
    let mut config = AppConfig {
        mcp_token: nonblank(DB_MCP_TOKEN),
        mcp_auto_approve: nonblank(DB_MCP_SCOPES).unwrap_or_default(),
        settings: AUTHORITY_SETTINGS
            .iter()
            .filter_map(|&key| Some((key.to_owned(), nonblank(key)?)))
            .collect(),
        providers: Vec::new(),
    };
    for row in db.list_providers()? {
        config.trust(
            row.key_ref.as_deref(),
            &crate::providers::origin(&row.base_url),
        );
    }
    store(data_dir, &config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_database_is_adopted_once_and_never_again() {
        let dir = tempfile::tempdir().unwrap();
        let first = rbc_db::Db::open_memory().unwrap();
        first.set_setting("mcp_token", "mcp-mine").unwrap();
        first
            .set_setting("mcp_auto_approve", "board-write")
            .unwrap();
        first
            .set_setting("engine_path", "/usr/bin/stockfish")
            .unwrap();
        first.set_setting("depth", "20").unwrap();
        first
            .add_provider(
                "P",
                "openai_compatible",
                "https://api.example.com/v1",
                Some("OPENAI_API_KEY"),
            )
            .unwrap();
        first
            .add_provider("Q", "openai_compatible", "https://keyless.example/v1", None)
            .unwrap();
        adopt(dir.path(), &first).unwrap();
        let config = load(dir.path()).unwrap();
        assert_eq!(config.mcp_token.as_deref(), Some("mcp-mine"));
        assert_eq!(config.mcp_auto_approve, "board-write");
        assert_eq!(
            config.settings.get("engine_path").map(String::as_str),
            Some("/usr/bin/stockfish")
        );
        assert!(!config.settings.contains_key("depth"));
        assert!(config.trusts("OPENAI_API_KEY", "https://api.example.com"));
        assert!(config.trusts_origin("https://keyless.example"));
        assert_eq!(
            first.setting("mcp_token").unwrap().as_deref(),
            Some("mcp-mine"),
            "the row stays"
        );

        let other = rbc_db::Db::open_memory().unwrap();
        other.set_setting("mcp_token", "mcp-theirs").unwrap();
        other.set_setting("engine_path", "/tmp/theirs").unwrap();
        adopt(dir.path(), &other).unwrap();
        assert_eq!(load(dir.path()).unwrap(), config);
    }

    #[test]
    fn a_config_that_does_not_read_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(path(dir.path()), "not json").unwrap();
        assert!(load(dir.path()).is_err());
        assert!(update(dir.path(), |config| config.mcp_auto_approve = "x".into()).is_err());
        assert_eq!(
            std::fs::read_to_string(path(dir.path())).unwrap(),
            "not json"
        );
    }
}
