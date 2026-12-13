//! Streaming importer for the monthly Lichess PGN dumps.
//!
//! The dumps are tens of gigabytes compressed and contain tens of millions of
//! games, so the importer never loads the file: it decompresses a chunk at a
//! time, splits on game boundaries, filters on the tag pairs and imports only
//! the games that match.

use anyhow::{Context, Result, bail};
use rbc_db::Db;
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The blank line before the next game's first tag.
const GAME_SEPARATOR: &[u8] = b"\n\n[Event ";
/// Far above any real game. A longer one is skipped, so input without
/// separators cannot fill memory.
const MAX_GAME_BYTES: usize = 4 << 20;

#[derive(Debug, Default, Clone)]
pub struct DumpFilters {
    /// Match White or Black (case-insensitive) exactly.
    pub player: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub min_elo: Option<i32>,
    pub max_elo: Option<i32>,
    pub result: Option<String>,
    pub time_control: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DumpOptions {
    pub file: PathBuf,
    pub db: PathBuf,
    /// Stop after importing this many games (0 = no limit).
    pub max_games: usize,
    /// Keep the per-ply position index (needed for position search).
    pub index_positions: bool,
    /// Commit every N games.
    pub batch: usize,
}

impl DumpOptions {
    pub fn new(file: impl Into<PathBuf>, db: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            db: db.into(),
            max_games: 0,
            index_positions: false,
            batch: 2000,
        }
    }
}

pub fn import_dump(options: &DumpOptions, filters: &DumpFilters) -> Result<()> {
    if !options.file.exists() {
        bail!("no such file: {}", options.file.display());
    }
    if let Some(parent) = options.db.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let db_path = options.db.display().to_string();
    let db = Db::open(&db_path).context("open import database")?;

    let file = std::fs::File::open(&options.file)
        .with_context(|| format!("open {}", options.file.display()))?;
    let decoder =
        zstd::stream::read::Decoder::new(std::io::BufReader::with_capacity(1 << 20, file))
            .context("zstd decoder")?;
    let mut reader = std::io::BufReader::with_capacity(1 << 20, decoder);

    let mut buffer: Vec<u8> = Vec::with_capacity(1 << 20);
    let mut chunk = vec![0u8; 1 << 20];
    let started = Instant::now();
    let mut last_report = Instant::now();
    let mut seen: u64 = 0;
    let mut matched: u64 = 0;
    let mut imported: u64 = 0;
    let mut skipped: u64 = 0;
    let mut pending = 0usize;
    let mut done = false;
    let mut oversized = false;

    db.begin_bulk()?;
    while !done {
        let read = reader.read(&mut chunk).context("read dump")?;
        if read == 0 {
            done = true;
        } else {
            // Without '\r', a CRLF dump splits on the same separator.
            buffer.extend(chunk[..read].iter().copied().filter(|&byte| byte != b'\r'));
        }

        // Where the next game starts. What is before it is dropped once per
        // chunk: dropping each game as it was read moved the rest of the chunk
        // every time.
        let mut start = 0;
        loop {
            let end = match find(&buffer[start..], GAME_SEPARATOR) {
                Some(index) => start + index,
                None if done && start < buffer.len() => buffer.len(),
                None => break,
            };
            let game = String::from_utf8_lossy(&buffer[start..end]);
            start = (end + 2).min(buffer.len());
            seen += 1;
            if std::mem::take(&mut oversized) {
                skipped += 1;
                continue;
            }
            if !matches(&game, filters) {
                continue;
            }
            matched += 1;
            match db.import_pgn_lenient_opts(&game, None, options.index_positions) {
                Ok((ids, misses)) => {
                    imported += ids.len() as u64;
                    skipped += misses as u64;
                    pending += ids.len();
                }
                // Only an unreadable game may be skipped. After a failed write the
                // rest would fail too, and the run would still report success.
                Err(error) if error.is::<rbc_db::Refusal>() => skipped += 1,
                Err(error) => return Err(error.context("store a game")),
            }
            if options.max_games > 0 && imported as usize >= options.max_games {
                done = true;
                break;
            }
            if pending >= options.batch {
                db.commit_bulk()?;
                db.begin_bulk()?;
                pending = 0;
            }
        }
        buffer.drain(..start);
        if buffer.len() > MAX_GAME_BYTES {
            // Drop what there is of it, but not a separator that was cut in half.
            buffer.drain(..buffer.len() - (GAME_SEPARATOR.len() - 1));
            oversized = true;
        }
        if last_report.elapsed() >= Duration::from_secs(5) {
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            eprintln!(
                "  seen {seen:>10}  imported {imported:>9}  ({:.0} games/s, {:.0} MB/s)",
                imported as f64 / elapsed,
                (seen as f64 * 2600.0) / elapsed / 1_048_576.0,
            );
            last_report = Instant::now();
        }
    }
    db.commit_bulk()?;
    eprintln!("  updating the player and event lists…");
    db.finish_bulk()?;
    if options.index_positions {
        eprintln!("  building opening index…");
        let rows = db.build_opening_index()?;
        eprintln!("  opening index: {rows} continuations");
    }

    let elapsed = started.elapsed();
    let size = std::fs::metadata(&options.db).map(|m| m.len()).unwrap_or(0);
    println!(
        "imported {imported} of {matched} matching games ({seen} scanned, {skipped} skipped) in {:.1} min",
        elapsed.as_secs_f64() / 60.0
    );
    println!(
        "database: {} ({:.1} GB)",
        options.db.display(),
        size as f64 / 1_073_741_824.0
    );
    Ok(())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn matches(game: &str, filters: &DumpFilters) -> bool {
    let header_end = game.find("\n\n1.").unwrap_or(game.len());
    let header = &game[..header_end];
    let tag = |name: &str| -> Option<&str> {
        let needle = format!("[{name} \"");
        let start = header.find(&needle)? + needle.len();
        let rest = &header[start..];
        let end = rest.find('"')?;
        Some(&rest[..end])
    };
    if let Some(player) = filters.player.as_deref().filter(|p| !p.is_empty()) {
        let white = tag("White").unwrap_or_default();
        let black = tag("Black").unwrap_or_default();
        if !white.eq_ignore_ascii_case(player) && !black.eq_ignore_ascii_case(player) {
            return false;
        }
    }
    if let Some(from) = filters.date_from.as_deref().filter(|d| !d.is_empty()) {
        let date = tag("Date").unwrap_or_default().replace('-', ".");
        let from = from.replace('-', ".");
        if date < from {
            return false;
        }
    }
    if let Some(to) = filters.date_to.as_deref().filter(|d| !d.is_empty()) {
        let date = tag("Date").unwrap_or_default().replace('-', ".");
        let to = to.replace('-', ".");
        if date > to {
            return false;
        }
    }
    let elo = |name: &str| tag(name).and_then(|v| v.trim().parse::<i32>().ok());
    if let Some(min) = filters.min_elo {
        let in_range = [elo("WhiteElo"), elo("BlackElo")]
            .iter()
            .flatten()
            .any(|value| *value >= min);
        if !in_range {
            return false;
        }
    }
    if let Some(max) = filters.max_elo {
        let in_range = [elo("WhiteElo"), elo("BlackElo")]
            .iter()
            .flatten()
            .any(|value| *value <= max);
        if !in_range {
            return false;
        }
    }
    if let Some(result) = filters.result.as_deref().filter(|r| !r.is_empty())
        && tag("Result").unwrap_or_default() != result
    {
        return false;
    }
    if let Some(tc) = filters.time_control.as_deref().filter(|t| !t.is_empty())
        && tag("TimeControl").unwrap_or_default() != tc
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbc_db::GameQuery;

    fn sample_pgn() -> String {
        let game = |white: &str, black: &str, date: &str, elo: u32, moves: &str| {
            format!(
                "[Event \"Rated Blitz game\"]\n[Site \"https://lichess.org/x\"]\n[Date \"{date}\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"1-0\"]\n[WhiteElo \"{elo}\"]\n[BlackElo \"{elo}\"]\n[TimeControl \"300+0\"]\n\n{moves}\n\n"
            )
        };
        format!(
            "{}{}{}",
            game(
                "Alpha",
                "Beta",
                "2026.09.01",
                1800,
                "1. e4 e5 2. Nf3 Nc6 1-0"
            ),
            game(
                "Gamma",
                "Alpha",
                "2026.09.02",
                2100,
                "1. d4 d5 2. c4 e6 1-0"
            ),
            game("Delta", "Epsilon", "2026.08.15", 1200, "1. c4 e5 1-0"),
        )
    }

    /// Compress `pgn` as a dump and import it into a new database.
    fn import(
        pgn: &str,
        configure: impl FnOnce(&mut DumpOptions),
        filters: &DumpFilters,
    ) -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let dump = dir.path().join("slice.pgn.zst");
        std::fs::write(&dump, zstd::stream::encode_all(pgn.as_bytes(), 3).unwrap()).unwrap();
        let db_path = dir.path().join("out.db");
        let mut options = DumpOptions::new(&dump, &db_path);
        configure(&mut options);
        import_dump(&options, filters).unwrap();
        let db = Db::open(&db_path.display().to_string()).unwrap();
        (dir, db)
    }

    fn total(db: &Db) -> i64 {
        db.query(&GameQuery::default()).unwrap().total
    }

    #[test]
    fn imports_a_capped_slice() {
        let (_dir, db) = import(
            &sample_pgn(),
            |options| options.max_games = 2,
            &DumpFilters::default(),
        );
        assert_eq!(total(&db), 2);
    }

    #[test]
    fn filters_by_player_and_date() {
        let filters = DumpFilters {
            player: Some("alpha".into()),
            date_from: Some("2026-09-01".into()),
            ..DumpFilters::default()
        };
        let (_dir, db) = import(&sample_pgn(), |_| {}, &filters);
        let all = db.query(&GameQuery::default()).unwrap();
        assert_eq!(all.total, 2);
        assert!(
            all.games
                .iter()
                .all(|g| g.white == "Alpha" || g.black == "Alpha")
        );
    }

    #[test]
    fn a_crlf_dump_is_split_and_filtered_game_by_game() {
        let filters = DumpFilters {
            player: Some("alpha".into()),
            ..DumpFilters::default()
        };
        let crlf = sample_pgn().replace('\n', "\r\n");
        let (_dir, db) = import(&crlf, |_| {}, &filters);
        assert_eq!(total(&db), 2);
    }

    #[test]
    fn a_game_too_long_to_be_real_is_skipped_and_the_rest_still_import() {
        let long = format!(
            "[Event \"Long\"]\n[White \"L\"]\n[Black \"M\"]\n[Result \"1-0\"]\n\n1. e4 {{{}}} e5 1-0\n\n",
            "word ".repeat(MAX_GAME_BYTES / 4)
        );
        let dump = format!("{}{long}{}", sample_pgn(), sample_pgn());
        let (_dir, db) = import(&dump, |_| {}, &DumpFilters::default());
        assert_eq!(total(&db), 6);
    }

    /// Several chunks of games, some split across two reads and one not valid
    /// UTF-8: each is seen once and whole.
    #[test]
    fn games_across_many_chunks_are_each_read_once() {
        let mut dump = Vec::new();
        for i in 0..6000 {
            let white = if i % 100 == 7 { "Alpha" } else { "Other" };
            dump.extend_from_slice(
                format!(
                    "[Event \"Rated\"]\n[White \"{white}\"]\n[Black \"B{i}\"]\n[Result \"1-0\"]\n\n{{{}}} 1. e4 e5 1-0\n\n",
                    "x".repeat(i % 700)
                )
                .as_bytes(),
            );
            if i == 1507 {
                dump.extend_from_slice(b"[Event \"Bad \xff\"]\n[White \"Alpha\"]\n[Black \"Z\"]\n[Result \"0-1\"]\n\n1. d4 0-1\n\n");
            }
        }
        assert!(dump.len() > 2 << 20);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("many.pgn.zst");
        std::fs::write(&file, zstd::stream::encode_all(&dump[..], 3).unwrap()).unwrap();
        let db_path = dir.path().join("out.db");
        let filters = DumpFilters {
            player: Some("alpha".into()),
            ..DumpFilters::default()
        };
        import_dump(&DumpOptions::new(&file, &db_path), &filters).unwrap();
        let db = Db::open(&db_path.display().to_string()).unwrap();
        let games = db
            .query(&GameQuery {
                limit: Some(500),
                ..GameQuery::default()
            })
            .unwrap();
        assert_eq!(games.total, 61);
        let mut blacks: Vec<_> = games.games.iter().map(|g| g.black.clone()).collect();
        blacks.sort();
        blacks.dedup();
        assert_eq!(blacks.len(), 61);
        assert!(blacks.contains(&"Z".to_owned()));
    }

    #[test]
    fn indexing_makes_positions_searchable() {
        let (_dir, db) = import(
            &sample_pgn(),
            |options| options.index_positions = true,
            &DumpFilters::default(),
        );
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        let hits = db.search_position_variant(fen, "standard").unwrap();
        assert!(
            !hits.is_empty(),
            "expected the e4 e5 position to be indexed"
        );
    }
}
