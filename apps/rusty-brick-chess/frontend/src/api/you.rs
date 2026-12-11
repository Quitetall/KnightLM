//! Your own chess, for Home.

use super::*;

pub use rbc_wire::{You, YourGame, YourMistake};

pub async fn you(player: &str) -> Result<You, String> {
    let url = if player.is_empty() {
        "/api/you".to_owned()
    } else {
        format!("/api/you?player={}", encode(player))
    };
    get(&url).json().await
}
