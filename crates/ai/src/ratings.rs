//! The rating pool's rules: which games count, how a period is applied, and how
//! the cache is rebuilt from the history.
//!
//! Storage is `rbc_db::rating`; the arithmetic is `crate::glicko`. This module
//! is where the two meet, and it is deliberately the only place that decides
//! what a period *is*, so a tournament can close one period over many games and
//! an ad-hoc match can be a period of one.

use std::collections::BTreeMap;

use anyhow::Result;
use rbc_db::rating::{CurrentRating, LedgerRow, PeriodOpening, RatedGame};

use crate::game::{Match, MatchConfig, MatchResult, Player};
use crate::glicko::{
    Game, GameKind, GlickoConfig, Rating, is_rateable, seat_competitor, unrateable_reason,
};

/// One pool per ruleset; only `standard-v1` exists today.
pub const RATED_RULESET: &str = "standard-v1";

/// A finished game as the pool sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct RatingGame {
    pub white: String,
    pub black: String,
    pub kind: GameKind,
    /// `1.0` white wins, `0.5` draw, `0.0` black wins.
    pub score: f64,
}

impl RatingGame {
    /// A finished match as the pool sees it, or `None` while it is played. A
    /// stand-alone game (a watched one) is closed as a period of its own with
    /// [`close_period`].
    pub fn of_match(game: &Match) -> Option<Self> {
        let result = game.result()?;
        let config = game.config();
        let id = |player: &Player| match player {
            Player::Model { provider, model } => seat_competitor(provider, model),
            Player::Human { name } => format!("human:{name}"),
            Player::Engine { engine, .. } => format!("engine:{engine}"),
        };
        Some(Self {
            white: id(&config.white),
            black: id(&config.black),
            kind: match_kind(config, result),
            score: result.score.white_score(),
        })
    }
}

/// How a finished match counts for the pool: by its seats, whether it was
/// played rated, and how it ended.
pub fn match_kind(config: &MatchConfig, result: &MatchResult) -> GameKind {
    let seats = [&config.white, &config.black];
    if seats
        .iter()
        .any(|seat| matches!(seat, Player::Human { .. }))
    {
        GameKind::Human
    } else if seats
        .iter()
        .any(|seat| matches!(seat, Player::Engine { .. }))
    {
        GameKind::ToolAssisted
    } else if result.termination == crate::play::PROVIDER_FAILURE {
        GameKind::ProviderFailed
    } else if !config.rated || config.ruleset != RATED_RULESET {
        GameKind::Casual
    } else {
        GameKind::ModelVsModel
    }
}

/// The staged rows for the rateable `games`: both sides, each from its own
/// point of view.
pub(crate) fn sides(period: i64, games: &[RatingGame]) -> Vec<RatedGame> {
    games
        .iter()
        .filter(|game| is_rateable(game.kind, RATED_RULESET))
        .flat_map(|game| {
            [
                (&game.white, &game.black, game.score),
                (&game.black, &game.white, 1.0 - game.score),
            ]
            .map(|(competitor, opponent, score)| RatedGame {
                period,
                competitor: competitor.clone(),
                opponent: opponent.clone(),
                score,
                ruleset: RATED_RULESET.to_string(),
            })
        })
        .collect()
}

/// Stage a game in period `period`, refusing one that must not feed the pool
/// and saying why.
pub fn stage(db: &rbc_db::Db, period: i64, game: &RatingGame) -> Result<()> {
    if !is_rateable(game.kind, RATED_RULESET) {
        anyhow::bail!(
            "{}",
            unrateable_reason(game.kind, RATED_RULESET).unwrap_or_else(|| "not rateable".into())
        );
    }
    for side in sides(period, std::slice::from_ref(game)) {
        db.stage_rated_game(&side)?;
    }
    Ok(())
}

/// One period's update: one per competitor, from the whole period, measured
/// against the state as the period opens so the order games were staged in
/// cannot change the answer.
pub(crate) fn rate(opening: &PeriodOpening) -> Result<Vec<LedgerRow>> {
    let opening_state = |who: &str| {
        opening
            .anchors
            .get(who)
            .or_else(|| opening.ratings.get(who))
            .map(|&(r, rd, vol)| Rating::new(r, rd, vol))
            .unwrap_or_default()
    };
    // One pool per ruleset: a row for another variant must not leak into it.
    let mut by_competitor: BTreeMap<&str, Vec<&RatedGame>> = BTreeMap::new();
    for game in opening.games.iter().filter(|g| g.ruleset == RATED_RULESET) {
        by_competitor
            .entry(game.competitor.as_str())
            .or_default()
            .push(game);
    }
    let triple = |r: Rating| (r.rating, r.deviation, r.volatility);
    let mut ledger = Vec::new();
    for (competitor, games) in by_competitor {
        let before = opening_state(competitor);
        let played: Vec<Game> = games
            .iter()
            .map(|game| Game {
                opponent: opening_state(&game.opponent),
                score: game.score,
            })
            .collect();
        // An anchor's own rating never moves; its opponents still feel the game.
        let after = if opening.anchors.contains_key(competitor) {
            before
        } else {
            crate::glicko::update(before, &played, GlickoConfig::default())
        };
        ledger.extend(games.iter().map(|game| LedgerRow {
            period: opening.period,
            competitor: competitor.to_string(),
            opponent: game.opponent.clone(),
            score: game.score,
            before: triple(before),
            after: triple(after),
        }));
    }
    Ok(ledger)
}

/// Apply one staged period, in one transaction.
pub fn apply_period(db: &rbc_db::Db, period: i64) -> Result<Vec<LedgerRow>> {
    db.apply_rating_period(period, rate)
}

/// Rate `games` as a new period of their own, staged and applied in one
/// transaction. A tournament closes one per round, and a stand-alone game is
/// one by itself. Games that are not rateable are left out.
pub fn close_period(db: &rbc_db::Db, games: &[RatingGame]) -> Result<Vec<LedgerRow>> {
    db.close_rating_period(|period| sides(period, games), rate)
}

/// Rebuild the cache and the ledger from the staged history, in one
/// transaction.
///
/// If the cache and a replay ever disagree, the replay is right: the staging
/// rows are the record, `ratings` is only a cache over them.
pub fn rebuild(db: &rbc_db::Db) -> Result<Vec<CurrentRating>> {
    db.rebuild_ratings(rate)
}

// --- the leaderboard and its metrics ---------------------------------------

/// One row of the leaderboard: a rating plus what it took to get it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LeaderboardRow {
    pub competitor: String,
    pub rating: f64,
    pub deviation: f64,
    pub volatility: f64,
    /// `rating - 2*RD`, the rank a leaderboard sorts and shows.
    pub conservative: f64,
    pub games: i64,
    pub period: i64,
    /// The last change from the ledger, if this competitor has one.
    pub last_change: Option<f64>,
}

/// What a model's turns cost and how often it needed correcting.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct ModelMetrics {
    pub model: String,
    pub turns: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub errors: i64,
    pub average_latency_ms: f64,
    pub duration_ms: i64,
    /// Model plies taken from matches, and how many were legal first time.
    pub plies: i64,
    pub clean_plies: i64,
    /// `clean_plies / plies`, or `None` when the model has not played.
    pub legal_rate: Option<f64>,
}

/// The leaderboard, best conservative rank first.
pub fn leaderboard_rows(db: &rbc_db::Db) -> Result<Vec<LeaderboardRow>> {
    let ledger = db.rating_ledger()?;
    let mut last: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for row in &ledger {
        // The ledger is oldest first, so the last write wins.
        last.insert(row.competitor.clone(), (row.before.0, row.after.0));
    }
    Ok(db
        .current_ratings()?
        .into_iter()
        .map(|row| LeaderboardRow {
            conservative: crate::glicko::conservative_rank(crate::glicko::Rating::new(
                row.rating,
                row.deviation,
                row.volatility,
            )),
            competitor: row.competitor.clone(),
            rating: row.rating,
            deviation: row.deviation,
            volatility: row.volatility,
            games: row.games,
            period: row.period,
            last_change: last
                .get(&row.competitor)
                .map(|(before, after)| after - before),
        })
        .collect())
}

/// Usage per model, with the match-side legal rate folded in.
///
/// Turns are counted from the session log; plies and attempts come from the
/// stored matches, which is where a correction is recorded.
pub fn metrics(db: &rbc_db::Db) -> Result<Vec<ModelMetrics>> {
    let mut by_model: BTreeMap<String, ModelMetrics> = BTreeMap::new();
    for row in db.ai_usage_by_model()? {
        by_model.insert(
            row.model.clone(),
            ModelMetrics {
                model: row.model,
                turns: row.turns,
                tokens_in: row.tokens_in,
                tokens_out: row.tokens_out,
                errors: row.errors,
                average_latency_ms: row.average_latency_ms,
                duration_ms: row.duration_ms,
                ..ModelMetrics::default()
            },
        );
    }
    for row in db.ai_match_attempts()? {
        let entry = by_model
            .entry(row.model.clone())
            .or_insert_with(|| ModelMetrics {
                model: row.model.clone(),
                ..ModelMetrics::default()
            });
        entry.plies += row.plies;
        entry.clean_plies += row.clean_plies;
    }
    for entry in by_model.values_mut() {
        entry.legal_rate = (entry.plies > 0).then(|| entry.clean_plies as f64 / entry.plies as f64);
    }
    Ok(by_model.into_values().collect())
}
