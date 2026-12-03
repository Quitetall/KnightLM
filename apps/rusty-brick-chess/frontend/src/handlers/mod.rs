//! The app's event handlers, grouped by area. Each takes the shared `AppState` and
//! returns the closure a view or `App()` wires up; a handler that calls another
//! rebuilds it the same way, so nothing here needs `App()`'s locals.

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
