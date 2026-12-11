//! HTTP surface for the provider registry.
//!
//! Four things a person can do: see the providers, add or change one, test that
//! it answers, and ask this machine what is running locally. Nothing here returns
//! or accepts a secret — a request carries a `key_ref`, a name, and the answer
//! carries whether that name resolves, never what it resolves to.

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{ApiError, AppState};
use crate::domain_api::blocking;
use crate::providers::{
    LOCAL_CANDIDATES, LocalEndpoint, ModelCard, ProbeError, Probed, acceptable_base_url,
    capabilities_of, probe_endpoint_models, resolve_secret, validate_key_ref,
};

#[derive(Deserialize)]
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

#[derive(Deserialize)]
pub struct EditProvider {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    /// `Some(None)` clears the reference; absent leaves it alone. Serde can tell
    /// the two apart because the field is `Option<Option<_>>`.
    #[serde(default, deserialize_with = "double_option")]
    pub key_ref: Option<Option<String>>,
}

fn double_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

/// A row as the client sees it. Blocking: whether its key resolves can mean a
/// keyring lookup that waits for a person.
fn provider_json(row: &rbc_db::ProviderRow) -> Value {
    let models: Vec<ModelCard> = serde_json::from_str(&row.models_json).unwrap_or_default();
    // Whether the named secret resolves, and from where. Never the value.
    let (resolved, source) = match row.key_ref.as_deref() {
        Some(reference) => match resolve_secret(reference) {
            Ok(Some((_, source))) => (true, format!("{source:?}")),
            Ok(None) => (false, "unresolved".to_string()),
            Err(_) => (false, "unusable".to_string()),
        },
        None => (false, "no reference".to_string()),
    };
    json!({
        "id": row.id,
        "label": row.label,
        "kind": row.kind,
        "base_url": row.base_url,
        "key_ref": row.key_ref,
        "key_resolves": resolved,
        "key_source": source,
        "models": models,
        "created": row.created,
        "updated": row.updated,
    })
}

/// One row as the client sees it, worked out off the async workers.
async fn one_provider_json(row: rbc_db::ProviderRow) -> Result<Json<Value>, ApiError> {
    Ok(Json(blocking(move || provider_json(&row)).await?))
}

pub async fn list_providers(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let providers: Vec<Value> = state
        .with_db(|db| Ok(db.list_providers()?.iter().map(provider_json).collect()))
        .await?;
    Ok(Json(json!({ "providers": providers })))
}

pub async fn add_provider(
    State(state): State<AppState>,
    Json(mut body): Json<NewProvider>,
) -> Result<Json<Value>, ApiError> {
    let mut kind = crate::providers::OPENAI_KIND;
    if let Some(id) = body.preset.as_deref() {
        let preset = crate::providers::preset(id)
            .ok_or_else(|| ApiError::BadRequest(format!("unknown preset `{id}`")))?;
        if body.label.trim().is_empty() {
            body.label = preset.label;
        }
        if body.base_url.trim().is_empty() {
            body.base_url = preset.base_url;
        }
        if body.key_ref.is_none() {
            body.key_ref = preset.key_ref;
        }
        // A KnightLM preset stores the kind, so the app speaks the seam contract to it.
        kind = preset.kind;
    }
    let label = body.label.trim();
    if label.is_empty() {
        return Err(ApiError::BadRequest("a provider needs a label".into()));
    }
    if !acceptable_base_url(&body.base_url) {
        return Err(ApiError::BadRequest(
            "a base URL starts with http:// or https://".into(),
        ));
    }
    if let Some(reference) = body.key_ref.as_deref() {
        validate_key_ref(reference).map_err(ApiError::BadRequest)?;
    }
    let label = label.to_owned();
    let base_url = body.base_url.trim().to_owned();
    let key_ref = body
        .key_ref
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(str::to_owned);
    let row = state
        .with_db(move |db| {
            let row = db.add_provider(&label, kind, &base_url, key_ref.as_deref())?;
            // A key reference is configuration; the fact that one was set is worth
            // recording, the reference itself is not a secret but the habit is.
            let _ = db.append_audit(
                "person",
                "provider.add",
                "provider",
                &row.id,
                &json!({ "label": row.label, "base_url": row.base_url, "has_key_ref": row.key_ref.is_some() })
                    .to_string(),
            );
            Ok(row)
        })
        .await?;
    one_provider_json(row).await
}

pub async fn edit_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<EditProvider>,
) -> Result<Json<Value>, ApiError> {
    if let Some(base) = body.base_url.as_deref()
        && !acceptable_base_url(base)
    {
        return Err(ApiError::BadRequest(
            "a base URL starts with http:// or https://".into(),
        ));
    }
    if let Some(Some(reference)) = body.key_ref.as_ref() {
        validate_key_ref(reference).map_err(ApiError::BadRequest)?;
    }
    let label = body.label.as_deref().map(str::trim).map(str::to_owned);
    if label.as_deref() == Some("") {
        return Err(ApiError::BadRequest("a provider needs a label".into()));
    }
    let key_ref = body
        .key_ref
        .map(|inner| inner.map(|value| value.trim().to_string()))
        .map(|inner| inner.filter(|value| !value.is_empty()));
    let base_url = body.base_url;
    let updated = state
        .with_db(move |db| {
            db.update_provider(
                &id,
                label.as_deref(),
                base_url.as_deref(),
                key_ref.as_ref().map(|inner| inner.as_deref()),
            )
        })
        .await?;
    match updated {
        Some(row) => one_provider_json(row).await,
        None => Err(ApiError::NotFound),
    }
}

pub async fn delete_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let deleted = id.clone();
    let removed = state
        .with_db(move |db| {
            if !db.delete_provider(&id)? {
                return Ok(false);
            }
            // A stored seat naming the deleted provider would fail every later coach
            // turn and every seat save; it falls back to its default instead.
            let reference = format!("{REGISTERED_PREFIX}{id}");
            let mut seats = load_seats(db);
            let before = seats.clone();
            for seat in [&mut seats.white, &mut seats.black, &mut seats.coach] {
                if seat.as_ref().is_some_and(|seat| seat.provider == reference) {
                    *seat = None;
                }
            }
            if seats != before {
                store_seats(db, &seats)?;
            }
            let _ = db.append_audit("person", "provider.delete", "provider", &id, "{}");
            Ok(true)
        })
        .await?;
    if !removed {
        return Err(ApiError::NotFound);
    }
    Ok(Json(json!({ "deleted": deleted })))
}

/// Ask the endpoint what models it has, and keep the answer.
pub async fn refresh_models(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let row = registered(&state, &id).await?;
    let (outcome, latency) = probe(row.base_url.clone(), row.key_ref.clone(), None).await;
    // A failed probe says nothing about which models exist: the stored list stays.
    let probed = outcome.map_err(|error| ApiError::Upstream(error.message))?;
    remember_knightlm(&state, &row, probed.knightlm).await;
    let caps: Vec<ModelCard> = probed.ids.iter().map(|id| capabilities_of(id)).collect();
    let models = serde_json::to_string(&caps)?;
    state
        .with_db(move |db| db.set_provider_models(&id, &models))
        .await?;
    Ok(Json(json!({
        "ok": true,
        "models": caps,
        "detail": "",
        "latency_ms": latency,
    })))
}

#[derive(Deserialize, Default)]
pub struct ProbeBody {
    /// When set, the test also checks that the endpoint lists this model.
    #[serde(default)]
    pub model: Option<String>,
}

/// Ask an endpoint for its models off the async workers, and time it. A probe
/// that panicked reads as unreachable, never with the panic's text.
async fn probe(
    base_url: String,
    key_ref: Option<String>,
    model: Option<String>,
) -> (Result<Probed, ProbeError>, u64) {
    let started = std::time::Instant::now();
    let outcome = tokio::task::spawn_blocking(move || {
        probe_endpoint_models(&base_url, key_ref.as_deref(), model.as_deref())
    })
    .await
    .unwrap_or_else(|_| {
        Err(ProbeError {
            code: crate::providers::probe_code::UNREACHABLE,
            message: "the connection test was interrupted".into(),
        })
    });
    (outcome, started.elapsed().as_millis() as u64)
}

/// The typed answer of a connection test: `ok`, a stable `error.code` when it
/// failed, the model count, and the round trip. `detail` repeats the message for
/// older clients.
async fn run_probe(base_url: String, key_ref: Option<String>, model: Option<String>) -> Value {
    let (outcome, latency) = probe(base_url, key_ref, model).await;
    match outcome {
        Ok(probed) => json!({
            "ok": true, "error": null, "detail": "",
            "models": probed.ids.len(), "model_ids": probed.ids, "latency_ms": latency,
            "knightlm": probed.knightlm,
        }),
        Err(error) => json!({
            "ok": false, "error": { "code": error.code, "message": error.message },
            "detail": error.message, "models": 0, "model_ids": [], "latency_ms": latency,
            "knightlm": false,
        }),
    }
}

/// Test a saved provider: reachable, does the key work, is the model listed.
pub async fn test_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ProbeBody>>,
) -> Result<Json<Value>, ApiError> {
    let row = registered(&state, &id).await?;
    let model = body.and_then(|Json(body)| body.model);
    let answer = run_probe(row.base_url.clone(), row.key_ref.clone(), model).await;
    remember_knightlm(&state, &row, answer["knightlm"] == json!(true)).await;
    Ok(Json(answer))
}

/// What is running on this machine right now.
pub async fn scan_local() -> Json<Value> {
    let mut found = Vec::new();
    for (label, default) in LOCAL_CANDIDATES {
        let (base_url, models) = match crate::providers::candidate_base(label, default) {
            Ok(base_url) => {
                let (outcome, _) = probe(base_url.clone(), None, None).await;
                (base_url, outcome.ok().map(|probed| probed.ids))
            }
            Err(_) => ((*default).to_owned(), None),
        };
        found.push(LocalEndpoint {
            label: (*label).to_string(),
            base_url,
            responding: models.is_some(),
            models: models.unwrap_or_default(),
        });
    }
    // The served checkpoint is not an OpenAI endpoint: it answers moves, and its
    // seat is `local:knightlm-serve` / `knightlm-serve`.
    let serve_url = crate::providers::knightlm_serve_url();
    let health = serve_url.replace("/v1/move", "/v1/health");
    let responding = tokio::task::spawn_blocking(move || {
        crate::net::agent(std::time::Duration::from_secs(2))
            .get(&health)
            .call()
            .is_ok()
    })
    .await
    .unwrap_or(false);
    found.push(LocalEndpoint {
        label: rbc_ai::provider::SERVE_PROVIDER
            .trim_start_matches("local:")
            .to_string(),
        base_url: serve_url,
        responding,
        models: if responding {
            vec![rbc_ai::provider::SERVE_MODEL.to_string()]
        } else {
            Vec::new()
        },
    });
    Json(json!({ "endpoints": found }))
}

/// A connection test that finds a KnightLM server (`owned_by: "knightlm"`) stores the kind,
/// so a server added without the preset is still answered through the seam contract.
async fn remember_knightlm(state: &AppState, row: &rbc_db::ProviderRow, knightlm: bool) {
    if knightlm && row.kind != crate::providers::KNIGHTLM_KIND {
        let id = row.id.clone();
        let _ = state
            .with_db(move |db| db.set_provider_kind(&id, crate::providers::KNIGHTLM_KIND))
            .await;
    }
}

/// A registered provider, or 404.
async fn registered(state: &AppState, id: &str) -> Result<rbc_db::ProviderRow, ApiError> {
    let id = id.to_owned();
    state
        .with_db(move |db| db.provider(&id))
        .await?
        .ok_or(ApiError::NotFound)
}

// --- seats -----------------------------------------------------------------

/// The prefix of a seat's `provider` that names a registered provider row:
/// `provider:<id>`. Other spellings (`local:LAMU`, `local:Ollama`, the served
/// checkpoint) keep their existing meaning.
pub const REGISTERED_PREFIX: &str = "provider:";

/// One model seat: which provider, which model name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRef {
    pub provider: String,
    pub model: String,
}

/// Which model holds each seat, and whether chat is on. Stored in the settings
/// table, so it survives a restart; a match carries its own seats and these are
/// what a new match and a coach turn start from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSeats {
    #[serde(default)]
    pub white: Option<SeatRef>,
    #[serde(default)]
    pub black: Option<SeatRef>,
    #[serde(default)]
    pub coach: Option<SeatRef>,
    /// Chat on: a coach turn. Off: the competition (play) harness. Unset follows
    /// the match (a casual game chats, a rated one never does).
    #[serde(default)]
    pub chat: Option<bool>,
}

const SEATS_KEY: &str = "model_seats";

fn store_seats(db: &rbc_db::Db, seats: &ModelSeats) -> anyhow::Result<()> {
    db.set_setting(SEATS_KEY, &serde_json::to_string(seats)?)
}

/// The stored seats, read off the async workers.
pub async fn stored_seats(state: &AppState) -> Result<ModelSeats, ApiError> {
    state.with_db(|db| Ok(load_seats(db))).await
}

fn load_seats(db: &rbc_db::Db) -> ModelSeats {
    db.settings()
        .ok()
        .and_then(|settings| settings.get(SEATS_KEY).cloned())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn check_seat(db: &rbc_db::Db, name: &str, seat: &SeatRef) -> Result<(), ApiError> {
    if seat.model.trim().is_empty() {
        return Err(ApiError::BadRequest(format!(
            "the {name} seat needs a model"
        )));
    }
    if let Some(id) = seat.provider.strip_prefix(REGISTERED_PREFIX) {
        if db.provider(id)?.is_none() {
            return Err(ApiError::BadRequest(format!(
                "the {name} seat names a provider that is not registered"
            )));
        }
    } else if let Some(label) = seat.provider.strip_prefix("local:") {
        // Only what a match can reach: a bad label saved here would fail every
        // later turn. A bad RBC_LAMU_PORT does not stop a seat being saved.
        let reachable = seat.provider == rbc_ai::provider::SERVE_PROVIDER
            || rbc_ai::provider::is_test_bot(&seat.provider)
            || crate::providers::local_base(label).is_some();
        if !reachable {
            return Err(ApiError::BadRequest(format!(
                "the {name} seat names a local provider this app does not scan for"
            )));
        }
    } else {
        return Err(ApiError::BadRequest(format!(
            "the {name} seat's provider is `provider:<id>` or `local:<name>`"
        )));
    }
    Ok(())
}

pub async fn get_seats(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!(stored_seats(&state).await?)))
}

pub async fn put_seats(
    State(state): State<AppState>,
    Json(seats): Json<ModelSeats>,
) -> Result<Json<Value>, ApiError> {
    let db = state.db.clone();
    blocking(move || {
        for (name, seat) in [
            ("white", &seats.white),
            ("black", &seats.black),
            ("coach", &seats.coach),
        ] {
            if let Some(seat) = seat {
                check_seat(&db, name, seat)?;
            }
        }
        store_seats(&db, &seats)?;
        Ok(Json(json!(seats)))
    })
    .await?
}
