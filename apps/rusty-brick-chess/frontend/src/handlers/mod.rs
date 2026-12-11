//! The app's event handlers, grouped by area. Each takes the shared `AppState` and
//! returns the closure a view calls; a view, or a handler that calls another,
//! builds it where it needs it. So a handler keeps no state of its own: what it
//! remembers lives in `AppState` (a source rule checks).

mod analysis;
mod library;
mod play;
mod settings;
mod workspaces;

pub(crate) use analysis::*;
pub(crate) use library::*;
pub(crate) use play::*;
pub(crate) use settings::*;
pub(crate) use workspaces::*;
