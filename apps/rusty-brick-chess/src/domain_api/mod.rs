//! Workspace, board and study HTTP routes (schema v4 domain).

use axum::{
    Json,
    extract::{Path, Query, State},
    response::sse::{Event, KeepAlive, Sse},
};
use rbc_db::{Board, BoardWriteError, Chapter, Study, StudyProgress, StudyVersion, Workspace};
use serde::Deserialize;

use rbc_ai::game::{Match, MatchConfig, MatchSnapshot, Player};

use crate::api::{ApiError, AppState};

fn write_error(error: BoardWriteError) -> ApiError {
    match error {
        BoardWriteError::NotFound(id) => ApiError::BadRequest(format!("board {id} not found")),
        BoardWriteError::Conflict { current } => {
            ApiError::BadRequest(format!("board revision conflict (current {current})"))
        }
        BoardWriteError::CopyRequired => {
            ApiError::BadRequest("board is locked or published; copy it to edit".into())
        }
        BoardWriteError::Db(message) => ApiError::Internal(anyhow::anyhow!(message)),
    }
}

/// Run `work` on the blocking pool. The database is one connection behind a
/// mutex, and a keyring lookup can wait on a person: either would otherwise
/// hold an async worker, and every request queued behind it, while it waits.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))
}

mod ai_sessions;
mod approvals;
mod compare;
mod match_chat;
mod matches;
mod stream;
mod studies;
mod tournaments;
mod watch;
mod workspaces;

pub use ai_sessions::*;
pub use approvals::*;
pub use compare::*;
pub use match_chat::*;
pub use matches::*;
pub use stream::*;
pub use studies::*;
pub use tournaments::*;
pub use watch::*;
pub use workspaces::*;

/// The wall clock, in Unix milliseconds.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
