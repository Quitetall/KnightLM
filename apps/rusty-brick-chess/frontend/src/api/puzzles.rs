//! Puzzles and attempts.

use super::*;

use rbc_wire::{AttemptsQuery, Imported, PuzzleCsv, PuzzleQuery, PuzzleRated, PuzzleTry};
pub use rbc_wire::{Puzzle, PuzzleAttempt, ThemeCount};

pub async fn next_puzzle(
    rating: Option<i32>,
    theme: Option<&str>,
) -> Result<Option<Puzzle>, String> {
    let query = PuzzleQuery {
        rating,
        theme: theme.filter(|t| !t.is_empty()).map(str::to_owned),
    };
    get_with("/api/puzzles/next", &query).json().await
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
    let query = AttemptsQuery { limit: Some(limit) };
    get_with("/api/puzzles/attempts", &query).json().await
}
