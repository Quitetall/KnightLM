//! Model providers: the OpenAI-compatible endpoints a person registers, and
//! the ones this machine runs.

use serde::{Deserialize, Serialize};

/// What a model can do, as far as this build cares. A provider's list of these
/// is stored with it, so this is stored data as well as wire data.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ModelCard {
    pub id: String,
    #[serde(default)]
    pub context: Option<u32>,
    /// Whether the model accepts images. Derived from the id when the endpoint
    /// does not say: providers report a list of ids and nothing else.
    #[serde(default)]
    pub vision: bool,
    /// Whether the model can be asked to think before answering.
    #[serde(default)]
    pub reasoning: bool,
}

/// `POST /api/providers/lamu/{action}`: the LAMU model to load or unload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LamuModel {
    pub model: String,
}

/// The `{action}` of `POST /api/providers/lamu/{action}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LamuAction {
    Load,
    Unload,
}

impl LamuAction {
    /// The path word, which is also the one LAMU's own admin route uses.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Unload => "unload",
        }
    }

    /// The action a path word names, spelled exactly.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Load, Self::Unload]
            .into_iter()
            .find(|action| action.as_str() == word)
    }
}

/// `POST /api/providers`: a new provider, or a preset.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewProvider {
    /// Filled from `preset` when empty.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub key_ref: Option<String>,
    /// A preset id (`knightlm`); its values fill any field left empty.
    #[serde(default)]
    pub preset: Option<String>,
}

/// `PUT /api/providers/{id}`: the fields to change; an absent field stays.
/// `key_ref: null` clears the key reference.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditProvider {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// `Some(None)` clears the reference; `None` leaves it alone.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub key_ref: Option<Option<String>>,
}

/// A field that is present, even as null, is `Some`.
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

/// A registered provider as the client sees it: whether its key reference
/// resolves and from where, never the key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub base_url: String,
    pub key_ref: Option<String>,
    pub key_resolves: bool,
    pub key_source: String,
    pub models: Vec<ModelCard>,
    pub created: i64,
    pub updated: i64,
}

/// `GET /api/providers`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderList {
    pub providers: Vec<Provider>,
}

/// Why a connection test failed: a stable `code` and words for a person.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeFailure {
    pub code: String,
    pub message: String,
}

/// `POST /api/providers/{id}/test`: what the endpoint answered. `detail`
/// repeats the failure's message for older clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTest {
    pub ok: bool,
    pub error: Option<ProbeFailure>,
    pub detail: String,
    pub models: usize,
    pub model_ids: Vec<String>,
    pub latency_ms: u64,
    /// The endpoint is a KnightLM server.
    pub knightlm: bool,
}

/// An endpoint this machine may be running.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalEndpoint {
    pub label: String,
    pub base_url: String,
    /// True when a models list actually came back.
    pub responding: bool,
    pub models: Vec<String>,
}

/// `GET /api/providers/scan`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalScan {
    pub endpoints: Vec<LocalEndpoint>,
}

#[cfg(test)]
mod tests {
    use super::LamuAction;

    #[test]
    fn an_action_is_load_or_unload() {
        assert_eq!(LamuAction::parse("load"), Some(LamuAction::Load));
        assert_eq!(LamuAction::parse("unload"), Some(LamuAction::Unload));
        for unknown in ["", "Load", "delete", "load "] {
            assert!(LamuAction::parse(unknown).is_none(), "{unknown}");
        }
        assert_eq!(LamuAction::Unload.as_str(), "unload");
    }
}

#[cfg(test)]
mod edit_provider_tests {
    use super::EditProvider;

    #[test]
    fn a_cleared_key_travels_as_null_and_an_untouched_one_not_at_all() {
        let clear = EditProvider {
            key_ref: Some(None),
            ..Default::default()
        };
        let json = serde_json::to_string(&clear).unwrap();
        assert_eq!(json, r#"{"key_ref":null}"#);
        assert_eq!(serde_json::from_str::<EditProvider>(&json).unwrap(), clear);
        let untouched: EditProvider = serde_json::from_str(r#"{"label":"L"}"#).unwrap();
        assert_eq!(untouched.key_ref, None);
    }
}
