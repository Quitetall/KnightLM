//! Parquet archive export/import.
//!
//! Large collections should not stay in the SQLite store with a per-ply
//! position index. `export-parquet` writes every game to a portable columnar
//! file; `import-parquet` loads it back without building the index unless it is
//! explicitly requested, so archives stay cheap to move and to browse.

use anyhow::{Context, Result, ensure};
use arrow_array::{Array, ArrayRef, Int32Array, Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use rbc_db::{ArchiveGame, Db, GameQuery};
use std::path::Path;
use std::sync::Arc;

const PAGE: u32 = 500;

/// Rows committed at a time by `import`, as `import-dump` does.
const BATCH: usize = 2000;

fn schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("event", DataType::Utf8, true),
        Field::new("site", DataType::Utf8, true),
        Field::new("date", DataType::Utf8, true),
        Field::new("round", DataType::Utf8, true),
        Field::new("white", DataType::Utf8, false),
        Field::new("white_elo", DataType::Int32, true),
        Field::new("black", DataType::Utf8, false),
        Field::new("black_elo", DataType::Int32, true),
        Field::new("result", DataType::Utf8, false),
        Field::new("fen", DataType::Utf8, false),
        Field::new("moves", DataType::Utf8, false),
        Field::new("time_control", DataType::Utf8, true),
        Field::new("variant", DataType::Utf8, true),
    ]))
}

fn opt_strings(values: Vec<Option<String>>) -> ArrayRef {
    Arc::new(StringArray::from_iter(
        values.iter().map(|value| value.as_deref()),
    ))
}

pub fn export(db_path: &str, out: &Path) -> Result<usize> {
    let db = Db::open(db_path).context("open database")?;
    let schema = schema();
    let file = std::fs::File::create(out).with_context(|| format!("create {}", out.display()))?;
    let mut writer = ArrowWriter::try_new(file, schema.clone(), None)?;
    let mut offset = 0u32;
    let mut total = 0usize;
    loop {
        let page = db.query(&GameQuery {
            limit: Some(PAGE),
            offset: Some(offset),
            sort: Some("oldest".into()),
            ..GameQuery::default()
        })?;
        if page.games.is_empty() {
            break;
        }
        let games = &page.games;
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(Int64Array::from(
                    games.iter().map(|g| g.id).collect::<Vec<_>>(),
                )),
                opt_strings(games.iter().map(|g| g.event.clone()).collect()),
                opt_strings(games.iter().map(|g| g.site.clone()).collect()),
                opt_strings(games.iter().map(|g| g.date.clone()).collect()),
                opt_strings(games.iter().map(|g| g.round.clone()).collect()),
                Arc::new(StringArray::from_iter_values(
                    games.iter().map(|g| g.white.as_str()),
                )),
                Arc::new(Int32Array::from(
                    games.iter().map(|g| g.white_elo).collect::<Vec<_>>(),
                )),
                Arc::new(StringArray::from_iter_values(
                    games.iter().map(|g| g.black.as_str()),
                )),
                Arc::new(Int32Array::from(
                    games.iter().map(|g| g.black_elo).collect::<Vec<_>>(),
                )),
                Arc::new(StringArray::from_iter_values(
                    games.iter().map(|g| g.result.as_str()),
                )),
                Arc::new(StringArray::from_iter_values(
                    games.iter().map(|g| g.fen.as_str()),
                )),
                Arc::new(StringArray::from_iter_values(
                    games.iter().map(|g| g.moves.as_str()),
                )),
                opt_strings(games.iter().map(|g| g.time_control.clone()).collect()),
                opt_strings(games.iter().map(|g| g.variant.clone()).collect()),
            ],
        )?;
        writer.write(&batch)?;
        total += games.len();
        offset += games.len() as u32;
    }
    writer.close()?;
    Ok(total)
}

/// One column of a batch, or `None` when the file does not have it.
fn column<'a, A: Array + 'static>(batch: &'a RecordBatch, name: &str) -> Result<Option<&'a A>> {
    let Some(column) = batch.column_by_name(name) else {
        return Ok(None);
    };
    let typed = column.as_any().downcast_ref::<A>().with_context(|| {
        format!(
            "column `{name}` has type {}, which export-parquet does not write",
            column.data_type()
        )
    })?;
    Ok(Some(typed))
}

fn required<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a StringArray> {
    let column = column::<StringArray>(batch, name)?
        .with_context(|| format!("the file has no `{name}` column"))?;
    ensure!(column.null_count() == 0, "column `{name}` has empty cells");
    Ok(column)
}

fn text(column: Option<&StringArray>, row: usize) -> Option<String> {
    column
        .filter(|column| column.is_valid(row))
        .map(|column| column.value(row).to_owned())
}

fn number(column: Option<&Int32Array>, row: usize) -> Option<i32> {
    column
        .filter(|column| column.is_valid(row))
        .map(|column| column.value(row))
}

pub fn import(db_path: &str, file: &Path, index_positions: bool) -> Result<usize> {
    let db = Db::open(db_path).context("open database")?;
    let input = std::fs::File::open(file).with_context(|| format!("open {}", file.display()))?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(input)?;
    let reader = builder.build()?;
    let mut imported = 0usize;
    db.begin_bulk()?;
    for batch in reader {
        let batch = batch?;
        let event = column(&batch, "event")?;
        let site = column(&batch, "site")?;
        let date = column(&batch, "date")?;
        let round = column(&batch, "round")?;
        let white = required(&batch, "white")?;
        let white_elo = column(&batch, "white_elo")?;
        let black = required(&batch, "black")?;
        let black_elo = column(&batch, "black_elo")?;
        let result = required(&batch, "result")?;
        let fen = required(&batch, "fen")?;
        let moves = required(&batch, "moves")?;
        let time_control = column(&batch, "time_control")?;
        let variant = column(&batch, "variant")?;
        for row in 0..batch.num_rows() {
            let game = ArchiveGame {
                event: text(event, row),
                site: text(site, row),
                date: text(date, row),
                round: text(round, row),
                white: white.value(row).to_owned(),
                white_elo: number(white_elo, row),
                black: black.value(row).to_owned(),
                black_elo: number(black_elo, row),
                result: result.value(row).to_owned(),
                fen: fen.value(row).to_owned(),
                moves: moves.value(row).to_owned(),
                time_control: text(time_control, row),
                variant: text(variant, row),
            };
            db.insert_archive_game(&game, index_positions)?;
            imported += 1;
            // The app may have this file open: it waits for the writer, so
            // one long transaction would refuse its every write until the end.
            if imported.is_multiple_of(BATCH) {
                db.commit_bulk()?;
                db.begin_bulk()?;
            }
        }
    }
    db.commit_bulk()?;
    db.build_catalogs()?;
    if index_positions {
        db.build_opening_index()?;
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parquet_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let target = dir.path().join("target.db");
        let file = dir.path().join("games.parquet");

        let db = Db::open(&source.display().to_string()).unwrap();
        db.import_pgn(
            "[Event \"A\"]\n[White \"W1\"]\n[Black \"B1\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n\n\
             [Event \"B\"]\n[White \"W2\"]\n[Black \"B2\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1\n",
            None,
        )
        .unwrap();

        let exported = export(&source.display().to_string(), &file).unwrap();
        assert_eq!(exported, 2);
        let imported = import(&target.display().to_string(), &file, false).unwrap();
        assert_eq!(imported, 2);

        let target_db = Db::open(&target.display().to_string()).unwrap();
        let all = target_db.query(&GameQuery::default()).unwrap();
        assert_eq!(all.total, 2);
        assert!(
            all.games
                .iter()
                .any(|g| g.white == "W1" && g.moves.starts_with("e4"))
        );
        assert_eq!(target_db.schema_version().unwrap(), rbc_db::SCHEMA_VERSION);
    }
    /// Why a file with these columns is refused; nothing of it is stored.
    fn import_error(fields: &[(&str, ArrayRef)]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("games.parquet");
        let batch = RecordBatch::try_from_iter(fields.iter().cloned()).unwrap();
        let mut writer =
            ArrowWriter::try_new(std::fs::File::create(&file).unwrap(), batch.schema(), None)
                .unwrap();
        writer.write(&batch).unwrap();
        writer.close().unwrap();
        let target = dir.path().join("target.db").display().to_string();
        let error = import(&target, &file, false).unwrap_err();
        let games = Db::open(&target).unwrap().query(&GameQuery::default());
        assert_eq!(games.unwrap().total, 0);
        format!("{error:#}")
    }

    /// The import commits as it goes, so a running app is held up for one
    /// batch, not the whole file: rows before a refused one are kept.
    #[test]
    fn an_import_cut_short_keeps_the_batches_it_committed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("games.parquet");
        let rows = BATCH + 1000;
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let column = |value: &str| Arc::new(StringArray::from(vec![value; rows])) as ArrayRef;
        // The last row has no White: the reader's last record batch is refused.
        let mut white = vec![Some("W"); rows];
        white[rows - 1] = None;
        let batch = RecordBatch::try_from_iter([
            ("white", Arc::new(StringArray::from(white)) as ArrayRef),
            ("black", column("B")),
            ("result", column("1-0")),
            ("fen", column(start)),
            ("moves", column("e4")),
        ])
        .unwrap();
        let mut writer =
            ArrowWriter::try_new(std::fs::File::create(&file).unwrap(), batch.schema(), None)
                .unwrap();
        writer.write(&batch).unwrap();
        writer.close().unwrap();
        let target = dir.path().join("target.db").display().to_string();
        let error = import(&target, &file, false).unwrap_err();
        assert!(format!("{error:#}").contains("empty cells"), "{error:#}");
        let games = Db::open(&target).unwrap().query(&GameQuery::default());
        assert_eq!(games.unwrap().total, BATCH as i64);
    }

    #[test]
    fn a_file_that_is_not_an_archive_is_refused_by_column() {
        let text = |value: &str| Arc::new(StringArray::from(vec![value])) as ArrayRef;
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let mut fields = vec![
            ("white", text("W")),
            ("black", text("B")),
            ("result", text("1-0")),
            ("moves", text("e4")),
        ];
        let error = import_error(&fields);
        assert!(error.contains("no `fen` column"), "{error}");
        fields.push(("fen", text(start)));
        fields[0].1 = Arc::new(arrow_array::LargeStringArray::from(vec!["W"]));
        let error = import_error(&fields);
        assert!(error.contains("column `white` has type"), "{error}");
        fields[0].1 = Arc::new(StringArray::from(vec![None::<&str>]));
        let error = import_error(&fields);
        assert!(error.contains("column `white` has empty cells"), "{error}");
    }
}
