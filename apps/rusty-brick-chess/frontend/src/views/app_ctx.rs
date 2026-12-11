use leptos::prelude::*;

use crate::model::AnalysisPosition;
use crate::views::AppState;

/// Shared state for the extracted views. Signals are `Copy`, so the whole
/// context stays cheap to pass around.
#[derive(Clone, Copy)]
pub struct AppCtx {
    /// The shared signals; `ctx.tab` etc. reach them through `Deref`.
    pub state: AppState,
    pub analysis_position: Memo<AnalysisPosition>,
    pub opening_fen: RwSignal<String>,
    pub detailed_workspaces: RwSignal<std::collections::BTreeSet<u32>>,
}

impl std::ops::Deref for AppCtx {
    type Target = AppState;

    fn deref(&self) -> &AppState {
        &self.state
    }
}
