//! The managed KnightLM runtime: its state, getting it and starting it.

use super::*;

pub async fn knightlm_runtime() -> Result<Value, String> {
    get("/api/knightlm/runtime").json().await
}

/// Starts the download and answers at once; poll `knightlm_runtime`.
pub async fn install_knightlm_runtime() -> Result<Value, String> {
    post_empty("/api/knightlm/runtime/install").json().await
}

/// Answers once the model is up.
pub async fn start_knightlm_runtime() -> Result<Value, String> {
    post_empty("/api/knightlm/runtime/start").json().await
}
