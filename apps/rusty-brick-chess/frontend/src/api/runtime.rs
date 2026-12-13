//! The managed KnightLM runtime: its state, getting it, starting and stopping it.

use super::*;

pub use rbc_wire::{Phase, RuntimeMode, RuntimeStatus};

pub async fn knightlm_runtime() -> Result<RuntimeStatus, String> {
    get("/api/knightlm/runtime").json().await
}

/// Starts the download and answers at once; poll `knightlm_runtime`.
pub async fn install_knightlm_runtime() -> Result<RuntimeStatus, String> {
    post_empty("/api/knightlm/runtime/install").json().await
}

/// Answers once the model is up.
pub async fn start_knightlm_runtime() -> Result<RuntimeStatus, String> {
    post_empty("/api/knightlm/runtime/start").json().await
}

/// Stops the model, or a start in flight; answers with the state after it.
pub async fn stop_knightlm_runtime() -> Result<RuntimeStatus, String> {
    post_empty("/api/knightlm/runtime/stop").json().await
}
