//! RustyBrickChess — browser/server binary.
//!
//! Runs the local server. `rusty-brick-chess --open` also opens the app in the
//! default browser (and reuses an instance that is already running), which is
//! what the desktop launcher uses.

const HELP: &str = "\
RustyBrickChess — chess database, analysis and training.

Usage:
  rusty-brick-chess            serve on RBC_ADDR (default 127.0.0.1:8090)
  rusty-brick-chess mcp        run an MCP server on stdio
  rusty-brick-chess --open     serve, then open the app in the default browser
  rusty-brick-chess --version  print the version
  rusty-brick-chess --help     show this message

  rusty-brick-chess export-parquet --db DB --out FILE.parquet
  rusty-brick-chess import-parquet --file FILE.parquet [--db DB] [--index-positions]
  rusty-brick-chess import-dump --file DUMP.zst --db OUT.db [filters]
                               stream a monthly Lichess dump into a database
                               (--max N, --player NAME, --date-from, --date-to,
                                --min-elo, --max-elo, --result, --time-control,
                                --index-positions)

Environment:
  RBC_DB        SQLite database file (default:
                $XDG_DATA_HOME/rustybrickchess/rusty-brick-chess.db, else
                ~/.local/share/rustybrickchess/rusty-brick-chess.db)
  RBC_DATA      data directory for models and sounds
  RBC_ADDR      bind address (default 127.0.0.1:8090)
  RBC_KNIGHTLM_SERVE_URL  move endpoint of a served KnightLM checkpoint
                (default http://127.0.0.1:8000/v1/move)
  RBC_DEPTH     default analysis depth (default 15)
  STOCKFISH_PATH path to a UCI engine
  MODEL_URL     AI chat endpoint
";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("mcp") => {
            // stdio MCP server: inherits process trust, so no token.
            let path = db_path()?;
            if let Some(parent) = std::path::Path::new(&path).parent() {
                std::fs::create_dir_all(parent)?;
            }
            let db = rbc_db::Db::open(&path)?;
            return rusty_brick_chess::serve_mcp_stdio(&db).await;
        }
        Some("import-dump") => return import_dump(&arguments[1..]),
        Some("export-parquet") => return archive_command(&arguments[1..], true),
        Some("import-parquet") => return archive_command(&arguments[1..], false),
        _ => {}
    }
    let mut open = false;
    for argument in arguments {
        match argument.as_str() {
            "--open" | "open" => open = true,
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--version" | "-V" => {
                println!("{} {}", env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            other => {
                eprintln!("unknown argument: {other}\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }

    let addr = rusty_brick_chess::addr_from_env();

    if open {
        if tokio::net::TcpStream::connect(&addr).await.is_ok() {
            println!("RustyBrickChess is already running on http://{addr}");
            open_browser(&addr);
            return Ok(());
        }
        let wait_addr = addr.clone();
        tokio::spawn(async move {
            for _ in 0..150 {
                if tokio::net::TcpStream::connect(&wait_addr).await.is_ok() {
                    open_browser(&wait_addr);
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            eprintln!("RustyBrickChess: server did not start; open http://{wait_addr} manually");
        });
    }

    rusty_brick_chess::serve_from_env().await
}

/// The database the server would open.
fn db_path() -> anyhow::Result<String> {
    Ok(rusty_brick_chess::db_path_from_env()?.display().to_string())
}

fn open_browser(addr: &str) {
    let url = format!("http://{addr}/");
    println!("opening {url}");
    let result = {
        #[cfg(target_os = "macos")]
        {
            rusty_brick_chess::no_window::NoWindow::no_window(&mut std::process::Command::new(
                "open",
            ))
            .arg(&url)
            .spawn()
        }
        #[cfg(target_os = "windows")]
        {
            rusty_brick_chess::no_window::NoWindow::no_window(&mut std::process::Command::new(
                "cmd",
            ))
            .args(["/C", "start", "", &url])
            .spawn()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            rusty_brick_chess::no_window::NoWindow::no_window(&mut std::process::Command::new(
                "xdg-open",
            ))
            .arg(&url)
            .spawn()
        }
    };
    if let Err(error) = result {
        eprintln!("could not open a browser ({error}); visit {url}");
    }
}

fn import_dump(arguments: &[String]) -> anyhow::Result<()> {
    use rusty_brick_chess::importer::{DumpFilters, DumpOptions, import_dump as run};
    let (mut file, mut db, mut max_games, mut batch) = (None, None, None, None);
    let mut index_positions = false;
    let mut filters = DumpFilters::default();
    let mut index = 0;
    while index < arguments.len() {
        let flag = arguments[index].as_str();
        let value = |index: &mut usize| -> anyhow::Result<String> {
            *index += 1;
            arguments
                .get(*index)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing value for {flag}"))
        };
        match flag {
            "--file" => file = Some(value(&mut index)?),
            "--db" => db = Some(value(&mut index)?),
            "--max" => max_games = Some(value(&mut index)?.parse()?),
            "--batch" => batch = Some(value(&mut index)?.parse()?),
            "--index-positions" => index_positions = true,
            "--player" => filters.player = Some(value(&mut index)?),
            "--date-from" => filters.date_from = Some(value(&mut index)?),
            "--date-to" => filters.date_to = Some(value(&mut index)?),
            "--min-elo" => filters.min_elo = Some(value(&mut index)?.parse()?),
            "--max-elo" => filters.max_elo = Some(value(&mut index)?.parse()?),
            "--result" => filters.result = Some(value(&mut index)?),
            "--time-control" => filters.time_control = Some(value(&mut index)?),
            other => anyhow::bail!("unknown import-dump option: {other}"),
        }
        index += 1;
    }
    let mut options = DumpOptions::new(
        file.ok_or_else(|| anyhow::anyhow!("--file is required"))?,
        db.ok_or_else(|| anyhow::anyhow!("--db is required"))?,
    );
    options.index_positions = index_positions;
    if let Some(games) = max_games {
        options.max_games = games;
    }
    if let Some(games) = batch {
        options.batch = games;
    }
    run(&options, &filters)
}

fn archive_command(arguments: &[String], export: bool) -> anyhow::Result<()> {
    use rusty_brick_chess::archive;
    let mut db: Option<String> = None;
    let mut file: Option<String> = None;
    let mut index = false;
    let mut position = 0;
    while position < arguments.len() {
        match arguments[position].as_str() {
            "--db" => {
                position += 1;
                db = Some(
                    arguments
                        .get(position)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("missing value for --db"))?,
                );
            }
            "--out" | "--file" => {
                position += 1;
                file = Some(
                    arguments
                        .get(position)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("missing value for --out/--file"))?,
                );
            }
            "--index-positions" => index = true,
            other => anyhow::bail!("unknown option: {other}"),
        }
        position += 1;
    }
    let file = file.ok_or_else(|| anyhow::anyhow!("--out/--file is required"))?;
    // Only a missing --db needs the per-user folder, which may not exist.
    let db = match db {
        Some(db) => db,
        None => db_path()?,
    };
    if export {
        let count = archive::export(&db, std::path::Path::new(&file))?;
        println!("exported {count} games to {file} (from {db})");
    } else {
        let count = archive::import(&db, std::path::Path::new(&file), index)?;
        println!("imported {count} games from {file} into {db}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::HELP;

    /// A command copied from the help must run: every usage line names this binary.
    #[test]
    fn the_help_uses_the_command_name() {
        let usage = HELP
            .split("Usage:")
            .nth(1)
            .and_then(|rest| rest.split("Environment:").next())
            .expect("usage section");
        // Commands sit two spaces in; their descriptions run on deeper.
        let commands: Vec<&str> = usage
            .lines()
            .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
            .map(str::trim_start)
            .collect();
        assert!(commands.len() >= 8, "{commands:?}");
        for line in commands {
            assert!(
                line.starts_with(concat!(env!("CARGO_BIN_NAME"), " ")),
                "{line}"
            );
        }
    }

    /// RBC_DB names a file, so the help gives the default file, not its folder.
    #[test]
    fn the_help_names_the_default_database_file() {
        let default = rusty_brick_chess::default_db_path().unwrap();
        let file = default.file_name().and_then(|name| name.to_str()).unwrap();
        let folder = default
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .unwrap();
        assert!(HELP.contains(&format!("{folder}/{file}")), "{HELP}");
    }
}
