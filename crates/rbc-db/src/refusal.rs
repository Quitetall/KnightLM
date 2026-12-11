//! The answer to a request the database turns down.

use std::fmt;

/// Why a caller's request was turned down, as opposed to the database failing.
///
/// Raise one with `anyhow::bail!(Refusal::Invalid(..))` wherever the caller's
/// input or the state of the thing it names is the problem. The server reads the
/// kind to pick the status, so anything else stays an internal error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The input is malformed, or the thing it names does not allow this.
    Invalid(String),
    /// The thing it names does not exist.
    NotFound(String),
    /// The thing changed since the caller read it.
    Conflict(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) | Self::NotFound(message) | Self::Conflict(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// Blame the caller's input for `error`, keeping its text.
pub(crate) fn invalid(error: impl Into<anyhow::Error>) -> anyhow::Error {
    let error = error.into();
    let message = error.to_string();
    error.context(Refusal::Invalid(message))
}

pub(crate) fn not_found(what: &str, id: &str) -> Refusal {
    Refusal::NotFound(format!("{what} {id} not found"))
}
