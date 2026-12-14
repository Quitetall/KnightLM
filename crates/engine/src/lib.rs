//! A Stockfish (or any UCI) client.
//!
//! Protocol parsing is delegated to `vampirc-uci`; this crate owns the process,
//! timeouts, and the typed `Analysis` results. `STOCKFISH_PATH` is an
//! operator contract: nothing is downloaded here.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use vampirc_uci::{UciInfoAttribute, UciMessage, parse_one};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub engine: String,
    pub version: String,
    pub depth: u32,
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipv: Option<u16>,
}

/// Operator-provided UCI options. Nothing is downloaded or guessed.
#[derive(Debug, Clone, Default)]
pub struct EngineOptions {
    pub threads: Option<u32>,
    pub hash_mb: Option<u32>,
    pub syzygy_path: Option<String>,
    pub chess960: bool,
    /// `UCI_Variant` value for Fairy-Stockfish et al. (None for standard).
    pub variant: Option<String>,
    /// Arbitrary `setoption` pairs from the engine's own settings
    /// (Skill Level, UCI_Elo, Ponder, ...).
    pub extra: Vec<(String, String)>,
}

impl EngineOptions {
    /// The `setoption` lines these options expand to, in a stable order.
    pub fn commands(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(threads) = self.threads.filter(|t| *t > 0) {
            out.push(format!("setoption name Threads value {threads}"));
        }
        if let Some(hash) = self.hash_mb.filter(|h| *h > 0) {
            out.push(format!("setoption name Hash value {hash}"));
        }
        if let Some(path) = self.syzygy_path.as_deref().filter(|p| !p.trim().is_empty()) {
            out.push(format!("setoption name SyzygyPath value {}", path.trim()));
        }
        if self.chess960 {
            out.push("setoption name UCI_Chess960 value true".to_owned());
        }
        if let Some(variant) = self.variant.as_deref().filter(|v| !v.is_empty()) {
            out.push(format!("setoption name UCI_Variant value {variant}"));
        }
        for (name, value) in &self.extra {
            let name = name.trim();
            let value = value.trim();
            if name.is_empty() || value.is_empty() {
                continue;
            }
            out.push(format!("setoption name {name} value {value}"));
        }
        out
    }
}

pub struct Engine {
    child: Child,
    stdin: std::process::ChildStdin,
    rx: Receiver<String>,
    name: String,
    timeout: Duration,
    /// `go nodes N` instead of `go depth N` (Leela and Maia net engines search by nodes).
    limit_nodes: bool,
    /// A `go` was sent whose `bestmove` has not been read yet.
    searching: bool,
}

/// What the engine has said about one MultiPV line so far.
#[derive(Default)]
struct PvLine {
    depth: u32,
    score_cp: Option<i32>,
    mate: Option<i32>,
    pv: Vec<String>,
    nodes: Option<u64>,
    nps: Option<u64>,
}

impl Engine {
    pub fn spawn(path: &str, timeout_secs: u64) -> Result<Self> {
        Self::spawn_with(path, timeout_secs, EngineOptions::default())
    }

    pub fn spawn_with(path: &str, timeout_secs: u64, options: EngineOptions) -> Result<Self> {
        let mut command = Command::new(path);
        // The desktop app is a windowed program: without this, Windows opens a console window
        // for the engine that stays while it runs.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("spawn {path}"))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let (tx, rx): (Sender<String>, Receiver<String>) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(l) => {
                        if tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut eng = Self {
            child,
            stdin,
            rx,
            name: String::new(),
            timeout: Duration::from_secs(timeout_secs),
            limit_nodes: false,
            searching: false,
        };
        eng.handshake()?;
        for cmd in options.commands() {
            eng.send(&cmd)?;
        }
        eng.wait_ready()?;
        Ok(eng)
    }

    fn send(&mut self, cmd: &str) -> Result<()> {
        one_line(cmd)?;
        self.stdin
            .write_all(cmd.as_bytes())
            .context("write to engine")?;
        self.stdin.write_all(b"\n").context("write newline")?;
        self.stdin.flush().context("flush")?;
        Ok(())
    }

    /// Read the next parsed UCI message, waiting until `deadline`.
    fn recv_until(&mut self, deadline: Instant) -> Result<UciMessage> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if self.searching {
                    let _ = self.send("stop");
                }
                bail!("engine timeout");
            }
            match self.rx.recv_timeout(remaining.min(Duration::from_secs(2))) {
                Ok(line) => {
                    if line.starts_with("bestmove") {
                        self.searching = false;
                        // Terminal positions answer `bestmove (none)`, which the
                        // UCI parser cannot represent; fail fast instead of
                        // waiting for the timeout.
                        if line.contains("(none)") {
                            bail!("no best move");
                        }
                    }
                    return Ok(parse_line(&line));
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => bail!("engine closed its output"),
            }
        }
    }

    fn handshake(&mut self) -> Result<()> {
        self.send("uci")?;
        let deadline = Instant::now() + self.timeout;
        loop {
            match self.recv_until(deadline)? {
                UciMessage::Id { name: Some(n), .. } => self.name = n,
                UciMessage::UciOk => return Ok(()),
                _ => {}
            }
        }
    }

    fn wait_ready(&mut self) -> Result<()> {
        self.send("isready")?;
        let deadline = Instant::now() + self.timeout;
        loop {
            if matches!(self.recv_until(deadline)?, UciMessage::ReadyOk) {
                break;
            }
        }
        Ok(())
    }

    /// End a search that timed out. Its `bestmove` is still to come, and would
    /// otherwise be read as the answer for the next position.
    fn settle(&mut self) -> Result<()> {
        if !self.searching {
            return Ok(());
        }
        let _ = self.send("stop");
        let deadline = Instant::now() + QUIT_GRACE;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(remaining) {
                Ok(line) if line.starts_with("bestmove") => {
                    self.searching = false;
                    return Ok(());
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    bail!("the engine did not stop its last search")
                }
                Err(RecvTimeoutError::Disconnected) => bail!("engine closed its output"),
            }
        }
    }

    /// Clear the transposition table and search history (`ucinewgame`), so the
    /// next fixed-depth search does not depend on earlier queries.
    pub fn new_game(&mut self) -> Result<()> {
        self.settle()?;
        self.send("ucinewgame")?;
        self.wait_ready()
    }

    /// Make the numeric limit passed to `analyse` a node count (`go nodes N`)
    /// rather than a depth. A node limit of 1 asks a policy-head engine (Maia
    /// through lc0) for its raw top move.
    pub fn set_node_limit(&mut self, nodes: bool) {
        self.limit_nodes = nodes;
    }

    fn go_command(&self, limit: u32) -> String {
        if self.limit_nodes {
            format!("go nodes {limit}")
        } else {
            format!("go depth {limit}")
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Search `fen` and return what was said about each line, plus `bestmove`.
    /// A field an info line leaves out keeps its earlier value.
    fn search(
        &mut self,
        fen: &str,
        depth: u32,
        lines: u32,
    ) -> Result<(BTreeMap<u16, PvLine>, String)> {
        self.settle()?;
        self.send(&format!("setoption name MultiPV value {lines}"))?;
        self.send(&format!("position fen {fen}"))?;
        let go = self.go_command(depth);
        self.send(&go)?;
        self.searching = true;
        let mut best: BTreeMap<u16, PvLine> = BTreeMap::new();
        let deadline = Instant::now() + self.timeout;
        loop {
            match self.recv_until(deadline)? {
                UciMessage::Info(attrs) => {
                    let mut index = 1;
                    let mut line_depth = 0;
                    for attr in &attrs {
                        match attr {
                            UciInfoAttribute::MultiPv(k) => index = *k,
                            UciInfoAttribute::Depth(d) => line_depth = u32::from(*d),
                            _ => {}
                        }
                    }
                    let line = best.entry(index).or_default();
                    if line_depth < line.depth {
                        continue;
                    }
                    line.depth = line_depth;
                    for attr in attrs {
                        match attr {
                            UciInfoAttribute::Score { cp, mate, .. } => {
                                line.score_cp = cp;
                                line.mate = mate.map(i32::from);
                            }
                            UciInfoAttribute::Pv(v) => {
                                line.pv = v.iter().map(|m| m.to_string()).collect();
                            }
                            UciInfoAttribute::Nodes(n) => line.nodes = Some(n),
                            UciInfoAttribute::Nps(n) => line.nps = Some(n),
                            _ => {}
                        }
                    }
                }
                UciMessage::BestMove { best_move, .. } => {
                    return Ok((best, best_move.to_string()));
                }
                _ => {}
            }
        }
    }

    fn analysis(
        &self,
        line: PvLine,
        depth: u32,
        best_move: String,
        multipv: Option<u16>,
    ) -> Analysis {
        Analysis {
            engine: self.name.clone(),
            version: self.name.clone(),
            depth: line.depth.max(depth),
            best_move,
            score_cp: line.score_cp,
            mate: line.mate,
            pv: line.pv,
            nodes: line.nodes,
            nps: line.nps,
            multipv,
        }
    }

    pub fn analyse(&mut self, fen: &str, depth: u32) -> Result<Analysis> {
        let (mut lines, best_move) = self.search(fen, depth, 1)?;
        let line = lines.remove(&1).unwrap_or_default();
        Ok(self.analysis(line, depth, best_move, None))
    }

    /// MultiPV analysis: `lines` best lines at `depth`, each as an `Analysis`.
    /// The first line's move is the engine's own `bestmove`, as from
    /// [`Self::analyse`]: a strength-limited engine prints its best line and
    /// plays a weaker move. Every other line's move is its first.
    pub fn analyse_lines(&mut self, fen: &str, depth: u32, lines: u32) -> Result<Vec<Analysis>> {
        let lines = lines.clamp(1, 8);
        let (mut best, bestmove) = self.search(fen, depth, lines)?;
        // An engine that ignores MultiPV can print more lines than were asked for.
        best.retain(|index, _| u32::from(*index) <= lines);
        // An engine that answers `bestmove` without a usable info line (a
        // one-node policy search) still names its first line.
        let first = best.entry(1).or_default();
        if first.pv.is_empty() {
            first.pv = vec![bestmove.clone()];
        }
        Ok(best
            .into_iter()
            .map(|(index, line)| {
                let best_move = if index == 1 {
                    bestmove.clone()
                } else {
                    line.pv.first().cloned().unwrap_or_default()
                };
                self.analysis(line, depth, best_move, Some(index))
            })
            .collect())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.send("quit");
        reap(&mut self.child, QUIT_GRACE);
    }
}

/// Parse one engine line. vampirc-uci 0.11 reads `depth` and `seldepth` as a
/// `u8` and unwraps, so a third-party engine that reports 256 or more panics
/// inside `parse_one`; such a line is skipped like any other unknown line.
fn parse_line(line: &str) -> UciMessage {
    std::panic::catch_unwind(|| parse_one(line))
        .unwrap_or_else(|_| UciMessage::Unknown(line.to_owned(), None))
}

/// How long an engine gets to exit after `quit` (or to end a search after
/// `stop`) before it is given up on.
pub const QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Wait up to `grace` for a child to exit, then kill it. An engine that
/// ignores `quit` (busy, hung, or not an engine at all) would otherwise
/// block whoever drops it forever: a request thread, or server shutdown.
pub fn reap(child: &mut std::process::Child, grace: std::time::Duration) {
    let deadline = std::time::Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A UCI command is one line. Text from a request (a FEN, an option value)
/// that carried a line break would otherwise become a second command of its
/// own (`setoption name Debug Log File value /any/path` writes anywhere), so
/// every command sent to an engine is checked here.
pub fn one_line(cmd: &str) -> Result<()> {
    ensure!(
        !cmd.chars().any(|c| c.is_control()),
        "refused an engine command containing a line break or control character"
    );
    Ok(())
}

#[cfg(test)]
mod one_line_tests {
    use super::one_line;

    #[test]
    fn a_command_with_a_line_break_is_refused() {
        assert!(one_line("position fen 8/8/8/8/8/8/8/K6k w - - 0 1").is_ok());
        assert!(one_line("position fen x\nsetoption name Debug Log File value /tmp/x").is_err());
        assert!(one_line("position fen x\rquit").is_err());
        assert!(one_line("go depth 5\u{0}").is_err());
    }
}

#[cfg(test)]
mod option_tests {
    use super::EngineOptions;

    #[test]
    fn extra_options_are_appended_last() {
        let opts = EngineOptions {
            threads: Some(2),
            extra: vec![
                ("Skill Level".into(), "5".into()),
                ("UCI_Elo".into(), "1600".into()),
                ("empty".into(), "".into()),
            ],
            ..EngineOptions::default()
        };
        assert_eq!(
            opts.commands(),
            vec![
                "setoption name Threads value 2".to_owned(),
                "setoption name Skill Level value 5".to_owned(),
                "setoption name UCI_Elo value 1600".to_owned(),
            ]
        );
    }

    #[test]
    fn options_expand_to_uci_commands() {
        let opts = EngineOptions {
            extra: Vec::new(),
            threads: Some(4),
            hash_mb: Some(512),
            syzygy_path: Some("/data/syzygy".into()),
            chess960: true,
            variant: Some("atomic".into()),
        };
        assert_eq!(
            opts.commands(),
            vec![
                "setoption name Threads value 4".to_owned(),
                "setoption name Hash value 512".to_owned(),
                "setoption name SyzygyPath value /data/syzygy".to_owned(),
                "setoption name UCI_Chess960 value true".to_owned(),
                "setoption name UCI_Variant value atomic".to_owned(),
            ]
        );
        assert!(EngineOptions::default().commands().is_empty());
    }
}

#[cfg(test)]
mod parse_line_tests {
    use super::parse_line;
    use vampirc_uci::{UciInfoAttribute, UciMessage};

    #[test]
    fn a_depth_the_parser_cannot_hold_is_skipped_not_a_panic() {
        assert!(matches!(
            parse_line("info depth 300 seldepth 300 score cp 5 pv e2e4"),
            UciMessage::Unknown(..)
        ));
        assert!(matches!(
            parse_line("info depth 20 seldepth 31 score cp 5 pv e2e4"),
            UciMessage::Info(attrs) if attrs.contains(&UciInfoAttribute::Depth(20))
        ));
    }
}

#[cfg(all(test, unix))]
mod search_tests {
    use super::Engine;
    use std::os::unix::fs::PermissionsExt;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

    /// A shell-script engine; `on_go` runs for each `go`, with `$n` counting them.
    fn fake_engine(name: &str, timeout_secs: u64, on_go: &str) -> Engine {
        // A script cannot run while another test's child still holds it open
        // for writing, so writing and spawning happen one test at a time.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ONE_AT_A_TIME.lock();
        let dir = std::env::temp_dir().join(format!("rbc-engine-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("engine.sh");
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nn=0\nwhile read -r line; do case \"$line\" in\n\
                 uci) echo 'id name Fake'; echo uciok;;\n\
                 isready) echo readyok;;\n\
                 quit) exit 0;;\n\
                 go*) n=$((n+1)); {on_go};;\n\
                 esac; done\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let engine = Engine::spawn(path.to_str().unwrap(), timeout_secs);
        std::fs::remove_dir_all(&dir).unwrap();
        engine.unwrap()
    }

    #[test]
    fn a_search_that_timed_out_does_not_answer_the_next_one() {
        let mut engine = fake_engine(
            "late",
            1,
            "if [ $n = 1 ]; then sleep 2; echo 'bestmove e2e4'; else echo 'bestmove d7d5'; fi",
        );
        let error = engine.analyse(START, 5).unwrap_err();
        assert!(error.to_string().contains("timeout"), "{error}");
        assert_eq!(engine.analyse(AFTER_E4, 5).unwrap().best_move, "d7d5");
    }

    #[test]
    fn an_engine_that_never_stops_fails_the_next_search() {
        let mut engine = fake_engine("stuck", 1, ":");
        engine.analyse(START, 5).unwrap_err();
        let error = engine.analyse(AFTER_E4, 5).unwrap_err();
        assert!(error.to_string().contains("did not stop"), "{error}");
    }

    #[test]
    fn the_first_line_plays_the_engines_own_move() {
        let mut engine = fake_engine(
            "weak",
            5,
            "echo 'info depth 5 multipv 1 score cp 31 pv e2e4 e7e5'; \
             echo 'info depth 5 multipv 2 score cp 12 pv d2d4'; echo 'bestmove c2c4'",
        );
        let lines = engine.analyse_lines(START, 5, 2).unwrap();
        let moves: Vec<_> = lines.iter().map(|line| line.best_move.as_str()).collect();
        assert_eq!(moves, ["c2c4", "d2d4"]);
        assert_eq!(lines[0].pv, ["e2e4", "e7e5"]);
        assert_eq!(engine.analyse(START, 5).unwrap().best_move, "c2c4");
        let one = engine.analyse_lines(START, 5, 1).unwrap();
        assert_eq!(
            one.len(),
            1,
            "the engine printed two lines; one was asked for"
        );
        assert_eq!(one[0].best_move, "c2c4");
    }

    #[test]
    fn an_info_line_without_a_score_keeps_the_earlier_one() {
        let mut engine = fake_engine(
            "currmove",
            5,
            "echo 'info depth 5 multipv 1 score cp 31 pv e2e4 e7e5'; \
             echo 'info depth 5 currmove d2d4 currmovenumber 2'; echo 'bestmove e2e4'",
        );
        let lines = engine.analyse_lines(START, 5, 1).unwrap();
        assert_eq!(lines[0].score_cp, Some(31));
        assert_eq!(lines[0].pv, ["e2e4", "e7e5"]);
    }
}
