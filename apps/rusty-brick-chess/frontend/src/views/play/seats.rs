//! Pure helpers for the Play screen: what a setup turns into, how seats are
//! named, how clocks read, and what a finished game says. No signals, no I/O,
//! so all of it is unit-tested on the host.

use rbc_wire::{
    CHESS960_RULESET, MatchConfig, MatchView, Outcome, Player, STANDARD_RULESET, SeatRef, Side,
    TimeControl, WatchSettings,
};

use crate::i18n;
use crate::sound::SoundEvent;

pub use crate::model::START_FEN;
pub use rbc_wire::{
    ENGINE_ELO_MAX, ENGINE_ELO_MIN, LAMU_KNIGHTLM_MODEL, LAMU_PROVIDER, TEST_BOT_MODEL,
    TEST_BOT_PROVIDER,
};
pub const ELO_DEFAULT: u32 = 1500;

/// Who sits across the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opponent {
    /// Another person at this device (pass and play).
    Person,
    /// A UCI engine at a chosen strength.
    Engine,
    /// A language model, which may talk about the game.
    Ai,
    /// Nobody: two models play each other and you watch.
    Watch,
}

impl Opponent {
    pub fn key(self) -> &'static str {
        match self {
            Opponent::Person => "person",
            Opponent::Engine => "engine",
            Opponent::Ai => "ai",
            Opponent::Watch => "watch",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "person" => Some(Opponent::Person),
            "engine" => Some(Opponent::Engine),
            "ai" => Some(Opponent::Ai),
            "watch" => Some(Opponent::Watch),
            _ => None,
        }
    }
}

/// Time controls offered on the setup panel: label, then minutes and
/// increment seconds (`None` for no clock).
pub const TIME_CONTROLS: [(&str, Option<(u64, u64)>); 7] = [
    ("1+0", Some((1, 0))),
    ("3+2", Some((3, 2))),
    ("5+3", Some((5, 3))),
    ("10+0", Some((10, 0))),
    ("15+10", Some((15, 10))),
    ("30+0", Some((30, 0))),
    ("none", None),
];

/// The time control a label names, or `None` for no clock.
pub fn time_control(label: &str) -> Option<TimeControl> {
    TIME_CONTROLS
        .iter()
        .find(|(known, _)| *known == label)
        .and_then(|(_, control)| *control)
        .map(|(minutes, increment)| TimeControl {
            initial_ms: minutes * 60_000,
            increment_ms: increment * 1_000,
        })
}

/// The time control a game really gets: a model's turn refuses a clock (the
/// KnightLM pilot plays untimed chess), so a game with a model has none.
pub fn time_for(opponent: Opponent, label: &'static str) -> &'static str {
    match opponent {
        Opponent::Ai | Opponent::Watch => "none",
        Opponent::Person | Opponent::Engine => label,
    }
}

pub fn person(name: &str) -> Player {
    Player::Human { name: name.into() }
}

pub fn engine_seat(elo: u32) -> Player {
    Player::Engine {
        engine: String::new(),
        elo: Some(elo.clamp(ENGINE_ELO_MIN, ENGINE_ELO_MAX)),
    }
}

pub fn model_seat(provider: &str, model: &str) -> Player {
    Player::Model {
        provider: provider.into(),
        model: model.into(),
    }
}

/// The match config a setup describes. `you` is the side you play;
/// `opponent_seat` is the seat across from you (ignored for a person game,
/// where both seats are people named after their colours). `competitive`
/// applies to a game against a model; a game with a person is never rated.
/// `chess960` is the number of a Chess960 start position to play from.
pub fn match_config(
    opponent: Opponent,
    opponent_seat: Player,
    you: Side,
    time_label: &str,
    competitive: bool,
    chess960: Option<u32>,
) -> MatchConfig {
    let (white, black) = match (opponent, you) {
        (Opponent::Person, _) => (person("White"), person("Black")),
        (_, Side::Black) => (opponent_seat, person("You")),
        (_, Side::White) => (person("You"), opponent_seat),
    };
    let (start_fen, ruleset) = match chess960 {
        Some(number) => (chess960_fen(number), CHESS960_RULESET),
        None => (START_FEN.into(), STANDARD_RULESET),
    };
    MatchConfig {
        start_fen,
        ruleset: ruleset.into(),
        white,
        black,
        max_plies: 300,
        rated: false,
        competitive: competitive && opponent == Opponent::Ai,
        time_control: time_control(time_label),
        watch: WatchSettings::both(),
        ..MatchConfig::default()
    }
}

/// Chess960 start position `number` (0..960, Scharnagl's numbering; 518 is
/// the standard position) as a FEN. Both rooks keep their castling rights.
pub fn chess960_fen(number: u32) -> String {
    let mut rank = [None; 8];
    let mut n = number % 960;
    rank[(n % 4) as usize * 2 + 1] = Some('b');
    n /= 4;
    rank[(n % 4) as usize * 2] = Some('b');
    n /= 4;
    let empty = |rank: &[Option<char>; 8], index: usize| {
        (0..8)
            .filter(|&at| rank[at].is_none())
            .nth(index)
            .unwrap_or(0)
    };
    let queen = empty(&rank, (n % 6) as usize);
    rank[queen] = Some('q');
    n /= 6;
    const KNIGHTS: [(usize, usize); 10] = [
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (1, 2),
        (1, 3),
        (1, 4),
        (2, 3),
        (2, 4),
        (3, 4),
    ];
    let (first, second) = KNIGHTS[n as usize];
    let (first, second) = (empty(&rank, first), empty(&rank, second));
    rank[first] = Some('n');
    rank[second] = Some('n');
    for piece in ['r', 'k', 'r'] {
        let at = empty(&rank, 0);
        rank[at] = Some(piece);
    }
    let black: String = rank.iter().flatten().collect();
    let white = black.to_ascii_uppercase();
    format!("{black}/pppppppp/8/8/8/8/PPPPPPPP/{white} w KQkq - 0 1")
}

/// The seat a model key (`Models::ai_options`) stands for, when a seat can
/// name it. `knightlm` is the managed runtime's provider (`provider:<id>`),
/// known once it is registered. Settings' default model has no seat: a seat
/// names `provider:<id>` or `local:<name>`, and it is `local/assistant`.
pub fn seat_for_key(key: &str, knightlm: Option<&str>) -> Option<SeatRef> {
    let seat = |provider: &str, model: &str| SeatRef {
        provider: provider.into(),
        model: model.into(),
    };
    match key {
        "bot" => Some(seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL)),
        "lamu" => Some(seat(LAMU_PROVIDER, LAMU_KNIGHTLM_MODEL)),
        "knightlm" => knightlm.map(|provider| seat(provider, "knightlm")),
        other => {
            let (provider, model) = other
                .strip_prefix("reg:")
                .unwrap_or(other)
                .split_once('|')?;
            (provider.starts_with("local:") || provider.starts_with("provider:"))
                .then(|| seat(provider, model))
        }
    }
}

/// The model key a stored seat stands for; `seat_for_key` the other way.
pub fn key_for_seat(seat: &SeatRef, knightlm: Option<&str>) -> String {
    let SeatRef { provider, model } = seat;
    if provider == TEST_BOT_PROVIDER {
        "bot".into()
    } else if provider == LAMU_PROVIDER && model == LAMU_KNIGHTLM_MODEL {
        "lamu".into()
    } else if knightlm == Some(provider.as_str()) && model == "knightlm" {
        "knightlm".into()
    } else if provider.starts_with("local:") {
        format!("{provider}|{model}")
    } else {
        format!("reg:{provider}|{model}")
    }
}

/// Two models playing each other, each side keeping its reasoning if asked.
/// Games between models are rated.
pub fn watch_config(white: Player, black: Player, watch: WatchSettings) -> MatchConfig {
    MatchConfig {
        start_fen: START_FEN.into(),
        white,
        black,
        max_plies: 300,
        rated: true,
        time_control: None,
        watch,
        ..MatchConfig::default()
    }
}

/// A ply as the scoresheet numbers it: `1. e4`, `1... e5`.
pub fn move_label(ply: usize, san: &str) -> String {
    let dots = if ply % 2 == 1 { "." } else { "..." };
    format!("{}{dots} {san}", ply.div_ceil(2))
}

/// A seat's name on a player bar, in `lang`. The names Play gives people
/// ("You", "White", "Black") are translated; other names are as written.
pub fn seat_name(lang: &str, seat: &Player) -> String {
    match seat {
        Player::Human { name } => match name.as_str() {
            "You" => i18n::t(lang, "you.you").into(),
            "White" => i18n::side(lang, true).into(),
            "Black" => i18n::side(lang, false).into(),
            _ => name.clone(),
        },
        Player::Engine { engine, .. } if engine.trim().is_empty() => "Stockfish".into(),
        Player::Engine { engine, .. } => engine.clone(),
        Player::Model { provider, model }
            if provider == LAMU_PROVIDER && model == LAMU_KNIGHTLM_MODEL =>
        {
            "KnightLM".into()
        }
        Player::Model { provider, .. } if provider == TEST_BOT_PROVIDER => {
            i18n::t(lang, "play.test_bot").into()
        }
        Player::Model { model, .. } if model == "knightlm" => "KnightLM".into(),
        // The endpoint set in Settings is addressed as local/assistant.
        Player::Model { provider, model } if provider == "local" && model == "assistant" => {
            i18n::t(lang, "play.default_model").into()
        }
        Player::Model { model, .. } => model.clone(),
    }
}

/// The game's PGN with its White and Black tags set to the names the Play page
/// shows ("Test bot", "KnightLM"), instead of the provider ids the server writes.
pub fn named_pgn(lang: &str, payload: &MatchView) -> String {
    let tag = |side: &str, name: String| {
        let name = name.replace(['"', '\\'], "");
        format!("[{side} \"{name}\"]")
    };
    payload
        .pgn
        .lines()
        .map(|line| {
            if line.starts_with("[White \"") {
                tag("White", seat_name(lang, &payload.white))
            } else if line.starts_with("[Black \"") {
                tag("Black", seat_name(lang, &payload.black))
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The line under a seat's name: the engine's strength, the model's provider.
pub fn seat_detail(lang: &str, seat: &Player) -> String {
    match seat {
        Player::Engine { elo: Some(elo), .. } => {
            i18n::tf(lang, "play.engine_elo", &[("elo", elo.to_string())])
        }
        Player::Engine { elo: None, .. } => i18n::t(lang, "play.engine_full").into(),
        Player::Model { provider, .. } if provider == TEST_BOT_PROVIDER => {
            i18n::t(lang, "play.random_moves").into()
        }
        Player::Model { provider, .. } => {
            let provider = provider
                .strip_prefix("local:")
                .or_else(|| provider.strip_prefix("provider:"))
                .unwrap_or(provider);
            if provider.is_empty() {
                i18n::t(lang, "play.ai_model").into()
            } else {
                i18n::tf(lang, "play.ai_model_at", &[("provider", provider.into())])
            }
        }
        Player::Human { .. } => String::new(),
    }
}

/// The piece that stands for a seat on its player bar.
pub fn seat_piece(seat: &Player, side: Side) -> String {
    let color = match side {
        Side::White => 'w',
        Side::Black => 'b',
    };
    let piece = match seat {
        Player::Engine { .. } => 'R',
        Player::Model { .. } => 'N',
        Player::Human { .. } => 'K',
    };
    format!("{color}{piece}")
}

/// What drives the side to move, if it is not a person: the route that plays
/// its move.
pub fn machine_route(payload: &MatchView) -> Option<&'static str> {
    if payload.result.is_some() {
        return None;
    }
    match payload.seat(payload.turn) {
        Player::Engine { .. } => Some("engine-move"),
        Player::Model { .. } => Some("model-move"),
        Player::Human { .. } => None,
    }
}

pub fn is_person(seat: &Player) -> bool {
    matches!(seat, Player::Human { .. })
}

/// Both seats are people at this device.
pub fn is_local(payload: &MatchView) -> bool {
    is_person(&payload.white) && is_person(&payload.black)
}

/// The one person's side in a game against a machine, if there is one.
pub fn your_side(payload: &MatchView) -> Option<Side> {
    if is_local(payload) {
        return None;
    }
    [Side::White, Side::Black]
        .into_iter()
        .find(|side| is_person(payload.seat(*side)))
}

/// Time left on each clock at `now_ms`. The side to move is charged for the
/// time since its clock last started; the other clock is as stored.
pub fn live_clocks(payload: &MatchView, now_ms: i64) -> Option<(i64, i64)> {
    let clock = payload.clock?;
    let mut white = i64::try_from(clock.white_ms).ok()?;
    let mut black = i64::try_from(clock.black_ms).ok()?;
    if payload.result.is_none()
        && let Some(started) = clock.last_at
    {
        let spent = (now_ms - started).max(0);
        if payload.turn == Side::Black {
            black = (black - spent).max(0);
        } else {
            white = (white - spent).max(0);
        }
    }
    Some((white, black))
}

/// A running clock under this much is low: it turns red and warns once.
pub const LOW_TIME_MS: i64 = 20_000;

/// The side whose clock runs low at `now_ms`, when a person sits there.
pub fn low_clock(payload: &MatchView, now_ms: i64) -> Option<Side> {
    if payload.result.is_some() {
        return None;
    }
    let (white, black) = live_clocks(payload, now_ms)?;
    let left = match payload.turn {
        Side::White => white,
        Side::Black => black,
    };
    (left < LOW_TIME_MS && is_person(payload.seat(payload.turn))).then_some(payload.turn)
}

/// The sound a finished game ends on, from where you sit: a win or a loss
/// against a machine, and any decisive end between two people or two models
/// as a win.
pub fn end_sound(payload: &MatchView) -> Option<SoundEvent> {
    let winner = match payload.result.as_ref()?.score {
        Outcome::White => Side::White,
        Outcome::Black => Side::Black,
        Outcome::Draw => return Some(SoundEvent::Draw),
    };
    Some(match your_side(payload) {
        Some(you) if you != winner => SoundEvent::Defeat,
        _ => SoundEvent::Victory,
    })
}

/// Whether a flag at `plies` in game `id` is to be reported at `now`: not
/// while an earlier report for it is in flight or waits out its retry delay.
pub fn flag_due(flagged: Option<&(String, usize, i64)>, id: &str, plies: usize, now: i64) -> bool {
    !flagged.is_some_and(|(flagged_id, flagged_plies, not_before)| {
        flagged_id == id && *flagged_plies == plies && now < *not_before
    })
}

/// A clock as people read it: `5:00`, and tenths under ten seconds (`0:09.4`).
pub fn clock_text(ms: i64) -> String {
    let ms = ms.max(0);
    let total = ms / 1000;
    if ms < 10_000 {
        format!("0:{:02}.{}", total, (ms % 1000) / 100)
    } else if total >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total / 3600,
            (total / 60) % 60,
            total % 60
        )
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// A finished game in words: the headline ("You won", "White wins", "Draw")
/// as an i18n key, and how it ended as another.
pub fn result_keys(payload: &MatchView) -> Option<(&'static str, &'static str)> {
    let result = payload.result.as_ref()?;
    let winner = match result.score {
        Outcome::White => Some(Side::White),
        Outcome::Black => Some(Side::Black),
        Outcome::Draw => None,
    };
    let head = match (winner, your_side(payload)) {
        (None, _) => "play.result_draw",
        (Some(won), Some(you)) if won == you => "play.result_you_won",
        (Some(_), Some(_)) => "play.result_you_lost",
        (Some(Side::White), None) => "play.result_white_won",
        (Some(Side::Black), None) => "play.result_black_won",
    };
    let why = match result.termination.as_str() {
        "checkmate" => "play.by_checkmate",
        "timeout" => "play.on_time",
        "resignation" => "play.by_resignation",
        "agreement" => "play.by_agreement",
        "stalemate" => "play.by_stalemate",
        "insufficient material" => "play.by_material",
        "fifty-move rule" => "play.by_fifty",
        "max plies" => "play.by_move_limit",
        "threefold repetition" => "play.by_threefold",
        "fivefold repetition" => "play.by_fivefold",
        "illegal move" => "tour.by_illegal_move",
        "provider failure" => "tour.by_provider_failure",
        _ => "play.game_over",
    };
    Some((head, why))
}

/// Which way the board faces: your side against a machine; in a game
/// between two people, White, or the side to move when the board turns.
pub fn orientation(payload: &MatchView, turn_board: bool) -> Side {
    if let Some(side) = your_side(payload) {
        return side;
    }
    if turn_board && is_local(payload) {
        payload.turn
    } else {
        Side::White
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbc_wire::{ClockState, MatchResult, MatchState};
    use serde_json::json;

    fn payload(white: Player, black: Player) -> MatchView {
        MatchView {
            id: "m1".into(),
            tournament: false,
            state: MatchState::AwaitingWhite,
            white,
            black,
            fen: START_FEN.into(),
            turn: Side::White,
            moves: Vec::new(),
            legal_moves: Vec::new(),
            result: None,
            clock: None,
            pgn: String::new(),
            can_claim_draw: false,
            competitive: false,
            ruleset: rbc_wire::STANDARD_RULESET.into(),
        }
    }

    fn result(score: Outcome, termination: &str) -> Option<MatchResult> {
        Some(MatchResult {
            score,
            termination: termination.into(),
        })
    }

    #[test]
    fn a_person_game_seats_two_people_and_ignores_the_opponent_seat() {
        let config = match_config(
            Opponent::Person,
            engine_seat(2000),
            Side::Black,
            "5+3",
            true,
            None,
        );
        assert_eq!(config.white, person("White"));
        assert_eq!(config.black, person("Black"));
        assert!(
            !config.competitive,
            "only a game against a model is competitive"
        );
        assert_eq!(
            config.time_control,
            Some(TimeControl {
                initial_ms: 300_000,
                increment_ms: 3_000
            })
        );
    }

    #[test]
    fn you_sit_on_the_colour_you_chose() {
        let config = match_config(
            Opponent::Engine,
            engine_seat(1600),
            Side::Black,
            "none",
            false,
            None,
        );
        assert_eq!(
            config.white,
            Player::Engine {
                engine: String::new(),
                elo: Some(1600)
            }
        );
        assert_eq!(config.black, person("You"));
        assert_eq!(config.time_control, None);
        let config = match_config(
            Opponent::Ai,
            model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL),
            Side::White,
            "3+2",
            true,
            None,
        );
        assert_eq!(config.white, person("You"));
        assert_eq!(config.black, model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL));
        assert!(config.competitive);
        assert!(!config.rated, "a game with a person is never rated");
    }

    /// The fields the Play page sent when it wrote the config by hand.
    #[test]
    fn a_config_is_sent_as_the_server_reads_it() {
        let config = match_config(
            Opponent::Engine,
            engine_seat(1600),
            Side::White,
            "5+3",
            false,
            None,
        );
        let sent = serde_json::to_value(&config).unwrap();
        assert_eq!(sent["start_fen"], START_FEN);
        assert_eq!(sent["white"], json!({"kind": "human", "name": "You"}));
        assert_eq!(
            sent["black"],
            json!({"kind": "engine", "engine": "", "elo": 1600})
        );
        assert_eq!(sent["max_plies"], 300);
        assert_eq!(sent["rated"], false);
        assert_eq!(sent["competitive"], false);
        assert_eq!(
            sent["time_control"],
            json!({"initial_ms": 300_000, "increment_ms": 3_000})
        );
        assert_eq!(
            sent["watch"],
            json!({"white_reasoning": true, "black_reasoning": true})
        );
        assert_eq!(sent["ruleset"], rbc_wire::STANDARD_RULESET);
    }

    #[test]
    fn a_chess960_game_starts_from_the_numbered_position() {
        assert_eq!(chess960_fen(518), START_FEN);
        assert_eq!(
            chess960_fen(0),
            "bbqnnrkr/pppppppp/8/8/8/8/PPPPPPPP/BBQNNRKR w KQkq - 0 1"
        );
        assert_eq!(
            chess960_fen(959),
            "rkrnnqbb/pppppppp/8/8/8/8/PPPPPPPP/RKRNNQBB w KQkq - 0 1"
        );
        let config = match_config(
            Opponent::Engine,
            engine_seat(1600),
            Side::White,
            "5+3",
            false,
            Some(0),
        );
        assert_eq!(config.start_fen, chess960_fen(0));
        assert_eq!(config.ruleset, rbc_wire::CHESS960_RULESET);
    }

    #[test]
    fn two_models_play_a_rated_untimed_game_with_their_own_reasoning() {
        let white = model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL);
        let black = model_seat("local", "assistant");
        let only_white = WatchSettings {
            white_reasoning: true,
            black_reasoning: false,
        };
        let config = watch_config(white.clone(), black.clone(), only_white);
        assert_eq!((config.white, config.black), (white, black));
        assert!(config.rated);
        assert_eq!(config.time_control, None);
        assert_eq!(config.watch, only_white);
        assert_eq!(
            Opponent::from_key(Opponent::Watch.key()),
            Some(Opponent::Watch)
        );
    }

    #[test]
    fn a_model_choice_is_remembered_as_a_seat_and_read_back() {
        let runtime = Some("provider:p7");
        for key in [
            "bot",
            "lamu",
            "knightlm",
            "local:Ollama|qwen3:8b",
            "reg:provider:p2|gpt-x",
        ] {
            let seat = seat_for_key(key, runtime).expect(key);
            assert_eq!(key_for_seat(&seat, runtime), key);
        }
        assert_eq!(
            seat_for_key("reg:provider:p2|gpt-x", None),
            Some(SeatRef {
                provider: "provider:p2".into(),
                model: "gpt-x".into()
            })
        );
        // No seat can name these, so the browser's own memory keeps them.
        assert_eq!(seat_for_key("default", runtime), None);
        assert_eq!(seat_for_key("knightlm", None), None);
        assert_eq!(seat_for_key("nonsense", runtime), None);
        // KnightLM from another runtime is a registered provider like any other.
        let other = seat_for_key("knightlm", Some("provider:old")).unwrap();
        assert_eq!(key_for_seat(&other, runtime), "reg:provider:old|knightlm");
    }

    #[test]
    fn plies_are_labelled_as_the_scoresheet_numbers_them() {
        assert_eq!(move_label(1, "e4"), "1. e4");
        assert_eq!(move_label(2, "e5"), "1... e5");
        assert_eq!(move_label(13, "Nf3"), "7. Nf3");
    }

    #[test]
    fn a_game_against_a_model_has_no_clock() {
        assert_eq!(time_for(Opponent::Watch, "5+3"), "none");
        assert_eq!(time_for(Opponent::Ai, "5+3"), "none");
        assert_eq!(time_for(Opponent::Engine, "5+3"), "5+3");
        assert_eq!(time_for(Opponent::Person, "1+0"), "1+0");
    }

    #[test]
    fn engine_strength_is_clamped_to_what_stockfish_accepts() {
        let elo = |seat: Player| match seat {
            Player::Engine { elo, .. } => elo,
            _ => None,
        };
        assert_eq!(elo(engine_seat(800)), Some(ENGINE_ELO_MIN));
        assert_eq!(elo(engine_seat(9000)), Some(ENGINE_ELO_MAX));
    }

    #[test]
    fn an_unknown_time_label_means_no_clock() {
        assert_eq!(time_control("7+7"), None);
        assert_eq!(
            time_control("1+0").map(|control| control.initial_ms),
            Some(60_000)
        );
    }

    #[test]
    fn seats_have_names_people_recognise() {
        let name = |seat: Player| seat_name("en", &seat);
        let detail = |seat: Player| seat_detail("en", &seat);
        assert_eq!(name(engine_seat(1500)), "Stockfish");
        assert_eq!(detail(engine_seat(1500)), "Engine, about 1500 Elo");
        assert_eq!(
            name(model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL)),
            "Test bot"
        );
        assert_eq!(
            name(model_seat(LAMU_PROVIDER, LAMU_KNIGHTLM_MODEL)),
            "KnightLM"
        );
        assert_eq!(name(model_seat("provider:p1", "knightlm")), "KnightLM");
        assert_eq!(
            detail(model_seat("provider:openrouter", "gpt")),
            "AI model, openrouter"
        );
        assert_eq!(name(person("Black")), "Black");
        assert_eq!(name(person("Alex")), "Alex");
        assert_eq!(name(model_seat("local", "assistant")), "Default model");
        assert_eq!(name(model_seat("local:Ollama", "assistant")), "assistant");
        assert_eq!(seat_piece(&engine_seat(1500), Side::Black), "bR");
        assert_eq!(seat_piece(&person("You"), Side::White), "wK");
    }

    #[test]
    fn seats_are_named_in_the_page_language() {
        assert_eq!(seat_name("es", &person("You")), "Tú");
        assert_eq!(seat_name("es", &person("White")), "Blancas");
        assert_eq!(
            seat_name("es", &model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL)),
            "Bot de prueba"
        );
        assert_eq!(
            seat_detail("es", &engine_seat(1600)),
            "Motor, unos 1600 Elo"
        );
        assert_eq!(seat_detail("es", &model_seat("", "x")), "Modelo de IA");
    }

    #[test]
    fn the_machine_to_move_is_driven_by_its_own_route() {
        let mut game = payload(engine_seat(1500), person("You"));
        assert_eq!(machine_route(&game), Some("engine-move"));
        game.turn = Side::Black;
        assert_eq!(machine_route(&game), None);
        let mut game = payload(person("You"), model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL));
        game.turn = Side::Black;
        assert_eq!(machine_route(&game), Some("model-move"));
        game.result = result(Outcome::White, "resignation");
        assert_eq!(
            machine_route(&game),
            None,
            "nothing moves after the game ends"
        );
    }

    #[test]
    fn only_the_side_to_move_loses_time() {
        let mut game = payload(person("White"), person("Black"));
        game.clock = Some(ClockState {
            white_ms: 60_000,
            black_ms: 50_000,
            last_at: Some(1_000),
        });
        assert_eq!(live_clocks(&game, 11_000), Some((50_000, 50_000)));
        game.turn = Side::Black;
        assert_eq!(
            live_clocks(&game, 61_000),
            Some((60_000, 0)),
            "never below zero"
        );
        game.result = result(Outcome::White, "timeout");
        assert_eq!(
            live_clocks(&game, 61_000),
            Some((60_000, 50_000)),
            "a finished game stops"
        );
        game.clock = None;
        assert_eq!(live_clocks(&game, 0), None);
    }

    #[test]
    fn a_game_ends_on_the_sound_of_your_result() {
        let mut game = payload(person("You"), engine_seat(1500));
        assert_eq!(end_sound(&game), None);
        game.result = result(Outcome::Black, "checkmate");
        assert_eq!(end_sound(&game), Some(SoundEvent::Defeat));
        game.result = result(Outcome::White, "resignation");
        assert_eq!(end_sound(&game), Some(SoundEvent::Victory));
        let mut game = payload(engine_seat(1500), person("You"));
        game.result = result(Outcome::White, "timeout");
        assert_eq!(end_sound(&game), Some(SoundEvent::Defeat));
        game.result = result(Outcome::Draw, "stalemate");
        assert_eq!(end_sound(&game), Some(SoundEvent::Draw));
        let mut game = payload(person("White"), person("Black"));
        game.result = result(Outcome::Black, "resignation");
        assert_eq!(end_sound(&game), Some(SoundEvent::Victory));
    }

    #[test]
    fn a_persons_running_clock_runs_low_under_twenty_seconds() {
        let mut game = payload(person("You"), engine_seat(1500));
        game.clock = Some(ClockState {
            white_ms: 25_000,
            black_ms: 5_000,
            last_at: Some(0),
        });
        assert_eq!(low_clock(&game, 5_000), None);
        assert_eq!(low_clock(&game, 5_001), Some(Side::White));
        // The engine's clock is low too, but no person needs warning.
        game.turn = Side::Black;
        assert_eq!(low_clock(&game, 0), None);
        let mut game = payload(person("White"), person("Black"));
        game.turn = Side::Black;
        game.clock = Some(ClockState {
            white_ms: 5_000,
            black_ms: 60_000,
            last_at: Some(0),
        });
        assert_eq!(low_clock(&game, 0), None, "only the running clock");
        assert_eq!(low_clock(&game, 40_001), Some(Side::Black));
        game.result = result(Outcome::White, "timeout");
        assert_eq!(low_clock(&game, 40_001), None);
        game.clock = None;
        game.result = None;
        assert_eq!(low_clock(&game, 0), None);
    }

    #[test]
    fn a_flag_is_reported_again_until_the_game_ends() {
        let id = "m1";
        assert!(flag_due(None, id, 10, 5_000));
        // In flight: not again until it answers.
        let sent = (id.to_string(), 10, i64::MAX);
        assert!(!flag_due(Some(&sent), id, 10, 5_000));
        // It failed, or came too early: again once the delay is over.
        let retry = (id.to_string(), 10, 6_000);
        assert!(!flag_due(Some(&retry), id, 10, 5_999));
        assert!(flag_due(Some(&retry), id, 10, 6_000));
        // Another ply or another game is a new flag.
        assert!(flag_due(Some(&sent), id, 11, 5_000));
        assert!(flag_due(Some(&sent), "m2", 10, 5_000));
    }

    #[test]
    fn clocks_read_like_a_chess_clock() {
        assert_eq!(clock_text(300_000), "5:00");
        assert_eq!(clock_text(61_000), "1:01");
        assert_eq!(clock_text(9_450), "0:09.4");
        assert_eq!(clock_text(-5), "0:00.0");
        assert_eq!(clock_text(3_600_000), "1:00:00");
    }

    #[test]
    fn results_speak_to_you_against_a_machine_and_by_colour_otherwise() {
        let mut game = payload(person("You"), engine_seat(1500));
        game.result = result(Outcome::White, "checkmate");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_you_won", "play.by_checkmate"))
        );
        game.result = result(Outcome::Black, "timeout");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_you_lost", "play.on_time"))
        );
        let mut game = payload(person("White"), person("Black"));
        game.result = result(Outcome::Black, "resignation");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_black_won", "play.by_resignation"))
        );
        game.result = result(Outcome::Draw, "agreement");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_draw", "play.by_agreement"))
        );
        game.result = result(Outcome::Draw, "threefold repetition");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_draw", "play.by_threefold"))
        );
        game.result = result(Outcome::Draw, "fivefold repetition");
        assert_eq!(
            result_keys(&game),
            Some(("play.result_draw", "play.by_fivefold"))
        );
        game.result = None;
        assert_eq!(result_keys(&game), None);
    }

    #[test]
    fn the_board_faces_you_or_turns_with_the_move() {
        let game = payload(engine_seat(1500), person("You"));
        assert_eq!(orientation(&game, true), Side::Black);
        let mut local = payload(person("White"), person("Black"));
        local.turn = Side::Black;
        assert_eq!(orientation(&local, false), Side::White);
        assert_eq!(orientation(&local, true), Side::Black);
    }

    #[test]
    fn a_saved_game_carries_the_names_play_shows() {
        let pgn = "[Event \"Assistant match\"]\n[White \"You\"]\n[Black \"local:rbc-test-bot/rbc-test-bot\"]\n[Result \"0-1\"]\n\n1. e4 e5 0-1";
        let mut game = payload(person("You"), model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL));
        game.pgn = pgn.into();
        let named = named_pgn("en", &game);
        assert!(named.contains("[White \"You\"]"));
        assert!(named.contains("[Black \"Test bot\"]"));
        assert!(!named.contains("rbc-test-bot"));
        assert!(named.ends_with("1. e4 e5 0-1"), "the moves are kept");
    }
}
