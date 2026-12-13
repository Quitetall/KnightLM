//! HTTP surface for the provider registry.
//!
//! Four things a person can do: see the providers, add or change one, test that
//! it answers, and ask this machine what is running locally. Nothing here returns
//! or accepts a secret — a request carries a `key_ref`, a name, and the answer
//! carries whether that name resolves, never what it resolves to.

use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};

use crate::api::blocking;
use crate::api::{ApiError, AppState};
use crate::providers::{
    LOCAL_CANDIDATES, ProbeError, Probed, acceptable_base_url, capabilities_of, origin,
    probe_endpoint_models, provider_key, validate_provider_key_ref,
};
use rbc_wire::{
    EditProvider, LocalEndpoint, LocalScan, ModelCard, ModelSeats, NewProvider, ProbeFailure,
    Provider, ProviderList, ProviderTest, SeatRef,
};

/// A row as the client sees it. Blocking: whether its key resolves can mean a
/// keyring lookup that waits for a person.
fn provider_view(data_dir: &std::path::Path, row: &rbc_db::ProviderRow) -> Provider {
    let models: Vec<ModelCard> = serde_json::from_str(&row.models_json).unwrap_or_default();
    // Whether the named secret resolves, and from where. Never the value. A
    // reference not saved for this address here is not looked up at all.
    let (resolved, source) = match row.key_ref.as_deref() {
        Some(reference) => match provider_key(data_dir, reference, &row.base_url) {
            Ok(Some((_, source))) => (true, format!("{source:?}")),
            Ok(None) => (false, "unresolved".to_string()),
            Err(_) => (false, "unusable".to_string()),
        },
        None => (false, "no reference".to_string()),
    };
    Provider {
        id: row.id.clone(),
        label: row.label.clone(),
        kind: row.kind.clone(),
        base_url: row.base_url.clone(),
        key_ref: row.key_ref.clone(),
        key_resolves: resolved,
        key_source: source,
        models,
        created: row.created,
        updated: row.updated,
    }
}

/// One row as the client sees it, worked out off the async workers.
async fn one_provider(
    state: &AppState,
    row: rbc_db::ProviderRow,
) -> Result<Json<Provider>, ApiError> {
    let data_dir = state.data_dir.clone();
    Ok(Json(
        blocking(move || provider_view(&data_dir, &row)).await?,
    ))
}

/// Record that the person saved this row here: chat may go to its address,
/// and its key reference (if any) may be sent there.
async fn confirm_provider(state: &AppState, row: &rbc_db::ProviderRow) -> Result<(), ApiError> {
    let (data_dir, origin) = (state.data_dir.clone(), origin(&row.base_url));
    let key_ref = row.key_ref.clone();
    blocking(move || {
        crate::app_config::update(&data_dir, |config| {
            config.trust(key_ref.as_deref(), &origin)
        })
    })
    .await??;
    Ok(())
}

pub async fn list_providers(State(state): State<AppState>) -> Result<Json<ProviderList>, ApiError> {
    let data_dir = state.data_dir.clone();
    let providers = state
        .with_db(move |db| {
            Ok(db
                .list_providers()?
                .iter()
                .map(|row| provider_view(&data_dir, row))
                .collect())
        })
        .await?;
    Ok(Json(ProviderList { providers }))
}

pub async fn add_provider(
    State(state): State<AppState>,
    Json(mut body): Json<NewProvider>,
) -> Result<Json<Provider>, ApiError> {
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
        validate_provider_key_ref(reference).map_err(ApiError::BadRequest)?;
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
    confirm_provider(&state, &row).await?;
    one_provider(&state, row).await
}

pub async fn edit_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<EditProvider>,
) -> Result<Json<Provider>, ApiError> {
    if let Some(base) = body.base_url.as_deref()
        && !acceptable_base_url(base)
    {
        return Err(ApiError::BadRequest(
            "a base URL starts with http:// or https://".into(),
        ));
    }
    if let Some(Some(reference)) = body.key_ref.as_ref() {
        validate_provider_key_ref(reference).map_err(ApiError::BadRequest)?;
    }
    let label = body.label.as_deref().map(str::trim).map(str::to_owned);
    if label.as_deref() == Some("") {
        return Err(ApiError::BadRequest("a provider needs a label".into()));
    }
    let key_ref = body
        .key_ref
        .map(|inner| inner.map(|value| value.trim().to_string()))
        .map(|inner| inner.filter(|value| !value.is_empty()));
    // Saving the reference (or its absence) confirms the row at its address,
    // as Settings does on every save; an edit that only moves the address
    // does not carry the key along.
    let restated = key_ref.is_some();
    let base_url = body.base_url.map(|url| url.trim().to_owned());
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
    let row = updated.ok_or(ApiError::NotFound)?;
    if restated {
        confirm_provider(&state, &row).await?;
    }
    one_provider(&state, row).await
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
    let (outcome, latency) = probe(
        state.data_dir.clone(),
        row.base_url.clone(),
        row.key_ref.clone(),
        None,
    )
    .await;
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

#[derive(serde::Deserialize, Default)]
pub struct ProbeBody {
    /// When set, the test also checks that the endpoint lists this model.
    #[serde(default)]
    pub model: Option<String>,
}

/// Ask an endpoint for its models off the async workers, and time it. A probe
/// that panicked reads as unreachable, never with the panic's text.
async fn probe(
    data_dir: std::path::PathBuf,
    base_url: String,
    key_ref: Option<String>,
    model: Option<String>,
) -> (Result<Probed, ProbeError>, u64) {
    let started = std::time::Instant::now();
    let outcome = tokio::task::spawn_blocking(move || {
        probe_endpoint_models(&data_dir, &base_url, key_ref.as_deref(), model.as_deref())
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
async fn run_probe(
    data_dir: std::path::PathBuf,
    base_url: String,
    key_ref: Option<String>,
    model: Option<String>,
) -> ProviderTest {
    let (outcome, latency_ms) = probe(data_dir, base_url, key_ref, model).await;
    match outcome {
        Ok(probed) => ProviderTest {
            ok: true,
            error: None,
            detail: String::new(),
            models: probed.ids.len(),
            model_ids: probed.ids,
            latency_ms,
            knightlm: probed.knightlm,
        },
        Err(error) => ProviderTest {
            ok: false,
            detail: error.message.clone(),
            error: Some(ProbeFailure {
                code: error.code.to_owned(),
                message: error.message,
            }),
            models: 0,
            model_ids: Vec::new(),
            latency_ms,
            knightlm: false,
        },
    }
}

/// Test a saved provider: reachable, does the key work, is the model listed.
pub async fn test_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ProbeBody>>,
) -> Result<Json<ProviderTest>, ApiError> {
    let row = registered(&state, &id).await?;
    let model = body.and_then(|Json(body)| body.model);
    let answer = run_probe(
        state.data_dir.clone(),
        row.base_url.clone(),
        row.key_ref.clone(),
        model,
    )
    .await;
    remember_knightlm(&state, &row, answer.knightlm).await;
    Ok(Json(answer))
}

/// What is running on this machine right now.
pub async fn scan_local(State(state): State<AppState>) -> Json<LocalScan> {
    let mut found = Vec::new();
    for (label, default) in LOCAL_CANDIDATES {
        let (base_url, models) = match crate::providers::candidate_base(label, default) {
            Ok(base_url) => {
                let (outcome, _) =
                    probe(state.data_dir.clone(), base_url.clone(), None, None).await;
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
    Json(LocalScan { endpoints: found })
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

const SEATS_KEY: &str = "model_seats";

/// The stored seats, read off the async workers.
pub async fn stored_seats(state: &AppState) -> Result<ModelSeats, ApiError> {
    state.with_db(load_seats).await
}

/// The stored seats, with a seat empty whose registered provider is gone. It
/// would fail every later coach turn and every seat save, so it falls back to
/// its default. Checking here rather than when a provider is deleted means no
/// seat saved meanwhile is lost, and none outlives its provider.
fn load_seats(db: &rbc_db::Db) -> anyhow::Result<ModelSeats> {
    let mut seats: ModelSeats = db
        .setting(SEATS_KEY)?
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let registered: Vec<String> = db.list_providers()?.into_iter().map(|row| row.id).collect();
    for seat in [&mut seats.white, &mut seats.black, &mut seats.coach] {
        let gone = seat
            .as_ref()
            .and_then(|seat| seat.provider.strip_prefix(REGISTERED_PREFIX))
            .is_some_and(|id| !registered.iter().any(|known| known == id));
        if gone {
            *seat = None;
        }
    }
    Ok(seats)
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
    } else if !(seat.provider == "local" && seat.model == "assistant") {
        // `local/assistant` is Settings' default model, which matches reach
        // through the model URL.
        return Err(ApiError::BadRequest(format!(
            "the {name} seat's provider is `provider:<id>`, `local:<name>` or `local` with the model `assistant`"
        )));
    }
    Ok(())
}

pub async fn get_seats(State(state): State<AppState>) -> Result<Json<ModelSeats>, ApiError> {
    Ok(Json(stored_seats(&state).await?))
}

pub async fn put_seats(
    State(state): State<AppState>,
    Json(seats): Json<ModelSeats>,
) -> Result<Json<ModelSeats>, ApiError> {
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
        db.set_setting(SEATS_KEY, &serde_json::to_string(&seats)?)?;
        Ok(Json(seats))
    })
    .await?
}
