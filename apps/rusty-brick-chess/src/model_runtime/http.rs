//! The routes: `/api/knightlm/runtime` and its install, start and stop.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use rbc_wire::{BaseModel, RuntimeMode, RuntimeStatus};

use super::{Code, Coded, Runtime, host_target, runtime_for};
use crate::api::{ApiError, AppState, blocking};

impl Runtime {
    /// The body every route answers with.
    fn status(&self, db: &rbc_db::Db) -> RuntimeStatus {
        let phase = self.phase();
        let python = self.python_info(false);
        let note = if self.config.fake {
            "Test mode: a stand-in server that plays the first legal move. Not the model."
        } else if python.cuda {
            "A GPU was found; the model runs on it."
        } else {
            "No GPU was found. The model runs on the CPU, so each reply can take tens of seconds."
        };
        let base = &self.config.manifest.base;
        RuntimeStatus {
            phase,
            mode: if self.config.fake {
                RuntimeMode::Fake
            } else {
                RuntimeMode::Real
            },
            installed: self.files_installed(),
            download_bytes: self.config.manifest.total_bytes(),
            python_download_bytes: self.python_download_bytes(false),
            python_downloadable: self.config.manifest.python_for(host_target()).is_some(),
            python,
            device_note: note.into(),
            dev_source: self.config.dev_base_dir.is_some(),
            base: BaseModel {
                repo: base.repo.clone(),
                revision: base.revision.clone(),
                license: base.license.clone(),
            },
            provider_id: self.provider_id(db),
        }
    }
}

fn runtime(state: &AppState) -> Result<Arc<Runtime>, ApiError> {
    Ok(runtime_for(&state.data_dir)?)
}

/// A failed start or install as the client sees it. What the runtime's state does not allow is a
/// conflict; a server that could not be brought up is a failure upstream.
fn refusal(error: anyhow::Error) -> ApiError {
    let Some(Coded(code, message)) = error.downcast_ref::<Coded>() else {
        return ApiError::Internal(error);
    };
    let message = message.clone();
    // Every code is listed, so a new one cannot compile without a status.
    match code {
        Code::Busy | Code::NotInstalled | Code::StartCancelled => ApiError::Conflict(message),
        Code::PythonMissing
        | Code::PythonSetupFailed
        | Code::DownloadFailed
        | Code::HashMismatch
        | Code::AdapterInvalid
        | Code::ModelCodeMissing
        | Code::ServerExited
        | Code::StartTimeout
        | Code::InstallFailed
        | Code::StartFailed => ApiError::Upstream(message),
    }
}

/// `GET /api/knightlm/runtime`
pub async fn get_status(State(state): State<AppState>) -> Result<Json<RuntimeStatus>, ApiError> {
    let runtime = runtime(&state)?;
    Ok(Json(blocking(move || runtime.status(&state.db)).await?))
}

/// `POST /api/knightlm/runtime/install` (returns at once; poll the status)
pub async fn post_install(State(state): State<AppState>) -> Result<Json<RuntimeStatus>, ApiError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.install()?;
        Ok(Json(runtime.status(&state.db)))
    })
    .await?
    .map_err(refusal)
}

/// `POST /api/knightlm/runtime/start` (waits until the server answers, then registers it)
pub async fn post_start(State(state): State<AppState>) -> Result<Json<RuntimeStatus>, ApiError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.start(&state.db)?;
        Ok(Json(runtime.status(&state.db)))
    })
    .await?
    .map_err(refusal)
}

/// `POST /api/knightlm/runtime/stop`
pub async fn post_stop(State(state): State<AppState>) -> Result<Json<RuntimeStatus>, ApiError> {
    let runtime = runtime(&state)?;
    Ok(Json(
        blocking(move || {
            runtime.stop();
            runtime.status(&state.db)
        })
        .await?,
    ))
}
