//! The player and event catalogs: counts kept in step with the games, so the
//! lists stay instant on a large database.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::Db;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRow {
    pub name: String,
    pub elo: Option<i32>,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub name: String,
    pub games: i64,
}

impl Db {
    pub fn build_catalogs(&self) -> Result<()> {
        self.write(build_catalogs)
    }

    pub fn players(&self) -> Result<Vec<PlayerRow>> {
        let mut conn = self.conn();
        ensure_catalogs(&mut conn)?;
        top_players(&conn, 500)
    }

    pub fn events(&self) -> Result<Vec<EventRow>> {
        let mut conn = self.conn();
        ensure_catalogs(&mut conn)?;
        top_events(&conn, 300)
    }
    pub fn stats(&self) -> Result<Stats> {
        let mut conn = self.conn();
        ensure_catalogs(&mut conn)?;
        let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |row| row.get(0))?) };
        let mut games = 0i64;
        let mut white_wins = 0i64;
        let mut draws = 0i64;
        let mut black_wins = 0i64;
        let mut unfinished = 0i64;
        {
            let mut stmt = conn.prepare("SELECT result, COUNT(*) FROM games GROUP BY result")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let result: Option<String> = row.get(0)?;
                let n: i64 = row.get(1)?;
                games += n;
                match result.as_deref() {
                    Some("1-0") => white_wins += n,
                    Some("0-1") => black_wins += n,
                    Some("1/2-1/2") => draws += n,
                    _ => unfinished += n,
                }
            }
        }
        let players = count("SELECT COUNT(*) FROM player_stats")?;
        let events = count("SELECT COUNT(*) FROM event_stats")?;
        let collections = count("SELECT COUNT(*) FROM collections")?;
        let puzzles = count("SELECT COUNT(*) FROM puzzles")?;
        let top_players = top_players(&conn, 8)?;
        let top_events = top_events(&conn, 8)?;
        Ok(Stats {
            games,
            white_wins,
            draws,
            black_wins,
            unfinished,
            players,
            events,
            collections,
            puzzles,
            top_players,
            top_events,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub games: i64,
    pub white_wins: i64,
    pub draws: i64,
    pub black_wins: i64,
    pub unfinished: i64,
    pub players: i64,
    pub events: i64,
    pub collections: i64,
    pub puzzles: i64,
    pub top_players: Vec<PlayerRow>,
    pub top_events: Vec<EventRow>,
}

/// The names one game puts in the player and event catalogs.
pub(crate) struct GameNames {
    pub(crate) white: String,
    pub(crate) black: String,
    pub(crate) event: Option<String>,
}

pub(crate) fn game_names(conn: &Connection, id: i64) -> Result<Option<GameNames>> {
    Ok(conn
        .query_row(
            "SELECT white, black, event FROM games WHERE id = ?1",
            params![id],
            |row| {
                Ok(GameNames {
                    white: row.get(0)?,
                    black: row.get(1)?,
                    event: row.get(2)?,
                })
            },
        )
        .optional()?)
}

const COUNT_PLAYERS: &str = "INSERT INTO player_stats (name, elo, games)
     SELECT name, MAX(elo), COUNT(*) FROM (
         SELECT white AS name, white_elo AS elo FROM games
         UNION ALL
         SELECT black AS name, black_elo AS elo FROM games)";
const COUNT_EVENTS: &str = "INSERT INTO event_stats (name, games)
     SELECT event, COUNT(*) FROM games";

pub(crate) fn build_catalogs(conn: &Connection) -> Result<()> {
    conn.execute_batch(&format!(
        "DELETE FROM player_stats;
         {COUNT_PLAYERS} GROUP BY name;
         DELETE FROM event_stats;
         {COUNT_EVENTS} WHERE event IS NOT NULL GROUP BY event;"
    ))?;
    Ok(())
}

/// Every game names two players, so games with no player counted mean that the
/// catalogs were never built, or that a bulk load emptied them and stopped.
fn catalogs_built(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM player_stats) OR NOT EXISTS(SELECT 1 FROM games)",
        [],
        |row| row.get(0),
    )?)
}

fn ensure_catalogs(conn: &mut Connection) -> Result<()> {
    if !catalogs_built(conn)? {
        let tx = conn.savepoint()?;
        build_catalogs(&tx)?;
        tx.commit()?;
    }
    Ok(())
}

/// Count again just the players and events of the games a write touched. Give
/// the names from before the write as well as after it.
pub(crate) fn refresh_catalogs(
    conn: &Connection,
    games: impl IntoIterator<Item = GameNames>,
) -> Result<()> {
    if !catalogs_built(conn)? {
        return build_catalogs(conn);
    }
    let mut players = BTreeSet::new();
    let mut events = BTreeSet::new();
    for game in games {
        players.extend([game.white, game.black]);
        events.extend(game.event);
    }
    let mut forget = conn.prepare("DELETE FROM player_stats WHERE name = ?1")?;
    let mut count = conn.prepare(&format!("{COUNT_PLAYERS} WHERE name = ?1 GROUP BY name"))?;
    for name in players {
        forget.execute([&name])?;
        count.execute([&name])?;
    }
    let mut forget = conn.prepare("DELETE FROM event_stats WHERE name = ?1")?;
    let mut count = conn.prepare(&format!("{COUNT_EVENTS} WHERE event = ?1 GROUP BY event"))?;
    for name in events {
        forget.execute([&name])?;
        count.execute([&name])?;
    }
    Ok(())
}

fn top_players(conn: &Connection, limit: i64) -> Result<Vec<PlayerRow>> {
    let mut stmt = conn
        .prepare("SELECT name, elo, games FROM player_stats ORDER BY games DESC, name LIMIT ?1")?;
    let rows = stmt.query_map([limit], |row| {
        Ok(PlayerRow {
            name: row.get(0)?,
            elo: row.get(1)?,
            games: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn top_events(conn: &Connection, limit: i64) -> Result<Vec<EventRow>> {
    let mut stmt =
        conn.prepare("SELECT name, games FROM event_stats ORDER BY games DESC, name LIMIT ?1")?;
    let rows = stmt.query_map([limit], |row| {
        Ok(EventRow {
            name: row.get(0)?,
            games: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
