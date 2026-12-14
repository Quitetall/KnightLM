use anyhow::{Context, Result};
use knightlm_core::SCHEMA_VERSION;
use knightlm_core::state::{
    GameRecord, GameState, START_FEN, castling_mode_for_fen, parse_variant_fen, variant_for_name,
};
use knightlm_notation::fen::{CastlingStyle, parse_fen, write_fen};
use knightlm_notation::{Format, detect, epd, pgn, reader, san, uci};
use shakmaty::{CastlingMode, Position, uci::UciMove, variant::Variant};

use crate::command::{Command, Event, Shape};
use crate::pieces::PieceSet;
use crate::scene::Scene;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    White,
    Black,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Brown,
    Blue,
    Green,
    /// Board colours supplied by the UI as CSS variables.
    Custom,
    /// Board colours follow the app's look (its CSS tokens).
    Look,
}

fn normalize_variant_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "" | "standard" | "chess" => "standard".into(),
        "chess960" | "chess 960" | "fischer random" => "chess960".into(),
        "king of the hill" | "kingofthehill" => "kingofthehill".into(),
        "three-check" | "three check" | "threecheck" => "3check".into(),
        other => other.to_owned(),
    }
}

fn start_state() -> GameState {
    GameState::replay(&GameRecord {
        schema_version: SCHEMA_VERSION,
        game_id: "brick-chess".into(),
        source: "brick-chess".into(),
        initial_fen: START_FEN.into(),
        history_complete: true,
        moves: vec![],

        variant: "standard".into(),
    })
    .expect("valid start position")
}

fn state_from_fen(fen: &str, variant_name: &str) -> Result<GameState> {
    let fields: Vec<&str> = fen.split_whitespace().collect();
    // An EPD with one operation has six fields, like a FEN.
    if detect(fen.as_bytes()) == Format::Epd {
        return state_from_fen(&epd_fen(fen)?, variant_name);
    }
    anyhow::ensure!(
        fields.len() == 4 || fields.len() == 6,
        "FEN needs 4 or 6 fields"
    );
    let full = if fields.len() == 4 {
        format!("{} 0 1", fen.trim())
    } else {
        fen.trim().to_owned()
    };
    GameState::replay(&GameRecord {
        schema_version: SCHEMA_VERSION,
        game_id: "brick-chess".into(),
        source: "brick-chess".into(),
        initial_fen: full,
        history_complete: false,
        moves: vec![],
        variant: variant_name.to_owned(),
    })
    .context("invalid FEN")
}

/// The widget: canonical chess state (via `knightlm-core`) plus view state
/// (selection, history position, annotations, orientation, theme).
#[derive(Clone)]
pub struct Widget {
    history: Vec<GameState>,
    index: usize,
    selection: Option<String>,
    shapes: Vec<Shape>,
    orientation: Orientation,
    theme: Theme,
    pieces: PieceSet,
    variant: String,
}

impl Default for Widget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget {
    pub fn new() -> Self {
        Self {
            history: vec![start_state()],
            index: 0,
            selection: None,
            shapes: Vec::new(),
            orientation: Orientation::White,
            theme: Theme::Green,
            pieces: PieceSet::Cburnett,
            variant: "standard".into(),
        }
    }

    pub fn from_fen(fen: &str) -> Result<Self> {
        let st = state_from_fen(fen, "standard")?;
        let mut w = Self::new();
        w.history = vec![st];
        w.index = 0;
        Ok(w)
    }

    pub fn current(&self) -> &GameState {
        &self.history[self.index]
    }

    pub fn initial_fen(&self) -> String {
        self.current().record().initial_fen.clone()
    }

    pub fn fen(&self) -> String {
        self.current().fen()
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    pub fn history_index(&self) -> usize {
        self.index
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn pieces(&self) -> PieceSet {
        self.pieces
    }

    pub fn variant(&self) -> &str {
        &self.variant
    }

    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn selection(&self) -> Option<&str> {
        self.selection.as_deref()
    }

    /// The move that led to the current history position (works at any ply).
    pub fn last_move_pair(&self) -> Option<(String, String)> {
        let uci = self.current().record().moves.last()?;
        if uci.len() < 4 || uci.contains('@') {
            return None;
        }
        Some((uci[0..2].to_owned(), uci[2..4].to_owned()))
    }

    pub fn move_uci_at(&self, index: usize) -> Option<String> {
        self.history.get(index)?.record().moves.last().cloned()
    }

    /// The move list (SAN) of the game so far.
    pub fn san_moves(&self) -> Vec<String> {
        let final_state = self.history.last().expect("non-empty");
        let rec = final_state.record();
        let variant = variant_for_name(&rec.variant);
        let mode = if variant == Variant::Chess {
            if rec.variant.eq_ignore_ascii_case("chess960") {
                CastlingMode::Chess960
            } else {
                castling_mode_for_fen(&rec.initial_fen)
            }
        } else {
            CastlingMode::Standard
        };
        let (mut pos, _) =
            parse_variant_fen(&rec.initial_fen, variant, mode).expect("valid initial FEN");
        let mut out = Vec::new();
        for uci in &rec.moves {
            out.push(san::to_san(&pos, uci).unwrap_or_else(|_| uci.clone()));
            if let Ok(u) = UciMove::from_ascii(uci.as_bytes())
                && let Ok(mv) = u.to_move(&pos)
                && let Ok(next) = pos.clone().play(mv)
            {
                pos = next;
            }
        }
        out
    }

    fn turn(&self) -> String {
        self.fen()
            .split_whitespace()
            .nth(1)
            .unwrap_or("w")
            .to_owned()
    }

    fn position_event(&self) -> Event {
        Event::Position {
            fen: self.fen(),
            turn: self.turn(),
            index: self.index,
        }
    }

    fn push_state(&mut self, state: GameState) {
        self.history.truncate(self.index + 1);
        self.history.push(state);
        self.index = self.history.len() - 1;
    }

    /// Apply a command, returning the events it produced. Never panics and
    /// never silently repairs: refusals become `Event::Error`.
    pub fn apply(&mut self, cmd: Command) -> Vec<Event> {
        match cmd {
            Command::Reset { fen } => {
                let st = match fen {
                    Some(f) => match state_from_fen(&f, &self.variant) {
                        Ok(s) => s,
                        Err(e) => return err("bad_fen", e.to_string()),
                    },
                    None => start_state(),
                };
                self.history = vec![st];
                self.index = 0;
                self.selection = None;
                self.shapes.clear();
                vec![self.position_event()]
            }
            Command::LoadFen { fen } => match state_from_fen(&fen, &self.variant) {
                Ok(st) => {
                    self.history = vec![st];
                    self.index = 0;
                    self.selection = None;
                    vec![self.position_event()]
                }
                Err(e) => err("bad_fen", e.to_string()),
            },
            Command::LoadText { text } => self.load_text(&text),
            Command::LoadPgn { pgn } => match load_pgn_states(&pgn) {
                Ok(states) => {
                    self.variant = states
                        .last()
                        .map(|st| st.record().variant.clone())
                        .unwrap_or_else(|| "standard".into());
                    self.history = states;
                    self.index = self.history.len().saturating_sub(1);
                    self.selection = None;
                    self.shapes.clear();
                    vec![self.position_event()]
                }
                Err(e) => err("bad_pgn", e.to_string()),
            },
            Command::Play { san, uci } => {
                let mv = match (san, uci) {
                    (Some(s), None) => match san::parse_san_state(self.current(), &s) {
                        Ok(u) => u,
                        Err(e) => return err("bad_san", e.to_string()),
                    },
                    (None, Some(u)) => u,
                    _ => return err("bad_command", "play needs exactly one of san or uci"),
                };
                self.do_move(&mv)
            }
            Command::Select { square } => {
                let targets = self
                    .current()
                    .legal_moves()
                    .into_iter()
                    .filter(|m| m.len() >= 4 && m[0..2] == *square)
                    .map(|m| m[2..4].to_owned())
                    .collect::<Vec<_>>();
                if targets.is_empty() {
                    self.selection = None;
                } else {
                    self.selection = Some(square.clone());
                }
                vec![Event::Selected { square, targets }]
            }
            Command::Arrow { from, to, color } => {
                self.shapes.push(Shape::Arrow { from, to, color });
                vec![]
            }
            Command::Circle { square, color } => {
                self.shapes.push(Shape::Circle { square, color });
                vec![]
            }
            Command::Highlight { squares, color } => {
                self.shapes.push(Shape::Highlight { squares, color });
                vec![]
            }
            Command::Goto { index } => {
                if self.history.is_empty() {
                    return err("no_history", "history is empty");
                }
                let idx = index.min(self.history.len() - 1);
                self.index = idx;
                self.selection = None;
                vec![self.position_event()]
            }
            Command::Undo => {
                self.index = self.index.saturating_sub(1);
                self.selection = None;
                vec![self.position_event()]
            }
            Command::Orient { color } => {
                self.orientation = match color.to_ascii_lowercase().as_str() {
                    "black" | "b" => Orientation::Black,
                    _ => Orientation::White,
                };
                vec![self.position_event()]
            }
            Command::Flip => {
                self.orientation = match self.orientation {
                    Orientation::White => Orientation::Black,
                    Orientation::Black => Orientation::White,
                };
                vec![]
            }
            Command::SetVariant { variant } => {
                let name = normalize_variant_name(&variant);
                match state_from_fen(&self.fen(), &name) {
                    Ok(state) => {
                        self.variant = name;
                        self.history = vec![state];
                        self.index = 0;
                        self.selection = None;
                        vec![self.position_event()]
                    }
                    Err(e) => err("bad_variant", e.to_string()),
                }
            }
            Command::SetTheme { theme } => {
                self.theme = match theme.to_ascii_lowercase().as_str() {
                    "blue" => Theme::Blue,
                    "brown" => Theme::Brown,
                    "green" => Theme::Green,
                    "custom" => Theme::Custom,
                    "look" => Theme::Look,
                    other => return err("bad_theme", format!("unknown theme: {other}")),
                };
                vec![]
            }
            Command::SetPieces { pieces } => match PieceSet::parse(&pieces) {
                Some(p) => {
                    self.pieces = p;
                    vec![]
                }
                None => err("bad_pieces", format!("unknown piece set: {pieces}")),
            },
            Command::Export { format } => match self.export(&format) {
                Ok(data) => vec![Event::Exported { format, data }],
                Err(e) => err("bad_export", e.to_string()),
            },
        }
    }

    fn load_text(&mut self, text: &str) -> Vec<Event> {
        let format = detect(text.as_bytes());
        let record = match format {
            Format::Pgn | Format::San => {
                return self.apply(Command::LoadPgn { pgn: text.into() });
            }
            Format::Fen | Format::Epd => {
                // A position only Chess960 castling explains is a Chess960 one.
                let mode = if format == Format::Fen {
                    parse_fen(text.trim()).map(|parsed| parsed.mode)
                } else {
                    epd::parse_epd(text).map(|record| record.mode)
                };
                let chess960 = matches!(self.variant.as_str(), "standard" | "chess")
                    && mode.is_ok_and(|mode| !mode.is_standard());
                if chess960 {
                    self.variant = "chess960".into();
                }
                return self.apply(Command::LoadFen { fen: text.into() });
            }
            Format::UciMoves => uci_moves_record(text),
            Format::UciPosition => position_record(text),
        };
        match record.and_then(|record| record_states(&record).map(|states| (record, states))) {
            Ok((record, states)) => {
                self.variant = record.variant;
                self.history = states;
                self.index = self.history.len() - 1;
                self.selection = None;
                self.shapes.clear();
                vec![self.position_event()]
            }
            Err(e) => err("bad_notation", format!("{}: {e:#}", format_name(format))),
        }
    }

    fn do_move(&mut self, uci: &str) -> Vec<Event> {
        if uci.len() < 4 {
            return err("bad_move", format!("not a UCI move: {uci}"));
        }
        let mut st = self.current().clone();
        if !st.is_legal(uci) {
            return err("illegal_move", uci.to_owned());
        }
        let san_str = san::to_san(st.position(), uci).unwrap_or_else(|_| uci.to_owned());
        if let Err(e) = st.play(uci) {
            return err("illegal_move", e.to_string());
        }
        self.push_state(st);
        self.selection = None;

        let mut events = vec![
            Event::Move {
                uci: uci.to_owned(),
                san: san_str,
                fen: self.fen(),
            },
            self.position_event(),
        ];
        if let Some(over) = self.game_over() {
            events.push(over);
        }
        events
    }

    fn game_over(&self) -> Option<Event> {
        let facts = self.current().facts();
        if facts.checkmate {
            let result = if self.turn() == "w" { "0-1" } else { "1-0" };
            return Some(Event::GameOver {
                result: result.to_owned(),
                reason: "checkmate".to_owned(),
            });
        }
        if facts.stalemate {
            return Some(Event::GameOver {
                result: "1/2-1/2".to_owned(),
                reason: "stalemate".to_owned(),
            });
        }
        if let Some(reason) = facts.terminal_reason {
            return Some(Event::GameOver {
                result: "1/2-1/2".to_owned(),
                reason,
            });
        }
        None
    }

    pub fn export(&self, format: &str) -> Result<String> {
        match format.to_ascii_lowercase().as_str() {
            "fen" => Ok(self.fen()),
            "pgn" => Ok(self.to_pgn()),
            "san" => Ok(self.san_moves().join(" ")),
            "shredder" => Ok(write_fen(
                &self.chess_position()?.position,
                CastlingStyle::Shredder,
            )),
            "epd" => Ok(epd::export_epd(
                &self.chess_position()?.position,
                CastlingStyle::XFen,
            )),
            "uci" | "uci960" => {
                let flavor = if format.eq_ignore_ascii_case("uci960") {
                    CastlingMode::Chess960
                } else {
                    CastlingMode::Standard
                };
                let record = self.chess_line()?;
                let start = parse_fen(&record.initial_fen)?.position;
                let moves: Vec<&str> = record.moves.iter().map(String::as_str).collect();
                Ok(uci::write_move_list(&uci::convert_flavor(
                    &start, &moves, flavor,
                )?))
            }
            "position" => {
                let record = self.chess_line()?;
                let flavor = if self.variant == "chess960" {
                    CastlingMode::Chess960
                } else {
                    CastlingMode::Standard
                };
                uci::export_position_command(&record, flavor)
            }
            "svg" => Ok(crate::svg::render(&self.scene())),
            "ascii" => Ok(crate::ascii::render(&self.scene())),
            other => anyhow::bail!("unknown export format: {other}"),
        }
    }

    /// The line as PGN, with the tags a reader needs to replay it: the variant
    /// when it is not standard chess, and the start when it is not the usual one.
    pub fn to_pgn(&self) -> String {
        let sans = self.san_moves();
        let start = self.history[0].record().initial_fen.clone();
        let mut out = String::new();
        out.push_str("[Event \"BrickChess\"]\n[Site \"?\"]\n[Date \"????.??.??\"]\n");
        out.push_str("[White \"?\"]\n[Black \"?\"]\n");
        let result = self
            .game_over()
            .map(|e| match e {
                Event::GameOver { result, .. } => result,
                _ => "*".to_owned(),
            })
            .unwrap_or_else(|| "*".to_owned());
        out.push_str(&format!("[Result \"{}\"]\n", result));
        match self.variant.as_str() {
            "standard" | "chess" => {}
            "chess960" => out.push_str("[Variant \"Chess960\"]\n"),
            other => out.push_str(&format!("[Variant \"{other}\"]\n")),
        }
        if start != START_FEN {
            out.push_str(&format!("[SetUp \"1\"]\n[FEN \"{start}\"]\n"));
        }
        out.push('\n');
        let mut fields = start.split_whitespace().skip(1);
        let mut white = fields.next() != Some("b");
        let mut number: u32 = fields.nth(3).and_then(|n| n.parse().ok()).unwrap_or(1);
        for (i, san) in sans.iter().enumerate() {
            if white {
                out.push_str(&format!("{number}. "));
            } else if i == 0 {
                out.push_str(&format!("{number}... "));
            }
            out.push_str(san);
            out.push(' ');
            if !white {
                number += 1;
            }
            white = !white;
        }
        out.push_str(&result);
        out.push('\n');
        out
    }

    /// Whether the notation crate can write this board's game: standard chess
    /// and Chess960. The other variants have FEN and PGN only.
    pub fn notation_formats(&self) -> bool {
        matches!(self.variant.as_str(), "standard" | "chess" | "chess960")
    }

    fn chess_position(&self) -> Result<knightlm_notation::fen::FenPosition> {
        anyhow::ensure!(
            self.notation_formats(),
            "not written for {}: copy FEN or PGN",
            self.variant
        );
        parse_fen(&self.fen())
    }

    /// The whole line, as a record the notation crate writes.
    fn chess_line(&self) -> Result<GameRecord> {
        self.chess_position()?;
        Ok(self.history.last().expect("non-empty").record().clone())
    }

    pub fn scene(&self) -> Scene {
        Scene::from_widget(self)
    }
}

fn err(code: &str, detail: impl Into<String>) -> Vec<Event> {
    vec![Event::Error {
        code: code.to_owned(),
        detail: detail.into(),
    }]
}

/// Whether a PGN carries more than its main line: variations, comments or
/// NAGs, which a board line cannot hold. False for text that does not read.
pub fn pgn_is_annotated(text: &str) -> bool {
    fn annotated(nodes: &[pgn::PgnNode]) -> bool {
        nodes.iter().any(|node| {
            !node.nags.is_empty()
                || node.pre_comment.is_some()
                || node.post_comment.is_some()
                || !node.variations.is_empty()
        })
    }
    matches!(detect(text.as_bytes()), Format::Pgn | Format::San)
        && pgn::parse(text).is_ok_and(|game| annotated(&game.movetext))
}

fn load_pgn_states(text: &str) -> Result<Vec<GameState>> {
    let game = pgn::parse(text).context("parse PGN")?;
    let record = reader::to_game_record(&game, "brick-chess", "pgn").map_err(|e| {
        // Name the first move that does not play: the reader's error does not
        // say which. Once a beginning of the line fails every longer one does,
        // so a binary search over the main line (variations left out) finds it
        // without replaying a crafted long game once per ply.
        let line: Vec<pgn::PgnNode> = game
            .movetext
            .iter()
            .map(|node| pgn::PgnNode {
                san: node.san.clone(),
                nags: Vec::new(),
                pre_comment: None,
                post_comment: None,
                variations: Vec::new(),
            })
            .collect();
        let plays = |n: usize| {
            let head = pgn::PgnGame {
                tags: game.tags.clone(),
                movetext: line[..n].to_vec(),
                result: game.result.clone(),
            };
            reader::to_game_record(&head, "brick-chess", "pgn").is_ok()
        };
        // The whole line is known to fail; the empty one is taken to play.
        let (mut good, mut bad) = (0, line.len());
        while bad > good + 1 {
            let mid = (good + bad) / 2;
            if plays(mid) {
                good = mid;
            } else {
                bad = mid;
            }
        }
        match bad {
            0 => e,
            n => anyhow::anyhow!("ply {n} ({}): {e:#}", line[n - 1].san),
        }
    })?;
    record_states(&record)
}

/// Every position of a record's line, from its start.
fn record_states(record: &GameRecord) -> Result<Vec<GameState>> {
    let mut initial = record.clone();
    initial.moves.clear();
    let mut states = vec![GameState::replay(&initial)?];
    let mut current = GameState::replay(&initial)?;
    for (ply, mv) in record.moves.iter().enumerate() {
        current
            .play(mv)
            .with_context(|| format!("ply {}: {mv}", ply + 1))?;
        states.push(current.clone());
    }
    Ok(states)
}

/// A UCI move list, played from the standard start in either castling spelling.
fn uci_moves_record(text: &str) -> Result<GameRecord> {
    let moves = uci::parse_move_list(&shakmaty::Chess::default(), text, CastlingMode::Standard)?;
    Ok(GameRecord {
        schema_version: SCHEMA_VERSION,
        game_id: "brick-chess".into(),
        source: "uci".into(),
        initial_fen: START_FEN.into(),
        history_complete: true,
        moves,
        variant: "standard".into(),
    })
}

/// A UCI `position` command: its start and moves, Chess960 when its FEN is.
fn position_record(text: &str) -> Result<GameRecord> {
    let mut record =
        uci::import_position_command(text.trim(), "brick-chess", CastlingMode::Chess960)?;
    if record.variant == "standard" {
        let start = parse_fen(&record.initial_fen)?.position;
        let moves: Vec<&str> = record.moves.iter().map(String::as_str).collect();
        record.moves = uci::convert_flavor(&start, &moves, CastlingMode::Standard)?;
    }
    Ok(record)
}

/// The six-field FEN of an EPD line's position (its operations are dropped).
fn epd_fen(text: &str) -> Result<String> {
    let record = epd::parse_epd(text)?;
    Ok(write_fen(&record.position, CastlingStyle::XFen))
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::San => "SAN",
        Format::Pgn => "PGN",
        Format::Fen => "FEN",
        Format::Epd => "EPD",
        Format::UciPosition => "UCI position",
        Format::UciMoves => "UCI moves",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_pgn_with_a_bad_last_move_is_named_without_replaying_every_beginning() {
        let shuffles = 5_000;
        let pgn = format!(
            "{}Ke5 *",
            "Nf3 (1. d4 d5 2. c4 e6 3. Nc3 Nf6) Nf6 Ng1 Ng8 ".repeat(shuffles)
        );
        let started = std::time::Instant::now();
        let error = load_pgn_states(&pgn).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("ply {} (Ke5)", shuffles * 4 + 1)),
            "{error}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{:?}",
            started.elapsed()
        );
        let error = load_pgn_states("1. e4 e5 2. Ke3 Nc6 3. Nf3 *")
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("ply 3 (Ke3)"), "{error}");
    }
}
