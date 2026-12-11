//! Workspace, board and study HTTP routes (schema v4 domain).

use axum::{
    Json,
    extract::{Path, Query, State},
    response::sse::{Event, KeepAlive, Sse},
};
use rbc_db::{Board, BoardWriteError, Chapter, Study, StudyProgress, StudyVersion, Workspace};
use serde::Deserialize;

use rbc_ai::game::{Match, MatchConfig, MatchSnapshot, Player};

use crate::ai_host::now_ms;
use crate::api::{ApiError, AppState};

fn write_error(error: BoardWriteError) -> ApiError {
    match error {
        BoardWriteError::NotFound(_) => ApiError::NotFound,
        BoardWriteError::Conflict { .. } | BoardWriteError::CopyRequired => {
            ApiError::Conflict(error.to_string())
        }
        BoardWriteError::Db(message) => ApiError::Internal(anyhow::anyhow!(message)),
    }
}

/// Run `work` on the blocking pool. The database is one connection behind a
/// mutex, and a keyring lookup can wait on a person: either would otherwise
/// hold an async worker, and every request queued behind it, while it waits.
///
/// Work that panicked answers "internal error": the panic hook has printed its
/// message, which can name paths or SQL and is not the client's to read.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApiError::Internal(anyhow::Error::new(error).context("internal error")))
}

impl AppState {
    /// Database work, on the blocking pool: a call can wait on the one
    /// connection behind an import or a migration, and an async worker must not.
    pub(crate) async fn with_db<T: Send + 'static>(
        &self,
        work: impl FnOnce(&rbc_db::Db) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<T, ApiError> {
        let db = self.db.clone();
        Ok(blocking(move || work(&db)).await??)
    }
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

#[cfg(test)]
mod tests {
    use axum::response::IntoResponse;
    use http_body_util::BodyExt;

    #[tokio::test]
    async fn work_that_panicked_answers_500_without_its_message() {
        let error = super::blocking::<()>(|| panic!("secret /home/x/db.sqlite"))
            .await
            .expect_err("the work panicked");
        let response = error.into_response();
        assert_eq!(response.status(), 500);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            String::from_utf8_lossy(&body),
            r#"{"error":"internal error"}"#
        );
    }

    /// A handler reaches the database through `AppState::with_db` or a clone
    /// it moves to the blocking pool, so a lock held by an import never stalls
    /// an async worker.
    #[test]
    fn domain_handlers_use_the_database_off_the_async_workers() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/domain_api");
        // Built here so this file does not match itself.
        let field = format!("{}.db", "state");
        let mut direct = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            // Without whitespace, so a call split over lines is seen too.
            let text: String = std::fs::read_to_string(&path)
                .unwrap()
                .split_whitespace()
                .collect();
            if text.matches(&field).count() > text.matches(&format!("{field}.clone()")).count() {
                direct.push(path.display().to_string());
            }
        }
        assert!(direct.is_empty(), "use with_db in {direct:?}");
    }
}
