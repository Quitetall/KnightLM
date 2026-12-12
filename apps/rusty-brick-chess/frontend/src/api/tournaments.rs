//! The leaderboard's own requests.

use super::post_empty;
use rbc_wire::LeaderboardRow;

/// Work every rating out again from the rated games, and read the leaderboard.
pub async fn rebuild_ratings() -> Result<Vec<LeaderboardRow>, String> {
    post_empty("/api/ai/ratings/rebuild").json().await
}
