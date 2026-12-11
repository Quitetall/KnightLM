//! Repertoires and their review cards.

use super::*;

use rbc_wire::{CardReview, Imported, NewRepertoire, PgnText};
pub use rbc_wire::{Repertoire, RepertoireCard};

pub async fn repertoires() -> Result<Vec<Repertoire>, String> {
    get("/api/repertoires").json().await
}

pub async fn create_repertoire(name: &str, color: &str) -> Result<Repertoire, String> {
    let body = NewRepertoire {
        name: name.into(),
        color: color.into(),
    };
    post("/api/repertoires", &body).json().await
}

pub async fn delete_repertoire(id: i64) -> Result<(), String> {
    delete(&format!("/api/repertoires/{id}")).done().await
}

pub async fn import_repertoire_pgn(id: i64, pgn: &str) -> Result<usize, String> {
    let body = PgnText { pgn: pgn.into() };
    let done: Imported = post(&format!("/api/repertoires/{id}/import"), &body)
        .json()
        .await?;
    Ok(done.imported)
}

pub async fn next_repertoire_card(id: i64) -> Result<Option<RepertoireCard>, String> {
    get(&format!("/api/repertoires/{id}/next")).json().await
}

pub async fn review_repertoire_card(card_id: i64, correct: bool) -> Result<RepertoireCard, String> {
    post("/api/repertoires/review", &CardReview { card_id, correct })
        .json()
        .await
}

pub async fn import_repertoire_game(repertoire_id: i64, game_id: i64) -> Result<usize, String> {
    let done: Imported = post_empty(&format!(
        "/api/repertoires/{repertoire_id}/import-game/{game_id}"
    ))
    .json()
    .await?;
    Ok(done.imported)
}
