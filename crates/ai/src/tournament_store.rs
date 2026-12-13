//! Keeping a running tournament alive across a restart.
//!
//! The schedule, its queue and its budget are one JSON blob (a tournament is a
//! domain object; the database's job is to keep it whole), plus a projected
//! standings table so a leaderboard does not have to replay anything.

use anyhow::Result;
use rbc_db::rating::LedgerRow;
use rbc_db::tournament::{StandingRow, TournamentRow};

use crate::ratings::RatingGame;
use crate::tournament::Running;

/// What a `tournaments` row says a schedule format is.
fn format_name(running: &Running) -> &'static str {
    match running.schedule.format {
        crate::tournament::Format::Swiss { .. } => "swiss",
        crate::tournament::Format::Knockout => "knockout",
        crate::tournament::Format::DoubleRoundRobin => "double-round-robin",
    }
}

/// Persist a tournament: its state, its status and its projected standings.
pub fn save(db: &rbc_db::Db, running: &Running) -> Result<()> {
    let (row, rows) = rows(running)?;
    db.save_tournament(&row, &rows)
}

/// Persist a tournament whose round just closed, and rate that round's
/// `games` as one period, in one transaction.
pub fn save_closing_round(
    db: &rbc_db::Db,
    running: &Running,
    games: &[RatingGame],
) -> Result<Vec<LedgerRow>> {
    let (row, rows) = rows(running)?;
    db.save_tournament_with_period(
        &row,
        &rows,
        |period| crate::ratings::sides(period, games),
        crate::ratings::rate,
    )
}

fn rows(running: &Running) -> Result<(TournamentRow, Vec<StandingRow>)> {
    let row = TournamentRow {
        id: running.id.clone(),
        name: running.name.clone(),
        format: format_name(running).to_string(),
        status: running.status.as_str().to_string(),
        state_json: serde_json::to_string(running)?,
    };
    let rows: Vec<StandingRow> = running
        .standings()
        .into_iter()
        .map(|standing| StandingRow {
            competitor: standing.id,
            points: standing.points,
            played: standing.played as i64,
            wins: standing.wins as i64,
            buchholz: standing.buchholz,
            sonneborn_berger: standing.sonneborn_berger,
        })
        .collect();
    Ok((row, rows))
}

/// Load a tournament back, exactly as it was left: one stored running is
/// still marked so, and the games in flight were never recorded, so they are
/// still in the queue. Whether anything is playing it is the server's to say.
pub fn load(db: &rbc_db::Db, id: &str) -> Result<Option<Running>> {
    let Some(row) = db.tournament(id)? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_str(&row.state_json)?))
}

/// Every stored tournament. One whose state cannot be read is left out, so it
/// does not hide the others, and named on stderr.
pub fn all(db: &rbc_db::Db) -> Result<Vec<Running>> {
    let mut out = Vec::new();
    for row in db.tournaments()? {
        match serde_json::from_str(&row.state_json) {
            Ok(running) => out.push(running),
            Err(error) => eprintln!(
                "RustyBrickChess WARNING: tournament {} cannot be read and is not listed: {error}",
                row.id
            ),
        }
    }
    Ok(out)
}

/// The projected standings for a tournament, best first.
pub fn standings(db: &rbc_db::Db, id: &str) -> Result<Vec<StandingRow>> {
    db.standings_of(id)
}
