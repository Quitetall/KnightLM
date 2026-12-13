//! The leaderboard's own requests.

use super::{post_empty, put};
use rbc_wire::{LeaderboardRow, ScheduledTournament, TokenCap};

/// Work every rating out again from the rated games, and read the leaderboard.
pub async fn rebuild_ratings() -> Result<Vec<LeaderboardRow>, String> {
    post_empty("/api/ai/ratings/rebuild").json().await
}

/// Set, raise or clear tournament `id`'s token cap.
pub async fn set_token_cap(
    id: &str,
    max_tokens: Option<u64>,
) -> Result<ScheduledTournament, String> {
    put(
        &format!("/api/ai/tournaments/{id}/budget"),
        &TokenCap { max_tokens },
    )
    .json()
    .await
}
