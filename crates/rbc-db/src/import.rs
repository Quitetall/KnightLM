//! Importing games: PGN (strict or lenient), archive rows and bulk loads.

use anyhow::{Context, Result};
use knightlm_core::state::START_FEN;
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

use crate::Db;
use crate::catalogs::{GameNames, build_catalogs, refresh_catalogs};
use crate::explorer::adjust_opening_index;
use crate::positions::{complete_fen, index_positions, normalize_variant};
use crate::refusal::{Refusal, invalid};
use crate::tree::{check_variation_depth, mainline_nodes, validate_tree, variant_start};

const STANDARD_TAGS: &[&str] = &[
    "Event",
    "Site",
    "Date",
    "Round",
    "White",
    "Black",
    "Result",
    "WhiteElo",
    "BlackElo",
    "TimeControl",
    "FEN",
    "SetUp",
];

/// Games [`Db::import_pgn_batched`] stores in one transaction.
const IMPORT_BATCH: usize = 500;

/// Skipped games [`Db::import_pgn_batched`] says why of.
const REASONS_KEPT: usize = 5;

#[derive(Debug, Clone, Default)]
pub struct ArchiveGame {
    pub event: Option<String>,
    pub site: Option<String>,
    pub date: Option<String>,
    pub round: Option<String>,
    pub white: String,
    pub white_elo: Option<i32>,
    pub black: String,
    pub black_elo: Option<i32>,
    pub result: String,
    pub fen: String,
    pub moves: String,
    pub time_control: Option<String>,
    pub variant: Option<String>,
}

impl Db {
    /// Import one or more PGN games. Every game is validated by the canonical
    /// reader (illegal moves are refused) before any is written, and they are
    /// stored together, so one illegal game leaves the database as it was.
    pub fn import_pgn(&self, pgn: &str, collection: Option<i64>) -> Result<Vec<i64>> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes()).map_err(invalid)?;
        if games.is_empty() {
            anyhow::bail!(Refusal::Invalid("no games in PGN".into()));
        }
        let prepared = games
            .into_iter()
            .map(|game| prepare_import(game).map_err(invalid))
            .collect::<Result<Vec<_>>>()?;
        self.write(|tx| {
            let ids = prepared
                .iter()
                .map(|game| store_import(tx, game, collection, true))
                .collect::<Result<Vec<_>>>()?;
            refresh_catalogs(tx, prepared.iter().map(PreparedImport::names))?;
            Ok(ids)
        })
    }

    /// Import every game of `pgn` that can be stored, [`IMPORT_BATCH`] at a
    /// time. A game that cannot be replayed is skipped. Returns the new ids,
    /// how many games were skipped and why the first [`REASONS_KEPT`] were,
    /// each named by its number in the text and its players. Text that cannot
    /// be read as PGN counts as one skipped game and ends the import. A PGN
    /// with no game that can be stored is refused, with the first reason.
    ///
    /// Each batch is a transaction of its own, so the writer is free between
    /// batches and only one batch is held in memory; a failed write leaves the
    /// batches before it stored.
    pub fn import_pgn_batched(&self, pgn: &str) -> Result<(Vec<i64>, usize, Vec<String>)> {
        let mut games = knightlm_notation::pgn::read_games(pgn.as_bytes())
            .enumerate()
            .peekable();
        let (mut ids, mut skipped, mut reasons) = (Vec::new(), 0, Vec::new());
        let mut cut = false;
        while !cut && games.peek().is_some() {
            let mut batch = Vec::new();
            while batch.len() < IMPORT_BATCH
                && let Some((index, game)) = games.next()
            {
                // Text the reader cannot follow (a truncated download) ends
                // the import there: the reader cannot resume past it.
                let game = match game {
                    Ok(game) => game,
                    Err(error) => {
                        skipped += 1;
                        if reasons.len() < REASONS_KEPT {
                            reasons.push(format!("game {}: {error}", index + 1));
                        }
                        cut = true;
                        break;
                    }
                };
                let who = |tag: &str| game.tags.get(tag).map_or("?", String::as_str).to_owned();
                let name = format!("game {} ({} - {})", index + 1, who("White"), who("Black"));
                match prepare_import(game) {
                    Ok(prepared) => batch.push(prepared),
                    Err(error) => {
                        skipped += 1;
                        if reasons.len() < REASONS_KEPT {
                            reasons.push(format!("{name}: {error:#}"));
                        }
                    }
                }
            }
            if batch.is_empty() {
                continue;
            }
            ids.extend(self.write(|tx| {
                let ids = batch
                    .iter()
                    .map(|game| store_import(tx, game, None, true))
                    .collect::<Result<Vec<_>>>()?;
                refresh_catalogs(tx, batch.iter().map(PreparedImport::names))?;
                anyhow::Ok(ids)
            })?);
        }
        if ids.is_empty() {
            let reason = reasons.first().map_or("no games in PGN", String::as_str);
            anyhow::bail!(Refusal::Invalid(reason.to_owned()));
        }
        Ok((ids, skipped, reasons))
    }

    /// Import as many games as possible, skipping the ones that cannot be
    /// replayed. A failed write is not such a game: it stores nothing and is an
    /// error.
    pub fn import_pgn_lenient(
        &self,
        pgn: &str,
        collection: Option<i64>,
    ) -> Result<(Vec<i64>, usize)> {
        self.import_lenient(pgn, collection, true, true)
    }

    /// [`Self::import_pgn_lenient`] as one step of a bulk load: the per-ply
    /// position index is optional, and the catalogs wait for the load's end.
    pub fn import_pgn_lenient_opts(
        &self,
        pgn: &str,
        collection: Option<i64>,
        index_positions: bool,
    ) -> Result<(Vec<i64>, usize)> {
        self.import_lenient(pgn, collection, index_positions, false)
    }

    fn import_lenient(
        &self,
        pgn: &str,
        collection: Option<i64>,
        index_positions: bool,
        catalogs: bool,
    ) -> Result<(Vec<i64>, usize)> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes()).map_err(invalid)?;
        let offered = games.len();
        let prepared: Vec<PreparedImport> = games
            .into_iter()
            .filter_map(|game| prepare_import(game).ok())
            .collect();
        let mut ids = Vec::new();
        let mut conn = self.conn();
        let mut tx = conn.savepoint()?;
        for game in &prepared {
            let one = tx.savepoint()?;
            match store_import(&one, game, collection, index_positions) {
                Ok(id) => {
                    one.commit()?;
                    ids.push(id);
                }
                Err(e) if e.is::<rusqlite::Error>() => return Err(e),
                Err(_) => {}
            }
        }
        if catalogs {
            refresh_catalogs(&tx, prepared.iter().map(PreparedImport::names))?;
        }
        tx.commit()?;
        let skipped = offered - ids.len();
        Ok((ids, skipped))
    }

    /// Insert a game from an archive export (Parquet) as one step of a bulk
    /// load. Stores SAN moves; the per-ply position index is optional because
    /// archive imports are usually browse-only.
    pub fn insert_archive_game(
        &self,
        game: &ArchiveGame,
        index_positions_wanted: bool,
    ) -> Result<i64> {
        let prepared = prepare_archive(game, index_positions_wanted)?;
        let mut conn = self.conn();
        let tx = conn.savepoint()?;
        let id = store_import(&tx, &prepared, None, index_positions_wanted)?;
        tx.commit()?;
        Ok(id)
    }

    /// Open a transaction around many imports (bulk loading). It takes the
    /// write lock first, waiting for another writer, as every transaction does
    /// (see `Db::open_file`).
    ///
    /// The catalogs are emptied with the first batch, so a load that never
    /// reaches [`Self::finish_bulk`] has them rebuilt by the next read.
    pub fn begin_bulk(&self) -> Result<()> {
        self.conn().execute_batch(
            "BEGIN IMMEDIATE;
             DELETE FROM player_stats;
             DELETE FROM event_stats;",
        )?;
        Ok(())
    }

    pub fn commit_bulk(&self) -> Result<()> {
        self.conn().execute_batch("COMMIT")?;
        Ok(())
    }

    /// After the last batch: rebuild the catalogs and refresh the query
    /// planner's statistics.
    pub fn finish_bulk(&self) -> Result<()> {
        self.write(|tx| {
            build_catalogs(tx)?;
            tx.execute_batch("ANALYZE")?;
            Ok(())
        })
    }
}

/// A game checked and turned into the values one `games` row needs. Nothing is
/// written yet, so a strict import can check every game first.
struct PreparedImport {
    /// The main line as UCI, when it can be replayed.
    ucis: Option<Vec<String>>,
    variant: String,
    event: Option<String>,
    site: Option<String>,
    date: Option<String>,
    round: Option<String>,
    white: String,
    white_elo: Option<i32>,
    black: String,
    black_elo: Option<i32>,
    result: String,
    initial_fen: String,
    moves: String,
    movetext_json: Option<String>,
    ply_count: i64,
    time_control: Option<String>,
    other_json: Option<String>,
}

impl PreparedImport {
    fn names(&self) -> GameNames {
        GameNames {
            white: self.white.clone(),
            black: self.black.clone(),
            event: self.event.clone(),
        }
    }
}

fn prepare_import(game: knightlm_notation::pgn::PgnGame) -> Result<PreparedImport> {
    check_variation_depth(&game.movetext)?;
    let tags = &game.tags;
    let variant = normalize_variant(tags.get("Variant").map(String::as_str));
    let replayable = matches!(
        variant.as_str(),
        "standard"
            | "chess960"
            | "atomic"
            | "antichess"
            | "kingofthehill"
            | "3check"
            | "crazyhouse"
            | "racingkings"
            | "horde"
    );
    let record = if replayable {
        Some(
            knightlm_notation::reader::to_game_record(&game, "import", "pending")
                .context("invalid game")?,
        )
    } else {
        None
    };
    let tag = |k: &str| tags.get(k).cloned();
    let elo = |k: &str| tags.get(k).and_then(|v| v.trim().parse::<i32>().ok());
    let san: Vec<String> = game.movetext.iter().map(|n| n.san.clone()).collect();
    let initial_fen = record
        .as_ref()
        .map(|r| r.initial_fen.clone())
        .unwrap_or_else(|| {
            tags.get("FEN")
                .map_or_else(|| START_FEN.to_owned(), |fen| complete_fen(fen))
        });
    let result = game.result.clone().unwrap_or_else(|| "*".into());
    let other: BTreeMap<String, String> = tags
        .iter()
        .filter(|(k, _)| !STANDARD_TAGS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let other_json = if other.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&other)?)
    };
    Ok(PreparedImport {
        event: tag("Event"),
        site: tag("Site"),
        date: tag("Date"),
        round: tag("Round"),
        white: tag("White").unwrap_or_else(|| "?".into()),
        white_elo: elo("WhiteElo"),
        black: tag("Black").unwrap_or_else(|| "?".into()),
        black_elo: elo("BlackElo"),
        result,
        initial_fen,
        moves: san.join(" "),
        movetext_json: Some(serde_json::to_string(&game.movetext)?),
        ply_count: san.len() as i64,
        time_control: tag("TimeControl"),
        other_json,
        ucis: record.map(|r| r.moves),
        variant,
    })
}

/// An archive row as it is: its moves are replayed only when they are wanted
/// for the position index.
fn prepare_archive(game: &ArchiveGame, replay: bool) -> Result<PreparedImport> {
    let variant = normalize_variant(game.variant.as_deref());
    let ucis = if replay {
        let (start, mode) = variant_start(&game.fen, Some(&variant))?;
        Some(validate_tree(&mut mainline_nodes(&game.moves), &start, mode, true)?.1)
    } else {
        None
    };
    Ok(PreparedImport {
        ucis,
        variant,
        event: game.event.clone(),
        site: game.site.clone(),
        date: game.date.clone(),
        round: game.round.clone(),
        white: game.white.clone(),
        white_elo: game.white_elo,
        black: game.black.clone(),
        black_elo: game.black_elo,
        result: game.result.clone(),
        initial_fen: game.fen.clone(),
        moves: game.moves.clone(),
        movetext_json: None,
        ply_count: game.moves.split_whitespace().count() as i64,
        time_control: game.time_control.clone(),
        other_json: None,
    })
}

fn store_import(
    conn: &Connection,
    p: &PreparedImport,
    collection: Option<i64>,
    index_positions_wanted: bool,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO games
         (event, site, date, round, white, white_elo, black, black_elo,
          result, fen, moves, movetext, ply_count, time_control, other, variant)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            p.event,
            p.site,
            p.date,
            p.round,
            p.white,
            p.white_elo,
            p.black,
            p.black_elo,
            p.result,
            p.initial_fen,
            p.moves,
            p.movetext_json,
            p.ply_count,
            p.time_control,
            p.other_json,
            (p.variant != "standard").then_some(&p.variant),
        ],
    )
    .context("insert game")?;
    let id = conn.last_insert_rowid();
    if let Some(ucis) = p.ucis.as_ref().filter(|_| index_positions_wanted) {
        index_positions(conn, id, &p.initial_fen, ucis, &p.variant)?;
        adjust_opening_index(conn, id, 1)?;
    }
    if let Some(cid) = collection {
        conn.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id) VALUES (?1, ?2)",
            params![cid, id],
        )?;
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn game(white: &str, moves: &str) -> String {
        format!("[White \"{white}\"]\n[Black \"B\"]\n[Result \"*\"]\n\n{moves} *\n\n")
    }

    #[test]
    fn a_batched_import_skips_the_games_it_cannot_replay_and_says_why() {
        let db = Db::open_memory().unwrap();
        let mut pgn = String::new();
        for n in 0..IMPORT_BATCH + 10 {
            pgn.push_str(&game(&format!("P{n}"), "1. e4 e5"));
            if n % 80 == 50 {
                pgn.push_str(&game(&format!("Bad{n}"), "1. e5"));
            }
        }
        let (ids, skipped, reasons) = db.import_pgn_batched(&pgn).unwrap();
        assert_eq!(ids.len(), IMPORT_BATCH + 10);
        assert_eq!(skipped, 6);
        assert_eq!(reasons.len(), REASONS_KEPT);
        assert!(
            reasons[0].starts_with("game 52 (Bad50 - B): "),
            "{reasons:?}"
        );
        assert_eq!(db.count().unwrap(), (IMPORT_BATCH + 10) as i64);
        // Every batch's players reach the catalog.
        let players: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM player_stats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(players, (IMPORT_BATCH + 10 + 1) as i64);
    }

    #[test]
    fn a_batched_import_cut_off_mid_game_keeps_the_games_before_the_cut() {
        let db = Db::open_memory().unwrap();
        let mut pgn = String::new();
        for n in 0..IMPORT_BATCH + 3 {
            pgn.push_str(&game(&format!("P{n}"), "1. e4 e5"));
        }
        // A truncated download: the last game ends inside a comment.
        pgn.push_str("[White \"Cut\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 {the download st");
        let (ids, skipped, reasons) = db.import_pgn_batched(&pgn).unwrap();
        assert_eq!(ids.len(), IMPORT_BATCH + 3);
        assert_eq!(skipped, 1);
        assert!(
            reasons[0].starts_with(&format!("game {}: ", IMPORT_BATCH + 4)),
            "{reasons:?}"
        );
        assert_eq!(db.count().unwrap(), (IMPORT_BATCH + 3) as i64);
        // Unreadable text before any game is stored is still refused.
        let error = db.import_pgn_batched("1. e4 {cut").unwrap_err();
        assert!(error.downcast_ref::<Refusal>().is_some(), "{error:#}");
    }

    #[test]
    fn a_batched_import_with_nothing_to_store_is_refused_with_the_first_reason() {
        let db = Db::open_memory().unwrap();
        let error = db.import_pgn_batched(&game("Only", "1. e5")).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<Refusal>(),
            Some(Refusal::Invalid(reason)) if reason.starts_with("game 1 (Only - B): ")
        ));
        let error = db.import_pgn_batched("").unwrap_err();
        assert!(error.downcast_ref::<Refusal>().is_some(), "{error:#}");
        assert_eq!(db.count().unwrap(), 0);
    }
}
