//! Pure helpers for the Play screen: what a setup turns into, how seats are
//! named, how clocks read, and what a finished game says. No signals, no I/O,
//! so all of it is unit-tested on the host.

use serde_json::{Value, json};

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
/// The built-in test bot: random legal moves, always available.
pub const BOT_PROVIDER: &str = "local:rbc-test-bot";
pub const BOT_MODEL: &str = "rbc-test-bot";
/// KnightLM as served by a running LAMU.
pub const LAMU_KNIGHTLM: &str = "knightlm-smolvlm-500m";

/// Stockfish's `UCI_Elo` range; the server clamps to the same bounds.
pub const ELO_MIN: u32 = 1320;
pub const ELO_MAX: u32 = 3190;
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
}

impl Opponent {
    pub fn key(self) -> &'static str {
        match self {
            Opponent::Person => "person",
            Opponent::Engine => "engine",
            Opponent::Ai => "ai",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "person" => Some(Opponent::Person),
            "engine" => Some(Opponent::Engine),
            "ai" => Some(Opponent::Ai),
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

/// The `time_control` field of a match config, or `null` for no clock.
pub fn time_control(label: &str) -> Value {
    TIME_CONTROLS
        .iter()
        .find(|(known, _)| *known == label)
        .and_then(|(_, control)| *control)
        .map_or(Value::Null, |(minutes, increment)| {
            json!({"initial_ms": minutes * 60_000, "increment_ms": increment * 1_000})
        })
}

/// The time control a game really gets: a model's turn refuses a clock (the
/// KnightLM pilot plays untimed chess), so an AI game has none.
pub fn time_for(opponent: Opponent, label: &'static str) -> &'static str {
    if opponent == Opponent::Ai {
        "none"
    } else {
        label
    }
}

pub fn person(name: &str) -> Value {
    json!({"kind": "human", "name": name})
}

pub fn engine_seat(elo: u32) -> Value {
    json!({"kind": "engine", "engine": "", "elo": elo.clamp(ELO_MIN, ELO_MAX)})
}

pub fn model_seat(provider: &str, model: &str) -> Value {
    json!({"kind": "model", "provider": provider, "model": model})
}

/// The match config a setup describes. `you_play` is "white" or "black";
/// `opponent_seat` is the seat across from you (ignored for a person game,
/// where both seats are people named after their colours).
pub fn match_config(
    opponent: Opponent,
    opponent_seat: Value,
    you_play: &str,
    time_label: &str,
) -> Value {
    let (white, black) = match opponent {
        Opponent::Person => (person("White"), person("Black")),
        _ if you_play == "black" => (opponent_seat, person("You")),
        _ => (person("You"), opponent_seat),
    };
    json!({
        "start_fen": START_FEN,
        "white": white,
        "black": black,
        "max_plies": 300,
        "rated": false,
        "time_control": time_control(time_label),
        "watch": {"white_reasoning": true, "black_reasoning": true},
    })
}

/// A seat's name on a player bar.
pub fn seat_name(seat: &Value) -> String {
    if seat["provider"] == "local:LAMU" && seat["model"] == LAMU_KNIGHTLM {
        return "KnightLM".into();
    }
    match seat["kind"].as_str() {
        Some("human") => seat["name"].as_str().unwrap_or("You").to_string(),
        Some("engine") => {
            let name = seat["engine"].as_str().filter(|n| !n.trim().is_empty());
            name.unwrap_or("Stockfish").to_string()
        }
        Some("model") if seat["provider"] == BOT_PROVIDER => "Test bot".into(),
        Some("model") if seat["model"] == "knightlm" => "KnightLM".into(),
        // The endpoint set in Settings is addressed as local/assistant.
        Some("model") if seat["provider"] == "local" && seat["model"] == "assistant" => {
            "Default model".into()
        }
        Some("model") => seat["model"].as_str().unwrap_or("Model").to_string(),
        _ => "-".into(),
    }
}

/// The game's PGN with its White and Black tags set to the names the Play page
/// shows ("Test bot", "KnightLM"), instead of the provider ids the server writes.
pub fn named_pgn(payload: &Value) -> String {
    let tag = |side: &str, name: String| {
        let name = name.replace(['"', '\\'], "");
        format!("[{side} \"{name}\"]")
    };
    let pgn = payload["pgn"].as_str().unwrap_or("");
    pgn.lines()
        .map(|line| {
            if line.starts_with("[White \"") {
                tag("White", seat_name(&payload["white"]))
            } else if line.starts_with("[Black \"") {
                tag("Black", seat_name(&payload["black"]))
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The line under a seat's name: the engine's strength, the model's provider.
pub fn seat_detail(seat: &Value) -> String {
    match seat["kind"].as_str() {
        Some("engine") => match seat["elo"].as_u64() {
            Some(elo) => format!("Engine, about {elo} Elo"),
            None => "Engine, full strength".into(),
        },
        Some("model") if seat["provider"] == BOT_PROVIDER => "Random legal moves".into(),
        Some("model") => {
            let provider = seat["provider"].as_str().unwrap_or("");
            let provider = provider
                .strip_prefix("local:")
                .or_else(|| provider.strip_prefix("provider:"))
                .unwrap_or(provider);
            if provider.is_empty() {
                "AI model".into()
            } else {
                format!("AI model, {provider}")
            }
        }
        _ => String::new(),
    }
}

/// The piece that stands for a seat on its player bar.
pub fn seat_piece(seat: &Value, color: &str) -> String {
    let side = if color == "black" { 'b' } else { 'w' };
    let piece = match seat["kind"].as_str() {
        Some("engine") => 'R',
        Some("model") => 'N',
        _ => 'K',
    };
    format!("{side}{piece}")
}

/// What drives the side to move, if it is not a person: the route that plays
/// its move.
pub fn machine_route(payload: &Value) -> Option<&'static str> {
    if !payload["result"].is_null() {
        return None;
    }
    let turn = payload["turn"].as_str()?;
    match payload[turn]["kind"].as_str()? {
        "engine" => Some("engine-move"),
        "model" => Some("model-move"),
        _ => None,
    }
}

/// Both seats are people at this device.
pub fn is_local(payload: &Value) -> bool {
    payload["white"]["kind"] == "human" && payload["black"]["kind"] == "human"
}

/// The one person's colour in a game against a machine, if there is one.
pub fn your_color(payload: &Value) -> Option<&'static str> {
    if is_local(payload) {
        return None;
    }
    ["white", "black"]
        .into_iter()
        .find(|color| payload[*color]["kind"] == "human")
}

/// Time left on each clock at `now_ms`. The side to move is charged for the
/// time since its clock last started; the other clock is as stored.
pub fn live_clocks(payload: &Value, now_ms: i64) -> Option<(i64, i64)> {
    let clock = payload.get("clock").filter(|clock| clock.is_object())?;
    let mut white = clock["white_ms"].as_i64()?;
    let mut black = clock["black_ms"].as_i64()?;
    if payload["result"].is_null()
        && let Some(started) = clock["last_at"].as_i64()
    {
        let spent = (now_ms - started).max(0);
        if payload["turn"] == "black" {
            black = (black - spent).max(0);
        } else {
            white = (white - spent).max(0);
        }
    }
    Some((white, black))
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
pub fn result_keys(payload: &Value) -> Option<(&'static str, &'static str)> {
    let result = payload.get("result").filter(|result| !result.is_null())?;
    let score = result["score"].as_str().unwrap_or("");
    let winner = match score {
        "1-0" => Some("white"),
        "0-1" => Some("black"),
        _ => None,
    };
    let head = match (winner, your_color(payload)) {
        (None, _) if score == "1/2-1/2" => "play.result_draw",
        (None, _) => "play.result_over",
        (Some(won), Some(you)) if won == you => "play.result_you_won",
        (Some(_), Some(_)) => "play.result_you_lost",
        (Some("white"), None) => "play.result_white_won",
        (Some(_), None) => "play.result_black_won",
    };
    let why = match result["termination"].as_str().unwrap_or("") {
        "checkmate" => "play.by_checkmate",
        "timeout" => "play.on_time",
        "resignation" => "play.by_resignation",
        "agreement" => "play.by_agreement",
        "stalemate" => "play.by_stalemate",
        "insufficient material" => "play.by_material",
        "fifty-move rule" => "play.by_fifty",
        "max plies" => "play.by_move_limit",
        _ => "play.game_over",
    };
    Some((head, why))
}

/// Which way the board faces: your colour against a machine; in a game
/// between two people, white, or the side to move when the board turns.
pub fn orientation(payload: &Value, turn_board: bool) -> &'static str {
    if let Some(color) = your_color(payload) {
        return color;
    }
    if turn_board && is_local(payload) && payload["turn"] == "black" {
        "black"
    } else {
        "white"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(white: Value, black: Value) -> Value {
        json!({"white": white, "black": black, "turn": "white", "result": null})
    }

    #[test]
    fn a_person_game_seats_two_people_and_ignores_the_opponent_seat() {
        let config = match_config(Opponent::Person, engine_seat(2000), "black", "5+3");
        assert_eq!(config["white"], person("White"));
        assert_eq!(config["black"], person("Black"));
        assert_eq!(
            config["time_control"],
            json!({"initial_ms": 300_000, "increment_ms": 3_000})
        );
    }

    #[test]
    fn you_sit_on_the_colour_you_chose() {
        let config = match_config(Opponent::Engine, engine_seat(1600), "black", "none");
        assert_eq!(config["white"]["kind"], "engine");
        assert_eq!(config["white"]["elo"], 1600);
        assert_eq!(config["black"], person("You"));
        assert!(config["time_control"].is_null());
        let config = match_config(
            Opponent::Ai,
            model_seat(BOT_PROVIDER, BOT_MODEL),
            "white",
            "3+2",
        );
        assert_eq!(config["white"], person("You"));
        assert_eq!(config["black"]["provider"], BOT_PROVIDER);
    }

    #[test]
    fn a_game_against_a_model_has_no_clock() {
        assert_eq!(time_for(Opponent::Ai, "5+3"), "none");
        assert_eq!(time_for(Opponent::Engine, "5+3"), "5+3");
        assert_eq!(time_for(Opponent::Person, "1+0"), "1+0");
    }

    #[test]
    fn engine_strength_is_clamped_to_what_stockfish_accepts() {
        assert_eq!(engine_seat(800)["elo"], ELO_MIN);
        assert_eq!(engine_seat(9000)["elo"], ELO_MAX);
    }

    #[test]
    fn an_unknown_time_label_means_no_clock() {
        assert!(time_control("7+7").is_null());
        assert_eq!(time_control("1+0")["initial_ms"], 60_000);
    }

    #[test]
    fn seats_have_names_people_recognise() {
        assert_eq!(seat_name(&engine_seat(1500)), "Stockfish");
        assert_eq!(seat_detail(&engine_seat(1500)), "Engine, about 1500 Elo");
        assert_eq!(seat_name(&model_seat(BOT_PROVIDER, BOT_MODEL)), "Test bot");
        assert_eq!(
            seat_name(&model_seat("local:LAMU", LAMU_KNIGHTLM)),
            "KnightLM"
        );
        assert_eq!(
            seat_name(&model_seat("provider:p1", "knightlm")),
            "KnightLM"
        );
        assert_eq!(
            seat_detail(&model_seat("provider:openrouter", "gpt")),
            "AI model, openrouter"
        );
        assert_eq!(seat_name(&person("Black")), "Black");
        assert_eq!(
            seat_name(&model_seat("local", "assistant")),
            "Default model"
        );
        assert_eq!(
            seat_name(&model_seat("local:Ollama", "assistant")),
            "assistant"
        );
        assert_eq!(seat_piece(&engine_seat(1500), "black"), "bR");
        assert_eq!(seat_piece(&person("You"), "white"), "wK");
    }

    #[test]
    fn the_machine_to_move_is_driven_by_its_own_route() {
        let mut game = payload(engine_seat(1500), person("You"));
        assert_eq!(machine_route(&game), Some("engine-move"));
        game["turn"] = json!("black");
        assert_eq!(machine_route(&game), None);
        let mut game = payload(person("You"), model_seat(BOT_PROVIDER, BOT_MODEL));
        game["turn"] = json!("black");
        assert_eq!(machine_route(&game), Some("model-move"));
        game["result"] = json!({"score": "1-0", "termination": "resignation"});
        assert_eq!(
            machine_route(&game),
            None,
            "nothing moves after the game ends"
        );
    }

    #[test]
    fn only_the_side_to_move_loses_time() {
        let mut game = payload(person("White"), person("Black"));
        game["clock"] = json!({"white_ms": 60_000, "black_ms": 50_000, "last_at": 1_000});
        assert_eq!(live_clocks(&game, 11_000), Some((50_000, 50_000)));
        game["turn"] = json!("black");
        assert_eq!(
            live_clocks(&game, 61_000),
            Some((60_000, 0)),
            "never below zero"
        );
        game["result"] = json!({"score": "1-0"});
        assert_eq!(
            live_clocks(&game, 61_000),
            Some((60_000, 50_000)),
            "a finished game stops"
        );
        game["clock"] = Value::Null;
        assert_eq!(live_clocks(&game, 0), None);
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
        game["result"] = json!({"score": "1-0", "termination": "checkmate"});
        assert_eq!(
            result_keys(&game),
            Some(("play.result_you_won", "play.by_checkmate"))
        );
        game["result"] = json!({"score": "0-1", "termination": "timeout"});
        assert_eq!(
            result_keys(&game),
            Some(("play.result_you_lost", "play.on_time"))
        );
        let mut game = payload(person("White"), person("Black"));
        game["result"] = json!({"score": "0-1", "termination": "resignation"});
        assert_eq!(
            result_keys(&game),
            Some(("play.result_black_won", "play.by_resignation"))
        );
        game["result"] = json!({"score": "1/2-1/2", "termination": "agreement"});
        assert_eq!(
            result_keys(&game),
            Some(("play.result_draw", "play.by_agreement"))
        );
        game["result"] = Value::Null;
        assert_eq!(result_keys(&game), None);
    }

    #[test]
    fn the_board_faces_you_or_turns_with_the_move() {
        let game = payload(engine_seat(1500), person("You"));
        assert_eq!(orientation(&game, true), "black");
        let mut local = payload(person("White"), person("Black"));
        local["turn"] = json!("black");
        assert_eq!(orientation(&local, false), "white");
        assert_eq!(orientation(&local, true), "black");
    }

    #[test]
    fn a_saved_game_carries_the_names_play_shows() {
        let pgn = "[Event \"Assistant match\"]\n[White \"You\"]\n[Black \"local:rbc-test-bot/rbc-test-bot\"]\n[Result \"0-1\"]\n\n1. e4 e5 0-1";
        let payload = json!({"white": person("You"), "black": model_seat(BOT_PROVIDER, BOT_MODEL), "pgn": pgn});
        let named = named_pgn(&payload);
        assert!(named.contains("[White \"You\"]"));
        assert!(named.contains("[Black \"Test bot\"]"));
        assert!(!named.contains("rbc-test-bot"));
        assert!(named.ends_with("1. e4 e5 0-1"), "the moves are kept");
    }
}
