//! A Stockfish (or any UCI) client.
//!
//! Protocol parsing is delegated to `vampirc-uci`; this crate owns the process,
//! timeouts, and the typed `Analysis`/`Label` results. `STOCKFISH_PATH` is an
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Label {
    pub position_key: String,
    pub fen: String,
    pub best_move: String,
    pub score_cp: Option<i32>,
    pub mate: Option<i32>,
    pub pv: Vec<String>,
    pub depth: u32,
    pub engine: String,
    pub version: String,
}

/// Operator-provided UCI options. Nothing is downloaded or guessed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EngineOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syzygy_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipv: Option<u32>,
    #[serde(default)]
    pub chess960: bool,
    /// `UCI_Variant` value for Fairy-Stockfish et al. (None for standard).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// Arbitrary `setoption` pairs from the engine's own settings
    /// (Skill Level, UCI_Elo, Ponder, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
        if let Some(n) = self.multipv.filter(|n| *n > 0) {
            out.push(format!("setoption name MultiPV value {n}"));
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
    version: String,
    timeout: Duration,
    /// `go nodes N` instead of `go depth N` (Leela and Maia net engines search by nodes).
    limit_nodes: bool,
}

/// One MultiPV line as the engine reported it: depth, score, mate score,
/// principal variation, nodes and time.
type MultiPvLine = (
    u32,
    Option<i32>,
    Option<i32>,
    Vec<String>,
    Option<u64>,
    Option<u64>,
);

impl Engine {
    pub fn spawn(path: &str, timeout_secs: u64) -> Result<Self> {
        Self::spawn_with(path, timeout_secs, EngineOptions::default())
    }

    pub fn spawn_with(path: &str, timeout_secs: u64, options: EngineOptions) -> Result<Self> {
        let mut child = Command::new(path)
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
            version: String::new(),
            timeout: Duration::from_secs(timeout_secs),
            limit_nodes: false,
        };
        eng.handshake()?;
        for cmd in options.commands() {
            eng.send(&cmd)?;
        }
        eng.send("isready")?;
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
                bail!("engine timeout");
            }
            match self.rx.recv_timeout(remaining.min(Duration::from_secs(2))) {
                Ok(line) => {
                    // Terminal positions answer `bestmove (none)`, which the UCI
                    // parser cannot represent; fail fast instead of waiting for
                    // the timeout.
                    if line.starts_with("bestmove") && line.contains("(none)") {
                        bail!("no best move");
                    }
                    return Ok(parse_one(&line));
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
                UciMessage::Id { name, author } => {
                    if let Some(n) = name {
                        self.name = n;
                    }
                    if let Some(a) = author {
                        let _ = a;
                    }
                }
                UciMessage::UciOk => break,
                _ => {}
            }
        }
        self.wait_ready()?;
        if self.version.is_empty() {
            self.version = self.name.clone();
        }
        Ok(())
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

    /// Clear the transposition table and search history (`ucinewgame`), so the
    /// next fixed-depth search does not depend on earlier queries.
    pub fn new_game(&mut self) -> Result<()> {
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
    pub fn version(&self) -> &str {
        &self.version
    }

    #[allow(unused_assignments)]
    pub fn analyse(&mut self, fen: &str, depth: u32) -> Result<Analysis> {
        self.send("setoption name MultiPV value 1")?;
        self.send(&format!("position fen {fen}"))?;
        let go = self.go_command(depth);
        self.send(&go)?;

        let mut best_move = String::new();
        let mut score_cp = None;
        let mut mate = None;
        let mut pv = Vec::new();
        let mut cur_depth = 0u32;
        let mut nodes = None;
        let mut nps = None;
        let deadline = Instant::now() + self.timeout;
        loop {
            match self.recv_until(deadline)? {
                UciMessage::Info(attrs) => {
                    let line_depth = attrs
                        .iter()
                        .find_map(|a| match a {
                            UciInfoAttribute::Depth(d) => Some(u32::from(*d)),
                            _ => None,
                        })
                        .unwrap_or(0);
                    if line_depth >= cur_depth {
                        if line_depth > 0 {
                            cur_depth = line_depth;
                        }
                        for attr in attrs {
                            match attr {
                                UciInfoAttribute::Score { cp, mate: m, .. } => {
                                    score_cp = cp;
                                    mate = m.map(i32::from);
                                }
                                UciInfoAttribute::Pv(v) => {
                                    pv = v.iter().map(|m| m.to_string()).collect();
                                }
                                UciInfoAttribute::Nodes(n) => nodes = Some(n),
                                UciInfoAttribute::Nps(n) => nps = Some(n),
                                _ => {}
                            }
                        }
                    }
                }
                UciMessage::BestMove { best_move: bm, .. } => {
                    best_move = bm.to_string();
                    break;
                }
                _ => {}
            }
        }
        ensure!(
            !best_move.is_empty() && best_move != "(none)",
            "no best move"
        );
        Ok(Analysis {
            engine: self.name.clone(),
            version: self.version.clone(),
            depth: cur_depth.max(depth),
            best_move,
            score_cp,
            mate,
            pv,
            nodes,
            nps,
            multipv: None,
        })
    }

    /// MultiPV analysis: `lines` best lines at `depth`, each as an `Analysis`.
    pub fn analyse_lines(&mut self, fen: &str, depth: u32, lines: u32) -> Result<Vec<Analysis>> {
        let n = lines.clamp(1, 8);
        self.send(&format!("setoption name MultiPV value {n}"))?;
        self.send(&format!("position fen {fen}"))?;
        let go = self.go_command(depth);
        self.send(&go)?;
        let mut best: BTreeMap<u16, MultiPvLine> = BTreeMap::new();
        let deadline = Instant::now() + self.timeout;
        let bestmove = loop {
            match self.recv_until(deadline)? {
                UciMessage::Info(attrs) => {
                    let idx = attrs
                        .iter()
                        .find_map(|a| match a {
                            UciInfoAttribute::MultiPv(k) => Some(*k),
                            _ => None,
                        })
                        .unwrap_or(1);
                    let d = attrs
                        .iter()
                        .find_map(|a| match a {
                            UciInfoAttribute::Depth(x) => Some(u32::from(*x)),
                            _ => None,
                        })
                        .unwrap_or(0);
                    let prev = best.get(&idx).map(|v| v.0).unwrap_or(0);
                    if d < prev {
                        continue;
                    }
                    let mut score = None;
                    let mut mate = None;
                    let mut pv = Vec::new();
                    let mut nodes = None;
                    let mut nps = None;
                    for attr in attrs {
                        match attr {
                            UciInfoAttribute::Score { cp, mate: m, .. } => {
                                score = cp;
                                mate = m.map(i32::from);
                            }
                            UciInfoAttribute::Pv(v) => {
                                pv = v.iter().map(|m| m.to_string()).collect();
                            }
                            UciInfoAttribute::Nodes(x) => nodes = Some(x),
                            UciInfoAttribute::Nps(x) => nps = Some(x),
                            _ => {}
                        }
                    }
                    best.insert(idx, (d, score, mate, pv, nodes, nps));
                }
                UciMessage::BestMove { best_move: bm, .. } => break bm.to_string(),
                _ => {}
            }
        };
        let _ = self.send("setoption name MultiPV value 1");
        // An engine that answers `bestmove` without a usable info line (a
        // one-node policy search) still names its first line.
        let first = best
            .entry(1)
            .or_insert((0, None, None, Vec::new(), None, None));
        if first.3.is_empty() {
            first.3 = vec![bestmove];
        }
        Ok(best
            .into_iter()
            .map(|(idx, (d, score, mate, pv, nodes, nps))| Analysis {
                engine: self.name.clone(),
                version: self.version.clone(),
                depth: d.max(depth),
                best_move: pv.first().cloned().unwrap_or_default(),
                score_cp: score,
                mate,
                pv,
                nodes,
                nps,
                multipv: Some(idx),
            })
            .collect())
    }

    pub fn label(&mut self, fen: &str, depth: u32) -> Result<Label> {
        let a = self.analyse(fen, depth)?;
        let fields: Vec<&str> = fen.split_whitespace().collect();
        let key = if fields.len() >= 4 {
            format!("{} {} {} {}", fields[0], fields[1], fields[2], fields[3])
        } else {
            fen.to_owned()
        };
        Ok(Label {
            position_key: key,
            fen: fen.to_owned(),
            best_move: a.best_move,
            score_cp: a.score_cp,
            mate: a.mate,
            pv: a.pv,
            depth: a.depth,
            engine: a.engine,
            version: a.version,
        })
    }

    pub fn stop(&mut self) {
        let _ = self.send("stop");
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.send("quit");
        reap(&mut self.child, QUIT_GRACE);
    }
}

/// How long an engine gets to exit after `quit` before it is killed.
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
            multipv: Some(3),
            chess960: true,
            variant: Some("atomic".into()),
        };
        assert_eq!(
            opts.commands(),
            vec![
                "setoption name Threads value 4".to_owned(),
                "setoption name Hash value 512".to_owned(),
                "setoption name SyzygyPath value /data/syzygy".to_owned(),
                "setoption name MultiPV value 3".to_owned(),
                "setoption name UCI_Chess960 value true".to_owned(),
                "setoption name UCI_Variant value atomic".to_owned(),
            ]
        );
        assert!(EngineOptions::default().commands().is_empty());
    }
}
