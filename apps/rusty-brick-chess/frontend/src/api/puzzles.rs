//! Puzzles and attempts.

use super::*;

use rbc_wire::{Imported, PuzzleCsv, PuzzleRated, PuzzleTry};
pub use rbc_wire::{Puzzle, PuzzleAttempt, ThemeCount};

pub async fn next_puzzle(
    rating: Option<i32>,
    theme: Option<&str>,
) -> Result<Option<Puzzle>, String> {
    let mut url = "/api/puzzles/next".to_owned();
    let mut sep = '?';
    if let Some(r) = rating {
        url.push_str(&format!("{sep}rating={r}"));
        sep = '&';
    }
    if let Some(theme) = theme.filter(|t| !t.is_empty()) {
        url.push_str(&format!("{sep}theme={}", encode(theme)));
    }
    get(&url).json().await
}

pub async fn puzzle_themes() -> Result<Vec<ThemeCount>, String> {
    get("/api/puzzles/themes").json().await
}

pub async fn puzzle_attempt(puzzle_id: &str, solved: bool) -> Result<(i32, i32), String> {
    let body = PuzzleTry {
        puzzle_id: puzzle_id.into(),
        solved,
    };
    let rated: PuzzleRated = post("/api/puzzles/attempt", &body).json().await?;
    Ok((rated.rating_before, rated.rating_after))
}

pub async fn import_puzzles(csv: &str) -> Result<usize, String> {
    let done: Imported = post("/api/puzzles/import", &PuzzleCsv { csv: csv.into() })
        .json()
        .await?;
    Ok(done.imported)
}

pub async fn puzzle_attempts(limit: u32) -> Result<Vec<PuzzleAttempt>, String> {
    get(&format!("/api/puzzles/attempts?limit={limit}"))
        .json()
        .await
}
