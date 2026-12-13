//! Model providers, chat seats and the MCP connection.

use super::*;
pub use rbc_wire::{
    EditProvider, LocalEndpoint, McpConfig, PermissionScope, Provider, ProviderTest,
};
use rbc_wire::{
    LocalScan, McpScopes, McpToken, ModelSeats, NewProvider, ProviderList, SeatRef, Side,
};

pub async fn list_providers() -> Result<Vec<Provider>, String> {
    let list: ProviderList = get("/api/providers").json().await?;
    Ok(list.providers)
}

pub async fn add_provider(
    label: &str,
    base_url: &str,
    key_ref: Option<&str>,
) -> Result<Provider, String> {
    let body = NewProvider {
        label: label.into(),
        base_url: base_url.into(),
        key_ref: key_ref.map(str::to_owned),
        preset: None,
    };
    post("/api/providers", &body).json().await
}

/// Add the "KnightLM server" preset: a provider row for the local
/// OpenAI-compatible chat endpoint, then ask it for its model list.
pub async fn add_provider_preset(preset: &str) -> Result<Provider, String> {
    let body = NewProvider {
        preset: Some(preset.into()),
        ..NewProvider::default()
    };
    let row: Provider = post("/api/providers", &body).json().await?;
    let _ = refresh_provider_models(&row.id).await;
    Ok(row)
}

/// The stored seats and chat toggle, for a view that starts up.
pub async fn model_seats() -> Result<ModelSeats, String> {
    get("/api/model-seats").json().await
}

/// Remember the chat toggle and the coach seat (`provider`, `model`) so the next
/// session starts where this one stopped. The other seats are left as they are.
pub async fn save_chat_seats(chat: bool, coach: Option<(String, String)>) -> Result<(), String> {
    let seats = ModelSeats {
        chat: Some(chat),
        coach: coach.map(|(provider, model)| SeatRef { provider, model }),
        ..model_seats().await?
    };
    put("/api/model-seats", &seats).done().await
}

/// Remember the model in Play's White or Black seat (none empties it). The
/// other seats are left as they are.
pub async fn save_play_seat(side: Side, seat: Option<SeatRef>) -> Result<(), String> {
    let mut seats = model_seats().await?;
    match side {
        Side::White => seats.white = seat,
        Side::Black => seats.black = seat,
    }
    put("/api/model-seats", &seats).done().await
}

/// Change a provider's label, base URL or key reference; `key_ref` of
/// `Some(None)` clears the reference. The id stays.
pub async fn edit_provider(id: &str, edit: &EditProvider) -> Result<Provider, String> {
    put(&format!("/api/providers/{id}"), edit).json().await
}

pub async fn delete_provider(id: &str) -> Result<(), String> {
    delete(&format!("/api/providers/{id}")).done().await
}

/// Test and refresh in one call: what the settings page's Test button wants.
pub async fn test_provider(id: &str) -> Result<ProviderTest, String> {
    post_empty(&format!("/api/providers/{id}/test"))
        .json()
        .await
}

pub async fn refresh_provider_models(id: &str) -> Result<(), String> {
    post_empty(&format!("/api/providers/{id}/models"))
        .done()
        .await
}

pub async fn scan_local_providers() -> Result<Vec<LocalEndpoint>, String> {
    let scan: LocalScan = get("/api/providers/scan").json().await?;
    Ok(scan.endpoints)
}

/// What an MCP client needs to connect, and the scopes it may take unasked.
pub async fn mcp_config() -> Result<McpConfig, String> {
    get("/api/mcp/config").json().await
}

/// Store every scope MCP may take without asking.
pub async fn set_mcp_scopes(scopes: Vec<String>) -> Result<McpScopes, String> {
    put("/api/mcp/scopes", &McpScopes { scopes }).json().await
}

/// A new MCP token; the old one stops working at once.
pub async fn rotate_mcp_token() -> Result<String, String> {
    let rotated: McpToken = post_empty("/api/mcp/rotate").json().await?;
    Ok(rotated.token)
}
