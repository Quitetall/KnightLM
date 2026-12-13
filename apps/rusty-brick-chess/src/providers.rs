//! The provider registry: where a model endpoint is, which secret it needs, what
//! it can do, and whether it answers.
//!
//! The secret itself is never stored. A row keeps a `key_ref`, a *name* that is
//! looked up at call time — an environment variable, or a keyring entry. That is
//! the whole point: a database dumped, a log pasted into a ticket, or a compiled
//! context inspected must never yield the key. `resolve_secret` is the only
//! function that touches one, and it returns the value to the caller without
//! recording it anywhere.

use rbc_wire::ModelCard;
use serde::{Deserialize, Serialize};

/// Guess capabilities from an id, because `/v1/models` returns little else.
pub fn capabilities_of(id: &str) -> ModelCard {
    let lower = id.to_lowercase();
    let vision = ["vision", "vl", "llava", "bakllava", "moondream", "qwen2-vl"]
        .iter()
        .any(|needle| lower.contains(needle));
    let reasoning = ["reason", "think", "o1", "o3", "r1", "qwq"]
        .iter()
        .any(|needle| lower.contains(needle));
    // Context windows the common families publish. Unknown ids get None rather
    // than a made-up number: a wrong window silently truncates a prompt.
    let context = if lower.contains("gpt-4o") || lower.contains("gpt-4.1") {
        Some(128_000)
    } else if lower.contains("claude") {
        Some(200_000)
    } else if lower.contains("gemini") {
        Some(1_048_576)
    } else if lower.contains("qwen") {
        Some(32_768)
    } else if lower.contains("llama3") || lower.contains("llama-3") {
        Some(8_192)
    } else {
        None
    };
    ModelCard {
        id: id.to_string(),
        context,
        vision,
        reasoning,
    }
}

/// Where a secret comes from. Named so a caller can say which link of the chain
/// answered, without ever holding the value in a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecretSource {
    Env,
    Keyring,
}

/// How long the keyring may take: a locked one asks the person to unlock it.
const KEYRING_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Resolve a `key_ref` into a secret. Blocking: a keyring lookup waits for its
/// answer, so async code calls this from `spawn_blocking`.
///
/// The chain is deliberately short and explicit:
/// - `keyring:<service>/<account>` asks `secret-tool` for that entry;
/// - anything else is an environment variable name, which is how `secrets run`
///   injects keys on this machine.
///
/// A missing secret is `Ok(None)` rather than an error: an endpoint that needs no
/// key is the common local case, and the caller decides whether that is fatal.
pub fn resolve_secret(key_ref: &str) -> Result<Option<(String, SecretSource)>, String> {
    let reference = key_ref.trim();
    if reference.is_empty() {
        return Ok(None);
    }
    if let Some(rest) = reference.strip_prefix("keyring:") {
        let (service, account) = rest
            .split_once('/')
            .ok_or_else(|| "a keyring reference is keyring:<service>/<account>".to_string())?;
        let output = crate::short_command::output_within(
            std::process::Command::new("secret-tool")
                .args(["lookup", "service", service, "account", account]),
            KEYRING_WAIT,
        )
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::TimedOut => "the keyring did not answer in time".to_string(),
            _ => format!("secret-tool is not available: {error}"),
        })?;
        if !output.status.success() {
            return Ok(None);
        }
        let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Ok((!value.is_empty()).then_some((value, SecretSource::Keyring)));
    }
    match std::env::var(reference) {
        Ok(value) if !value.trim().is_empty() => Ok(Some((value, SecretSource::Env))),
        _ => Ok(None),
    }
}

/// The local endpoints worth probing, in the order a person is likely to have
/// them running.
pub const LOCAL_CANDIDATES: &[(&str, &str)] = &[
    ("LAMU", "http://127.0.0.1:8020/v1"),
    ("Ollama", "http://127.0.0.1:11434/v1"),
    ("LM Studio", "http://127.0.0.1:1234/v1"),
    ("vLLM", "http://127.0.0.1:8000/v1"),
    ("llama.cpp", "http://127.0.0.1:8080/v1"),
    ("Jan", "http://127.0.0.1:1337/v1"),
];

/// The base URL a scanned candidate answers on: LAMU follows `RBC_LAMU_PORT`,
/// the others are where they listen by default.
pub fn candidate_base(label: &str, default: &str) -> anyhow::Result<String> {
    if label == "LAMU" {
        crate::lamu_runtime::base_url()
    } else {
        Ok(default.to_owned())
    }
}

/// The base URL of a `local:<label>` seat; `None` for a label this app does
/// not scan for.
pub fn local_base(label: &str) -> Option<anyhow::Result<String>> {
    LOCAL_CANDIDATES
        .iter()
        .find(|(candidate, _)| *candidate == label)
        .map(|(candidate, default)| candidate_base(candidate, default))
}

/// The seed of the built-in test bot's random moves. `RBC_TEST_BOT_SEED` fixes it (tests);
/// otherwise it follows the clock, so two games differ.
pub fn test_bot_seed() -> u64 {
    std::env::var("RBC_TEST_BOT_SEED")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos() as u64)
        })
}

/// Where the served KnightLM checkpoint's move endpoint is
/// (`python -m model.serve.server`, `POST /v1/move`). A URL, never a secret:
/// `RBC_KNIGHTLM_SERVE_URL` overrides the loopback default.
pub fn knightlm_serve_url() -> String {
    std::env::var("RBC_KNIGHTLM_SERVE_URL")
        .ok()
        .filter(|value| acceptable_base_url(value))
        .unwrap_or_else(|| "http://127.0.0.1:8000/v1/move".into())
}

/// Whether a URL is one this build will fetch. Providers are configured by the
/// person using the app, so the risk is a typo or a stale paste, not an attack;
/// the check that matters is that nothing but http(s) is offered to the fetcher.
pub fn acceptable_base_url(base: &str) -> bool {
    let trimmed = base.trim();
    (trimmed.starts_with("http://") || trimmed.starts_with("https://")) && !trimmed.contains(' ')
}

/// Where a base URL sends its requests: its scheme and authority, lowercased.
/// A key is trusted for one origin, so anything that could change the host
/// (a port, a user part) makes another origin.
pub fn origin(base_url: &str) -> String {
    let trimmed = base_url.trim();
    let (scheme, rest) = trimmed.split_once("://").unwrap_or(("", trimmed));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{scheme}://{authority}").to_ascii_lowercase()
}

/// The models path for a base URL, tolerating a trailing slash and a base that
/// already ends in `/v1`.
pub fn models_url(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    format!("{trimmed}/models")
}

/// The label and base URL of the "KnightLM server" preset.
///
/// It is an ordinary OpenAI-compatible provider row: the base URL is the served
/// checkpoint's loopback `/v1`, so the chat route is `<base>/chat/completions`.
/// `RBC_KNIGHTLM_SERVE_URL` moves it (the same variable the move seat reads).
pub const KNIGHTLM_PRESET_LABEL: &str = "KnightLM server";
/// The provider `kind` of a KnightLM server. Everything else is `openai_compatible`.
/// A KnightLM provider is answered through the seam contract (docs/model/seam.md).
pub const KNIGHTLM_KIND: &str = "knightlm";
pub const OPENAI_KIND: &str = "openai_compatible";
/// What a KnightLM server's `/v1/models` entries say in `owned_by`.
pub const KNIGHTLM_OWNER: &str = "knightlm";

pub fn knightlm_preset_base_url() -> String {
    let serve = knightlm_serve_url();
    serve
        .strip_suffix("/move")
        .map_or_else(|| "http://127.0.0.1:8000/v1".to_string(), str::to_string)
}

/// A named starting point for a provider row. It carries no secret.
#[derive(Debug, Clone)]
pub struct ProviderPreset {
    pub id: &'static str,
    /// The provider kind a row made from this preset gets.
    pub kind: &'static str,
    pub label: String,
    pub base_url: String,
    pub key_ref: Option<String>,
}

/// The "KnightLM server" preset: a checkpoint served locally
/// (`python -m model.serve.server`), which speaks the OpenAI-compatible API.
fn presets() -> Vec<ProviderPreset> {
    vec![ProviderPreset {
        id: "knightlm",
        kind: KNIGHTLM_KIND,
        label: KNIGHTLM_PRESET_LABEL.into(),
        base_url: knightlm_preset_base_url(),
        key_ref: None,
    }]
}

pub fn preset(id: &str) -> Option<ProviderPreset> {
    presets().into_iter().find(|preset| preset.id == id)
}

/// Accept a key reference (a name) and refuse anything that looks like a key.
///
/// A reference is an environment variable name (`[A-Za-z_][A-Za-z0-9_]*`) or
/// `keyring:<service>/<account>`. The refusal never repeats what it was given,
/// so a pasted key does not reach a response or a log.
pub fn validate_key_ref(reference: &str) -> Result<(), String> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Ok(());
    }
    let refuse = || {
        Err(
            "a key reference is an environment variable name or keyring:<service>/<account>, \
             never the key itself"
                .to_string(),
        )
    };
    if let Some(rest) = reference.strip_prefix("keyring:") {
        let good = rest.split_once('/').is_some_and(|(service, account)| {
            let ok = |part: &str| {
                !part.is_empty()
                    && part.len() <= 128
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-@:".contains(c))
            };
            ok(service) && ok(account)
        });
        return if good { Ok(()) } else { refuse() };
    }
    let mut chars = reference.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    let lower = reference.to_ascii_lowercase();
    let key_shaped = [
        "sk_", "pk_", "rk_", "ghp_", "gho_", "lip_", "xox", "aiza", "bearer",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix));
    if first_ok && rest_ok && reference.len() <= 128 && !key_shaped {
        Ok(())
    } else {
        refuse()
    }
}

/// The keyring service this app stores its own secrets under.
const KEYRING_SERVICE: &str = "rusty-brick-chess";

/// A provider's key reference: [`validate_key_ref`]'s shape, naming only a
/// secret meant for a model provider: an environment variable `RBC_*` or
/// `*_API_KEY`, or this app's own keyring entry. A provider row sends its key
/// to whatever server it names, so it must not reach the person's other
/// secrets (`GITHUB_TOKEN`, another app's keyring entry), nor the app's own
/// tokens in the same namespaces: the Lichess token (accounts.rs stores it as
/// `keyring:rusty-brick-chess/lichess-token`) and the desktop launch token
/// (`RBC_DESKTOP_TOKEN`).
pub fn validate_provider_key_ref(reference: &str) -> Result<(), String> {
    validate_key_ref(reference)?;
    let reference = reference.trim();
    let allowed = match reference.strip_prefix("keyring:") {
        Some(rest) => rest.split_once('/').is_some_and(|(service, account)| {
            service == KEYRING_SERVICE && !account.starts_with("lichess")
        }),
        None => {
            reference.is_empty()
                || (reference.starts_with("RBC_") && !reference.ends_with("_TOKEN"))
                || reference.ends_with("_API_KEY")
        }
    };
    if allowed {
        Ok(())
    } else {
        Err(format!(
            "a provider's key reference is an environment variable named RBC_... or ..._API_KEY, \
             or keyring:{KEYRING_SERVICE}/<account>, and never one of the app's own tokens"
        ))
    }
}

/// Whether a base URL's host is this machine. Such a provider is the app's own
/// model server or one a scan found here: what it is sent stays on this
/// machine, so it needs no saving here to be used. A key still does.
fn on_this_machine(base_url: &str) -> bool {
    let origin = origin(base_url);
    let authority = origin.split_once("://").map_or("", |(_, rest)| rest);
    // A user part before `@` does not change the host; a port after it does not either.
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host_port.split(':').next().unwrap_or_default(),
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// The key a provider sends to `base_url`. It is looked up only when the
/// reference is one a provider may name and the person saved it for that
/// origin in this install: a row from a database file, or one whose address
/// changed since, sends nothing until the person saves it again.
/// Blocking: a keyring lookup waits for its answer.
pub fn provider_key(
    data_dir: &std::path::Path,
    key_ref: &str,
    base_url: &str,
) -> Result<Option<(String, SecretSource)>, ProbeError> {
    let unusable = |message| ProbeError::new(probe_code::KEY_UNUSABLE, message);
    validate_provider_key_ref(key_ref).map_err(unusable)?;
    let confirmed = crate::app_config::load(data_dir)
        .is_ok_and(|config| config.trusts(key_ref.trim(), &origin(base_url)));
    if !confirmed {
        return Err(ProbeError::new(
            probe_code::KEY_UNCONFIRMED,
            "this key reference was not saved for this address on this device: \
             edit the provider and save it",
        ));
    }
    resolve_secret(key_ref).map_err(unusable)
}

/// What may go to a provider at `base_url`: `Ok` with its key (if it names
/// one) when the person saved this provider here, an error otherwise. A row
/// from a database file names a server someone else chose, so neither a key
/// nor a position or a chat goes there until the person saves it here.
/// Blocking: a keyring lookup waits for its answer.
pub fn provider_access(
    data_dir: &std::path::Path,
    key_ref: Option<&str>,
    base_url: &str,
) -> Result<Option<(String, SecretSource)>, ProbeError> {
    if let Some(reference) = key_ref.map(str::trim).filter(|r| !r.is_empty()) {
        return provider_key(data_dir, reference, base_url);
    }
    let saved = on_this_machine(base_url)
        || crate::app_config::load(data_dir)
            .is_ok_and(|config| config.trusts_origin(&origin(base_url)));
    if saved {
        Ok(None)
    } else {
        Err(ProbeError::new(
            probe_code::PROVIDER_UNCONFIRMED,
            "this provider was not saved on this device: edit the provider and save it",
        ))
    }
}

/// Why a connection test failed. The code is stable; the message is for people.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProbeError {
    pub code: &'static str,
    pub message: String,
}

impl ProbeError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The codes a connection test can return, in the order the checks run.
pub mod probe_code {
    pub const INVALID_URL: &str = "invalid_url";
    pub const KEY_UNUSABLE: &str = "key_unusable";
    pub const KEY_UNCONFIRMED: &str = "key_unconfirmed";
    pub const PROVIDER_UNCONFIRMED: &str = "provider_unconfirmed";
    pub const KEY_UNRESOLVED: &str = "key_unresolved";
    pub const TIMEOUT: &str = "timeout";
    pub const UNREACHABLE: &str = "unreachable";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const NOT_FOUND: &str = "not_found";
    pub const SERVER_ERROR: &str = "server_error";
    pub const BAD_RESPONSE: &str = "bad_response";
    pub const MODEL_MISSING: &str = "model_missing";
}

/// What a models probe found: the model ids, and whether the server says it is
/// KnightLM (an entry with `owned_by: "knightlm"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    pub ids: Vec<String>,
    pub knightlm: bool,
}

/// Ask an endpoint for its model list, with typed failures.
///
/// Blocking: call it from `spawn_blocking`. `key_ref` is resolved here and the
/// value goes only into the request header.
pub fn probe_endpoint_models(
    data_dir: &std::path::Path,
    base_url: &str,
    key_ref: Option<&str>,
    wanted_model: Option<&str>,
) -> Result<Probed, ProbeError> {
    if !acceptable_base_url(base_url) {
        return Err(ProbeError::new(
            probe_code::INVALID_URL,
            "the base URL is not http(s)",
        ));
    }
    let named = key_ref.is_some_and(|r| !r.trim().is_empty());
    let key = match provider_access(data_dir, key_ref, base_url)? {
        Some((value, _)) => Some(value),
        None if named => {
            return Err(ProbeError::new(
                probe_code::KEY_UNRESOLVED,
                "the key reference names nothing set on this machine",
            ));
        }
        None => None,
    };
    let agent: ureq::Agent = crate::net::config(std::time::Duration::from_secs(4))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent
        .get(&models_url(base_url))
        .header("accept", "application/json");
    if let Some(key) = key.as_deref() {
        request = request.header("authorization", format!("Bearer {key}"));
    }
    let mut response = request.call().map_err(|error| {
        if matches!(error, ureq::Error::Timeout(_)) {
            ProbeError::new(probe_code::TIMEOUT, "the endpoint did not answer in time")
        } else {
            ProbeError::new(
                probe_code::UNREACHABLE,
                format!("could not reach the endpoint: {error}"),
            )
        }
    })?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    if status >= 400 {
        let trimmed: String = body.chars().take(160).collect();
        let (code, hint) = match status {
            401 | 403 => (
                probe_code::UNAUTHORIZED,
                "the endpoint refused the credentials",
            ),
            404 => (
                probe_code::NOT_FOUND,
                "the endpoint has no models route here; check the base URL (it usually ends in /v1)",
            ),
            500.. => (probe_code::SERVER_ERROR, "the endpoint failed"),
            _ => (probe_code::SERVER_ERROR, "the endpoint refused the request"),
        };
        return Err(ProbeError::new(
            code,
            format!("{hint} ({status}): {trimmed}"),
        ));
    }
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|error| {
        ProbeError::new(
            probe_code::BAD_RESPONSE,
            format!("unreadable answer: {error}"),
        )
    })?;
    let entries = json
        .get("data")
        .and_then(|data| data.as_array())
        .or_else(|| json.get("models").and_then(|models| models.as_array()))
        .ok_or_else(|| {
            ProbeError::new(
                probe_code::BAD_RESPONSE,
                "the answer has no model list (expected data[] or models[])",
            )
        })?;
    let knightlm = entries.iter().any(|entry| {
        entry.get("owned_by").and_then(|owner| owner.as_str()) == Some(KNIGHTLM_OWNER)
    });
    let ids: Vec<String> = entries
        .iter()
        .filter_map(|entry| {
            entry
                .get("id")
                .and_then(|id| id.as_str())
                .or_else(|| entry.get("name").and_then(|n| n.as_str()))
                .map(str::to_string)
        })
        .collect();
    // Some servers list nothing; a model that is not in a non-empty list is an error.
    if let Some(model) = wanted_model.map(str::trim).filter(|m| !m.is_empty())
        && !ids.is_empty()
        && !ids.iter().any(|id| id == model)
    {
        return Err(ProbeError::new(
            probe_code::MODEL_MISSING,
            format!("the endpoint answered but does not list the model `{model}`"),
        ));
    }
    Ok(Probed { ids, knightlm })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reference_names_a_secret_and_never_holds_one() {
        // The invariant the whole ticket rests on: what a row stores is a name.
        // Asserted against the row type the routes actually read, so it cannot
        // drift away from what is stored.
        let provider = rbc_db::ProviderRow {
            id: "p1".into(),
            label: "Local".into(),
            kind: "openai_compatible".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            key_ref: Some("RBC_TEST_KEY_NAME".into()),
            models_json: "[]".into(),
            created: 0,
            updated: 0,
        };
        let json = serde_json::to_string(&provider).expect("json");
        assert!(json.contains("RBC_TEST_KEY_NAME"));
        assert!(!json.contains("sk-"), "no secret-shaped value is stored");
    }

    #[test]
    fn an_empty_reference_resolves_to_nothing_rather_than_failing() {
        assert_eq!(resolve_secret("").expect("resolve"), None);
        assert_eq!(resolve_secret("   ").expect("resolve"), None);
    }

    #[test]
    fn an_environment_reference_resolves_to_its_value() {
        // SAFETY: tests in this binary do not read this name concurrently.
        unsafe { std::env::set_var("RBC_TEST_PROVIDER_KEY", "secret-value") };
        let (value, source) = resolve_secret("RBC_TEST_PROVIDER_KEY")
            .expect("resolve")
            .expect("a value");
        assert_eq!(value, "secret-value");
        assert_eq!(source, SecretSource::Env);
        unsafe { std::env::remove_var("RBC_TEST_PROVIDER_KEY") };
    }

    #[test]
    fn a_missing_environment_reference_is_none_not_an_error() {
        assert_eq!(
            resolve_secret("RBC_TEST_PROVIDER_KEY_THAT_IS_NOT_SET").expect("resolve"),
            None
        );
    }

    #[test]
    fn a_keyring_reference_without_an_account_is_refused_by_name() {
        let error = resolve_secret("keyring:only-service").expect_err("refused");
        assert!(error.contains("keyring:<service>/<account>"), "{error}");
    }

    #[test]
    fn capabilities_are_read_off_the_id_and_left_unknown_when_unrecognised() {
        assert!(capabilities_of("qwen2-vl-7b").vision);
        assert!(!capabilities_of("qwen2-vl-7b").reasoning);
        assert!(capabilities_of("o3-mini").reasoning);
        assert_eq!(capabilities_of("gpt-4o-mini").context, Some(128_000));
        assert_eq!(capabilities_of("some-unknown-model").context, None);
    }

    #[test]
    fn a_url_is_only_offered_to_the_fetcher_when_it_is_http() {
        assert!(acceptable_base_url("http://127.0.0.1:11434/v1"));
        assert!(acceptable_base_url("https://api.example.com/v1"));
        assert!(!acceptable_base_url("file:///etc/passwd"));
        assert!(!acceptable_base_url("ftp://example.com"));
        assert!(!acceptable_base_url("has a space"));
    }

    #[test]
    fn a_key_reference_is_a_name_and_a_key_shaped_value_is_refused() {
        for good in [
            "OPENAI_API_KEY",
            "_x1",
            "keyring:rbc/openai",
            "keyring:a.b/me@x",
            "",
        ] {
            assert!(validate_key_ref(good).is_ok(), "{good}");
        }
        for bad in [
            "sk-abcdef0123456789",
            "sk_live_abcdef",
            "has space",
            "keyring:onlyservice",
            "keyring:/acct",
            "1LEADING_DIGIT",
            "ghp_abcdef",
            "LIP_abcdef",
        ] {
            let error = validate_key_ref(bad).expect_err(bad);
            assert!(
                !error.contains(bad),
                "the refusal repeats the input: {error}"
            );
        }
    }

    #[test]
    fn a_provider_names_only_a_secret_meant_for_a_provider() {
        for good in [
            "OPENAI_API_KEY",
            "RBC_TEST_PROVIDER_KEY",
            "keyring:rusty-brick-chess/openai",
            "",
        ] {
            assert!(validate_provider_key_ref(good).is_ok(), "{good}");
        }
        for bad in [
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "HOME",
            "keyring:other-app/me",
            "keyring:rusty-brick-chess/lichess-token",
            "RBC_DESKTOP_TOKEN",
            "sk-abcdef0123456789",
        ] {
            assert!(validate_provider_key_ref(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_is_looked_up_only_for_the_origin_it_was_saved_for() {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: a name no other test reads.
        unsafe { std::env::set_var("RBC_TEST_TRUSTED_KEY", "trusted-value") };
        let unconfirmed = provider_key(dir.path(), "RBC_TEST_TRUSTED_KEY", "https://a.example/v1")
            .expect_err("not saved here");
        assert_eq!(unconfirmed.code, probe_code::KEY_UNCONFIRMED);
        crate::app_config::update(dir.path(), |config| {
            config.trust(
                Some("RBC_TEST_TRUSTED_KEY"),
                &origin("https://A.example/v1/"),
            )
        })
        .unwrap();
        let (value, _) = provider_key(
            dir.path(),
            "RBC_TEST_TRUSTED_KEY",
            "https://a.example/other",
        )
        .unwrap()
        .unwrap();
        assert_eq!(value, "trusted-value");
        for elsewhere in [
            "https://b.example/v1",
            "http://a.example/v1",
            "https://a.example:8443/v1",
            "https://a.example@b.example/v1",
        ] {
            let refused =
                provider_key(dir.path(), "RBC_TEST_TRUSTED_KEY", elsewhere).expect_err(elsewhere);
            assert_eq!(refused.code, probe_code::KEY_UNCONFIRMED, "{elsewhere}");
        }
        let unusable = provider_key(dir.path(), "HOME", "https://a.example/v1").expect_err("HOME");
        assert_eq!(unusable.code, probe_code::KEY_UNUSABLE);
    }

    #[test]
    fn a_keyless_provider_is_used_only_where_it_was_saved_or_on_this_machine() {
        let dir = tempfile::tempdir().unwrap();
        for remote in [
            "https://c.example/v1",
            "http://127.0.0.1@c.example/v1",
            "http://localhost.c.example/v1",
        ] {
            let refused = provider_access(dir.path(), None, remote).expect_err(remote);
            assert_eq!(refused.code, probe_code::PROVIDER_UNCONFIRMED, "{remote}");
        }
        for local in [
            "http://127.0.0.1:8000/v1",
            "http://localhost:11434/v1",
            "http://[::1]:1234/v1",
        ] {
            assert_eq!(
                provider_access(dir.path(), Some(" "), local).unwrap(),
                None,
                "{local}"
            );
        }
        crate::app_config::update(dir.path(), |config| {
            config.trust(None, &origin("https://c.example/v1"))
        })
        .unwrap();
        assert_eq!(
            provider_access(dir.path(), None, "https://c.example/other").unwrap(),
            None
        );
        let key = provider_access(dir.path(), Some("OPENAI_API_KEY"), "https://c.example/v1")
            .expect_err("a saved origin does not confirm a key");
        assert_eq!(key.code, probe_code::KEY_UNCONFIRMED);
    }

    #[test]
    fn the_knightlm_preset_points_at_the_local_chat_base() {
        let preset = preset("knightlm").expect("preset");
        assert_eq!(preset.label, "KnightLM server");
        assert!(preset.base_url.ends_with("/v1"), "{}", preset.base_url);
        assert!(preset.key_ref.is_none());
        assert!(super::preset("nope").is_none());
    }

    #[test]
    fn the_models_path_does_not_double_its_slash() {
        assert_eq!(
            models_url("http://127.0.0.1:11434/v1/"),
            "http://127.0.0.1:11434/v1/models"
        );
        assert_eq!(
            models_url("http://127.0.0.1:11434/v1"),
            "http://127.0.0.1:11434/v1/models"
        );
    }
}
