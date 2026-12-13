//! Storage for the rating pool: staged games, the ledger, the current table and
//! the anchors.
//!
//! The Glicko-2 arithmetic and the period rules live in `rbc-ai`, which depends
//! on this crate; this module only knows how the rows are shaped. That keeps the
//! dependency direction honest and lets the maths be tested without a database.
//! A period is applied in one transaction: the arithmetic comes in as a closure,
//! called between the reads it needs and the writes it decides.

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Db;

/// A game waiting for, or already part of, a rating period.
#[derive(Debug, Clone, PartialEq)]
pub struct RatedGame {
    pub period: i64,
    pub competitor: String,
    pub opponent: String,
    /// `1.0` win, `0.5` draw, `0.0` loss, from `competitor`'s side.
    pub score: f64,
    pub ruleset: String,
}

/// One side's before/after snapshot for a period.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerRow {
    pub period: i64,
    pub competitor: String,
    pub opponent: String,
    pub score: f64,
    pub before: (f64, f64, f64),
    pub after: (f64, f64, f64),
}

/// A competitor's current rating.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentRating {
    pub competitor: String,
    pub rating: f64,
    pub deviation: f64,
    pub volatility: f64,
    pub games: i64,
    pub period: i64,
}

/// A rating triple: value, deviation, volatility.
pub type RatingTriple = (f64, f64, f64);

/// What a rating period opens with: its staged games, and the state each
/// competitor in them starts from.
#[derive(Debug, Clone, PartialEq)]
pub struct PeriodOpening {
    pub period: i64,
    pub games: Vec<RatedGame>,
    /// Ratings that never move. Their rows are never written.
    pub anchors: BTreeMap<String, RatingTriple>,
    /// The stored rating of every competitor in the period that has one.
    pub ratings: BTreeMap<String, RatingTriple>,
}

fn stage_in(tx: &Connection, game: &RatedGame) -> Result<()> {
    tx.execute(
        "INSERT INTO rating_games (period, competitor, opponent, score, ruleset, created)
         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())",
        params![
            game.period,
            game.competitor,
            game.opponent,
            game.score,
            game.ruleset
        ],
    )?;
    Ok(())
}

fn rated_games_in(conn: &Connection, period: i64) -> Result<Vec<RatedGame>> {
    let mut statement = conn.prepare(
        "SELECT period, competitor, opponent, score, ruleset
         FROM rating_games WHERE period = ?1 ORDER BY id",
    )?;
    let rows = statement
        .query_map(params![period], |row| {
            Ok(RatedGame {
                period: row.get(0)?,
                competitor: row.get(1)?,
                opponent: row.get(2)?,
                score: row.get(3)?,
                ruleset: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn rating_periods_in(conn: &Connection) -> Result<Vec<i64>> {
    let mut statement = conn.prepare("SELECT DISTINCT period FROM rating_games ORDER BY period")?;
    let rows = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn rating_anchors_in(conn: &Connection) -> Result<Vec<(String, RatingTriple)>> {
    let mut statement =
        conn.prepare("SELECT competitor, rating, deviation, volatility FROM rating_anchors")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn rating_of_in(conn: &Connection, competitor: &str) -> Result<Option<RatingTriple>> {
    Ok(conn
        .query_row(
            "SELECT rating, deviation, volatility FROM ratings WHERE competitor = ?1",
            params![competitor],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

fn current_ratings_in(conn: &Connection) -> Result<Vec<CurrentRating>> {
    let mut statement = conn
        .prepare("SELECT competitor, rating, deviation, volatility, games, period FROM ratings")?;
    let mut rows = statement
        .query_map([], |row| {
            Ok(CurrentRating {
                competitor: row.get(0)?,
                rating: row.get(1)?,
                deviation: row.get(2)?,
                volatility: row.get(3)?,
                games: row.get(4)?,
                period: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.sort_by(|a, b| {
        let rank = |r: &CurrentRating| r.rating - 2.0 * r.deviation;
        rank(b)
            .partial_cmp(&rank(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(rows)
}

/// Apply one staged period: read what it opens with, let `rate` work out the
/// ledger, then append the ledger and move every competitor that is not an
/// anchor to its last row's `after`, counting its games.
fn apply_period_in(
    tx: &Connection,
    period: i64,
    rate: impl FnOnce(&PeriodOpening) -> Result<Vec<LedgerRow>>,
) -> Result<Vec<LedgerRow>> {
    let games = rated_games_in(tx, period)?;
    if games.is_empty() {
        return Ok(Vec::new());
    }
    let mut ratings = BTreeMap::new();
    for who in games.iter().flat_map(|g| [&g.competitor, &g.opponent]) {
        if !ratings.contains_key(who)
            && let Some(rating) = rating_of_in(tx, who)?
        {
            ratings.insert(who.clone(), rating);
        }
    }
    let opening = PeriodOpening {
        period,
        games,
        anchors: rating_anchors_in(tx)?.into_iter().collect(),
        ratings,
    };
    let ledger = rate(&opening)?;
    let mut moved: BTreeMap<&str, (RatingTriple, i64)> = BTreeMap::new();
    for row in &ledger {
        tx.execute(
            "INSERT INTO rating_ledger
             (period, competitor, opponent, score,
              before_rating, before_deviation, before_volatility,
              after_rating, after_deviation, after_volatility, created)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, unixepoch())",
            params![
                row.period,
                row.competitor,
                row.opponent,
                row.score,
                row.before.0,
                row.before.1,
                row.before.2,
                row.after.0,
                row.after.1,
                row.after.2
            ],
        )?;
        if !opening.anchors.contains_key(&row.competitor) {
            let games = moved.get(row.competitor.as_str()).map_or(0, |(_, n)| *n);
            moved.insert(&row.competitor, (row.after, games + 1));
        }
    }
    for (competitor, (rating, games)) in moved {
        tx.execute(
            "INSERT INTO ratings (competitor, rating, deviation, volatility, games, period, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch())
             ON CONFLICT(competitor) DO UPDATE SET
                 rating = excluded.rating,
                 deviation = excluded.deviation,
                 volatility = excluded.volatility,
                 games = ratings.games + excluded.games,
                 period = excluded.period,
                 updated = excluded.updated",
            params![competitor, rating.0, rating.1, rating.2, games, period],
        )?;
    }
    Ok(ledger)
}

/// Stage a new period and apply it. The period is numbered one past every
/// period staged before it, so periods apply in the order a rebuild replays
/// them; `games` makes the period's rows under that number.
pub(crate) fn close_period_in(
    tx: &Connection,
    games: impl FnOnce(i64) -> Vec<RatedGame>,
    rate: impl FnOnce(&PeriodOpening) -> Result<Vec<LedgerRow>>,
) -> Result<Vec<LedgerRow>> {
    let period: i64 = tx.query_row(
        "SELECT COALESCE(MAX(period), 0) + 1 FROM rating_games",
        [],
        |row| row.get(0),
    )?;
    let games = games(period);
    for game in &games {
        stage_in(tx, game)?;
    }
    apply_period_in(tx, period, rate)
}

impl Db {
    pub fn stage_rated_game(&self, game: &RatedGame) -> Result<()> {
        self.write(|tx| stage_in(tx, game))
    }

    /// Every period that has staged games, oldest first.
    pub fn rating_periods(&self) -> Result<Vec<i64>> {
        rating_periods_in(&self.conn())
    }

    pub fn set_rating_anchor(&self, competitor: &str, rating: (f64, f64, f64)) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO rating_anchors (competitor, rating, deviation, volatility)
                 VALUES (?1, ?2, ?3, ?4)",
                params![competitor, rating.0, rating.1, rating.2],
            )?;
            Ok(())
        })
    }

    pub fn rating_anchors(&self) -> Result<Vec<(String, RatingTriple)>> {
        rating_anchors_in(&self.conn())
    }

    /// A competitor's stored rating, if it has played.
    pub fn rating_of(&self, competitor: &str) -> Result<Option<RatingTriple>> {
        rating_of_in(&self.conn(), competitor)
    }

    /// Apply staged period `period` in one transaction (see [`PeriodOpening`]).
    pub fn apply_rating_period(
        &self,
        period: i64,
        rate: impl FnOnce(&PeriodOpening) -> Result<Vec<LedgerRow>>,
    ) -> Result<Vec<LedgerRow>> {
        self.write(|tx| apply_period_in(tx, period, rate))
    }

    /// Stage and apply a new period in one transaction: nothing of it is kept
    /// unless all of it is.
    pub fn close_rating_period(
        &self,
        games: impl FnOnce(i64) -> Vec<RatedGame>,
        rate: impl FnOnce(&PeriodOpening) -> Result<Vec<LedgerRow>>,
    ) -> Result<Vec<LedgerRow>> {
        self.write(|tx| close_period_in(tx, games, rate))
    }

    /// Drop the cache and the ledger and apply every staged period again, in
    /// one transaction: the staging table is the history.
    pub fn rebuild_ratings(
        &self,
        mut rate: impl FnMut(&PeriodOpening) -> Result<Vec<LedgerRow>>,
    ) -> Result<Vec<CurrentRating>> {
        self.write(|tx| {
            tx.execute_batch("DELETE FROM ratings; DELETE FROM rating_ledger;")?;
            for period in rating_periods_in(tx)? {
                apply_period_in(tx, period, &mut rate)?;
            }
            current_ratings_in(tx)
        })
    }

    pub fn rating_ledger(&self) -> Result<Vec<LedgerRow>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT period, competitor, opponent, score,
                    before_rating, before_deviation, before_volatility,
                    after_rating, after_deviation, after_volatility
             FROM rating_ledger ORDER BY id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(LedgerRow {
                    period: row.get(0)?,
                    competitor: row.get(1)?,
                    opponent: row.get(2)?,
                    score: row.get(3)?,
                    before: (row.get(4)?, row.get(5)?, row.get(6)?),
                    after: (row.get(7)?, row.get(8)?, row.get(9)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn current_ratings(&self) -> Result<Vec<CurrentRating>> {
        current_ratings_in(&self.conn())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(period: i64, competitor: &str, opponent: &str) -> RatedGame {
        RatedGame {
            period,
            competitor: competitor.into(),
            opponent: opponent.into(),
            score: 1.0,
            ruleset: "standard-v1".into(),
        }
    }

    /// Every side moves to 1600, one ledger row per game.
    fn flat(opening: &PeriodOpening) -> Result<Vec<LedgerRow>> {
        Ok(opening
            .games
            .iter()
            .map(|g| LedgerRow {
                period: opening.period,
                competitor: g.competitor.clone(),
                opponent: g.opponent.clone(),
                score: g.score,
                before: (1500.0, 350.0, 0.06),
                after: (1600.0, 300.0, 0.06),
            })
            .collect())
    }

    #[test]
    fn a_period_that_fails_part_way_keeps_nothing() {
        let db = Db::open_memory().unwrap();
        db.connection_for_test()
            .execute_batch(
                "CREATE TRIGGER refuse_b BEFORE INSERT ON ratings
                 WHEN NEW.competitor = 'b' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        let both = |period| vec![game(period, "a", "b"), game(period, "b", "a")];
        assert!(db.close_rating_period(both, flat).is_err(), "b is refused");
        assert!(
            db.rating_ledger().unwrap().is_empty(),
            "no ledger row is kept"
        );
        assert!(db.current_ratings().unwrap().is_empty(), "nor a's rating");
        assert!(db.rating_periods().unwrap().is_empty(), "nor the games");
    }

    #[test]
    fn a_closed_period_comes_after_every_staged_one_and_counts_its_games() {
        let db = Db::open_memory().unwrap();
        db.stage_rated_game(&game(4, "a", "b")).unwrap();
        let two = |period| vec![game(period, "a", "c"), game(period, "a", "d")];
        let ledger = db.close_rating_period(two, flat).unwrap();
        assert!(ledger.iter().all(|row| row.period == 5), "{ledger:?}");
        let a = &db.current_ratings().unwrap()[0];
        assert_eq!((a.rating, a.games, a.period), (1600.0, 2, 5));
        assert!(
            db.close_rating_period(|_| Vec::new(), flat)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            db.rating_periods().unwrap(),
            [4, 5],
            "an empty close stages nothing"
        );
    }

    #[test]
    fn an_anchor_is_never_written() {
        let db = Db::open_memory().unwrap();
        db.set_rating_anchor("engine", (2000.0, 50.0, 0.06))
            .unwrap();
        db.close_rating_period(|period| vec![game(period, "engine", "a")], flat)
            .unwrap();
        assert_eq!(db.rating_of("engine").unwrap(), None);
        assert_eq!(
            db.rating_ledger().unwrap().len(),
            1,
            "its game is in the ledger"
        );
    }
}
