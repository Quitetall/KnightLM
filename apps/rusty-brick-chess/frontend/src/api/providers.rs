//! Model providers and chat seats.

use super::*;
pub use rbc_wire::{LocalEndpoint, Provider, ProviderTest};
use rbc_wire::{LocalScan, ModelSeats, NewProvider, ProviderList, SeatRef, Side};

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
