//! Model providers and chat seats.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderModel {
    pub id: String,
    #[serde(default)]
    pub context: Option<u32>,
    #[serde(default)]
    pub vision: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub label: String,
    pub base_url: String,
    #[serde(default)]
    pub key_ref: Option<String>,
    #[serde(default)]
    pub key_resolves: bool,
    #[serde(default)]
    pub key_source: String,
    #[serde(default)]
    pub models: Vec<ProviderModel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderList {
    pub providers: Vec<ProviderInfo>,
}

pub async fn list_providers() -> Result<Vec<ProviderInfo>, String> {
    let list: ProviderList = get("/api/providers").json().await?;
    Ok(list.providers)
}

pub async fn add_provider(
    label: &str,
    base_url: &str,
    key_ref: Option<&str>,
) -> Result<ProviderInfo, String> {
    post(
        "/api/providers",
        &json!({ "label": label, "base_url": base_url, "key_ref": key_ref }),
    )
    .json()
    .await
}

/// Add the "KnightLM server" preset: a provider row for the local
/// OpenAI-compatible chat endpoint, then ask it for its model list.
pub async fn add_provider_preset(preset: &str) -> Result<ProviderInfo, String> {
    let row: ProviderInfo = post("/api/providers", &json!({ "preset": preset }))
        .json()
        .await?;
    let _ = refresh_provider_models(&row.id).await;
    Ok(row)
}

async fn model_seats() -> Result<serde_json::Map<String, Value>, String> {
    get("/api/model-seats").json().await
}

/// Remember the chat toggle and the coach seat (`provider`, `model`) so the next
/// session starts where this one stopped. The other seats are left as they are.
pub async fn save_chat_seats(chat: bool, coach: Option<(String, String)>) -> Result<(), String> {
    let mut seats = model_seats().await?;
    let coach = coach.map(|(provider, model)| json!({ "provider": provider, "model": model }));
    seats.insert("chat".into(), json!(chat));
    seats.insert("coach".into(), json!(coach));
    put("/api/model-seats", &seats).done().await
}

/// The stored chat toggle and coach seat, for a view that starts up.
pub async fn load_chat_seats() -> Result<(Option<bool>, Option<(String, String)>), String> {
    let seats = model_seats().await?;
    let coach = seats.get("coach").and_then(|coach| {
        Some((
            coach.get("provider")?.as_str()?.to_string(),
            coach.get("model")?.as_str()?.to_string(),
        ))
    });
    Ok((seats.get("chat").and_then(|chat| chat.as_bool()), coach))
}

pub async fn delete_provider(id: &str) -> Result<(), String> {
    delete(&format!("/api/providers/{id}")).done().await
}

/// What a provider answered when it was tried.
#[derive(Debug, Clone, Deserialize)]
pub struct ProviderTest {
    pub models: usize,
    pub latency_ms: u64,
    pub error: Option<ProviderFailure>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderFailure {
    pub code: String,
    pub message: String,
}

/// Test and refresh in one call: what the settings page's Test button wants.
pub async fn test_provider(id: &str) -> Result<ProviderTest, String> {
    post_empty(&format!("/api/providers/{id}/test"))
        .json()
        .await
}

pub async fn refresh_provider_models(id: &str) -> Result<Value, String> {
    post_empty(&format!("/api/providers/{id}/models"))
        .json()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalEndpoint {
    pub label: String,
    pub base_url: String,
    pub responding: bool,
    #[serde(default)]
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalScan {
    pub endpoints: Vec<LocalEndpoint>,
}

pub async fn scan_local_providers() -> Result<Vec<LocalEndpoint>, String> {
    let scan: LocalScan = get("/api/providers/scan").json().await?;
    Ok(scan.endpoints)
}
