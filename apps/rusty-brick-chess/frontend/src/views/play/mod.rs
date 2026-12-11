//! The Play screen. The board is the hero, with a player bar and clock above
//! and below it; one panel beside it goes from setting up a game, to the game
//! (moves, actions, chat), to the result.
//!
//! The opponent is a person at this device, an engine at a chosen strength, or
//! an AI model. Every game goes through the match routes (`/api/ai/matches/...`);
//! `seats` holds the pure parts (configs, names, clocks, results).

mod knightlm;
pub mod seats;

use crate::latest::{spawn_detached, spawn_in_view};
use leptos::prelude::*;
use serde_json::{Value, json};

use crate::ai_api;
use crate::api as db_api;
use crate::board::Board;
use crate::i18n;
use crate::views::AppCtx;
use knightlm::{Runtime, plain};
use seats::*;

const SETUP_KEY: &str = "rbc.play.setup";

fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// The choices on the setup panel. They are remembered between visits.
#[derive(Clone, Copy)]
struct Setup {
    opponent: RwSignal<Opponent>,
    elo: RwSignal<u32>,
    time: RwSignal<&'static str>,
    /// "white", "random" or "black".
    color: RwSignal<&'static str>,
    /// In a game between two people, turn the board to face the side to move.
    turn_board: RwSignal<bool>,
    /// The AI model, as a key from `Models::ai_options`.
    ai: RwSignal<String>,
    /// The AI model was chosen by the person (not defaulted).
    ai_chosen: RwSignal<bool>,
}

impl Setup {
    fn load() -> Self {
        let stored = crate::store::get_json::<Value>(SETUP_KEY).unwrap_or(Value::Null);
        let time = stored["time"].as_str().unwrap_or("5+3");
        let time = TIME_CONTROLS
            .iter()
            .find(|(label, _)| *label == time)
            .map_or("5+3", |(label, _)| *label);
        let color = match stored["color"].as_str() {
            Some("black") => "black",
            Some("random") => "random",
            _ => "white",
        };
        Self {
            opponent: RwSignal::new(
                stored["opponent"]
                    .as_str()
                    .and_then(Opponent::from_key)
                    .unwrap_or(Opponent::Engine),
            ),
            elo: RwSignal::new(
                stored["elo"]
                    .as_u64()
                    .map_or(ELO_DEFAULT, |elo| elo as u32)
                    .clamp(ELO_MIN, ELO_MAX),
            ),
            time: RwSignal::new(time),
            color: RwSignal::new(color),
            turn_board: RwSignal::new(stored["turn_board"].as_bool().unwrap_or(false)),
            ai: RwSignal::new(stored["ai"].as_str().unwrap_or("bot").to_string()),
            ai_chosen: RwSignal::new(stored["ai"].is_string()),
        }
    }

    fn save(self) {
        let value = json!({
            "opponent": self.opponent.get_untracked().key(),
            "elo": self.elo.get_untracked(),
            "time": self.time.get_untracked(),
            "color": self.color.get_untracked(),
            "turn_board": self.turn_board.get_untracked(),
            "ai": self.ai_chosen.get_untracked().then(|| self.ai.get_untracked()),
        });
        crate::store::set(SETUP_KEY, &value.to_string());
    }

    /// Your colour for the next game; "random" is decided here.
    fn your_color(self) -> &'static str {
        match self.color.get_untracked() {
            "random" if js_sys::Math::random() < 0.5 => "black",
            "random" => "white",
            color => color,
        }
    }
}

/// The models on offer, and how an AI game talks.
#[derive(Clone, Copy)]
struct Models {
    /// Models of responding local endpoints: (endpoint label, model).
    local: RwSignal<Vec<(String, String)>>,
    /// Models of registered providers: (provider reference, provider label, model).
    registered: RwSignal<Vec<(String, String, String)>>,
    lamu_up: RwSignal<bool>,
    scanning: RwSignal<bool>,
    runtime: Runtime,
    /// Chat on is a coach turn (the model may talk and draw on the board).
    chat_on: RwSignal<bool>,
    /// The coach model as (provider, model); None is the opponent itself.
    coach: RwSignal<Option<(String, String)>>,
    thinking: RwSignal<bool>,
    samples: RwSignal<u8>,
    temperature: RwSignal<f32>,
    lamu_status: RwSignal<String>,
}

impl Models {
    fn new() -> Self {
        Self {
            local: RwSignal::new(Vec::new()),
            registered: RwSignal::new(Vec::new()),
            lamu_up: RwSignal::new(false),
            scanning: RwSignal::new(false),
            runtime: Runtime::new(),
            chat_on: RwSignal::new(true),
            coach: RwSignal::new(None),
            thinking: RwSignal::new(false),
            samples: RwSignal::new(5),
            temperature: RwSignal::new(0.6),
            lamu_status: RwSignal::new(String::new()),
        }
    }

    fn scan(self) {
        self.scanning.set(true);
        // Outlives the view: `scanning` is Play's, but the Scan button sits in a panel that
        // is rebuilt when the opponent or the game changes; cancelled with that panel, the
        // scan would leave `scanning` set and the button disabled.
        spawn_detached(async move {
            if let Ok(endpoints) = db_api::scan_local_providers().await {
                let responding: Vec<_> = endpoints.into_iter().filter(|e| e.responding).collect();
                self.lamu_up
                    .set(responding.iter().any(|endpoint| endpoint.label == "LAMU"));
                self.local.set(
                    responding
                        .into_iter()
                        .flat_map(|endpoint| {
                            let label = endpoint.label;
                            endpoint
                                .models
                                .into_iter()
                                .map(move |model| (label.clone(), model))
                        })
                        .filter(|(label, model)| label != "LAMU" || model != LAMU_KNIGHTLM)
                        .collect(),
                );
            }
            self.scanning.set(false);
        });
    }

    fn load(self) {
        self.scan();
        spawn_in_view(async move {
            if let Ok(list) = db_api::list_providers().await {
                self.registered.set(
                    list.into_iter()
                        .flat_map(|provider| {
                            let reference = format!("provider:{}", provider.id);
                            let label = provider.label;
                            provider
                                .models
                                .into_iter()
                                .map(move |model| (reference.clone(), label.clone(), model.id))
                        })
                        .collect(),
                );
            }
            if let Ok((chat, coach)) = db_api::load_chat_seats().await {
                if let Some(chat) = chat {
                    self.chat_on.set(chat);
                }
                // A pick made while the seats loaded wins.
                if self.coach.get_untracked().is_none() {
                    self.coach.set(coach);
                }
            }
        });
    }

    /// The AI opponents on offer: (key, label).
    fn ai_options(self, default_model: &str) -> Vec<(String, String)> {
        let mut options = vec![
            ("knightlm".to_string(), "KnightLM".to_string()),
            ("bot".to_string(), "Test bot (random moves)".to_string()),
        ];
        if self.lamu_up.get() {
            options.push(("lamu".into(), "KnightLM on LAMU".into()));
        }
        if !default_model.trim().is_empty() {
            options.push((
                "default".into(),
                format!("{} (default)", default_model.trim()),
            ));
        }
        for (label, model) in self.local.get() {
            options.push((
                format!("local:{label}|{model}"),
                format!("{model} ({label})"),
            ));
        }
        for (reference, label, model) in self.registered.get() {
            options.push((
                format!("reg:{reference}|{model}"),
                format!("{model} ({label})"),
            ));
        }
        options
    }

    /// The coach models offered: every local model, then every registered one.
    fn coach_options(self) -> Vec<(String, String)> {
        let mut options: Vec<(String, String)> = self
            .local
            .get()
            .into_iter()
            .map(|(label, model)| (format!("local:{label}"), model))
            .collect();
        options.extend(
            self.registered
                .get()
                .into_iter()
                .map(|(reference, _, model)| (reference, model)),
        );
        options
    }

    /// The coach a turn uses: the one chosen, while it is on offer (the coach
    /// list shows "same as opponent" otherwise).
    fn coach_seat(self) -> Option<(String, String)> {
        self.coach
            .get_untracked()
            .filter(|coach| self.coach_options().contains(coach))
    }

    fn save_chat(self) {
        let (chat, coach) = (self.chat_on.get_untracked(), self.coach.get_untracked());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            if let Err(error) = db_api::save_chat_seats(chat, coach).await {
                let _ = self.lamu_status.try_set(plain(&error));
            }
        });
    }

    /// The options a model turn sends with it.
    fn turn_options(self, chat: &(Option<String>, Vec<Value>)) -> Value {
        json!({
            "thinking": self.thinking.get_untracked(),
            "knightlm_samples": self.samples.get_untracked(),
            "knightlm_temperature": self.temperature.get_untracked(),
            "chat": self.chat_on.get_untracked(),
            "coach": self.coach_seat().map(|(provider, model)| json!({"provider": provider, "model": model})),
            "summary": chat.0,
            "history": chat.1,
        })
    }

    fn manage_lamu(self, action: &'static str) {
        self.lamu_status.set(if action == "load" {
            format!("Loading {LAMU_KNIGHTLM}…")
        } else {
            format!("Unloading {LAMU_KNIGHTLM}…")
        });
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::manage_lamu_model(action, LAMU_KNIGHTLM).await {
                Ok(()) if action == "load" => {
                    self.lamu_status.set(format!("{LAMU_KNIGHTLM} is loaded"));
                    self.scan();
                }
                Ok(()) => self.lamu_status.set(format!("{LAMU_KNIGHTLM} is unloaded")),
                Err(error) => self.lamu_status.set(plain(&error)),
            }
        });
    }

    /// The seat for an AI key, starting or loading the model if it needs it.
    async fn seat_for(self, key: &str, default_model: &str, lang: &str) -> Result<Value, String> {
        match key {
            "bot" => Ok(model_seat(BOT_PROVIDER, BOT_MODEL)),
            "knightlm" => {
                let provider = self.runtime.start(lang).await?;
                Ok(model_seat(&provider, "knightlm"))
            }
            "lamu" => {
                ai_api::manage_lamu_model("load", LAMU_KNIGHTLM).await?;
                Ok(model_seat("local:LAMU", LAMU_KNIGHTLM))
            }
            "default" if !default_model.trim().is_empty() => Ok(model_seat("local", "assistant")),
            other => {
                let (provider, model) = if let Some(rest) = other.strip_prefix("local:") {
                    let (label, model) = rest.split_once('|').ok_or("unknown model")?;
                    (format!("local:{label}"), model.to_string())
                } else if let Some(rest) = other.strip_prefix("reg:") {
                    let (reference, model) = rest.split_once('|').ok_or("unknown model")?;
                    (reference.to_string(), model.to_string())
                } else {
                    return Err("Choose a model first.".into());
                };
                Ok(model_seat(&provider, &model))
            }
        }
    }
}

/// The game on the board, and everything that changes it.
#[derive(Clone, Copy)]
struct Play {
    ctx: AppCtx,
    /// Current while the Play view exists; async work checks it before
    /// touching the view again (its signals are gone once you leave).
    alive: crate::latest::Ticket,
    language: RwSignal<String>,
    setup: Setup,
    models: Models,
    selected: RwSignal<Option<String>>,
    detail: RwSignal<Option<Value>>,
    matches: RwSignal<Vec<Value>>,
    busy: RwSignal<bool>,
    message: RwSignal<String>,
    /// After a model failed: offer the test bot instead.
    offer_bot: RwSignal<bool>,
    /// The config of the game on the board, for a rematch.
    last_config: RwSignal<Option<Value>>,
    replay_ply: RwSignal<Option<usize>>,
    vote: RwSignal<Option<Value>>,
    chat_log: RwSignal<Vec<(String, String)>>,
    /// The chat as the server rolled it: the summary and the recent messages.
    chat_ctx: RwSignal<(Option<String>, Vec<Value>)>,
    chat_input: RwSignal<String>,
    coach_marks: RwSignal<Vec<brick_chess::Shape>>,
    coach_ply: RwSignal<Option<(usize, String)>>,
    /// A move queued (UCI) while the machine thinks; played on your turn if legal.
    premove: RwSignal<Vec<String>>,
    /// Your move (UCI) on its way to the server. The board shows it played and
    /// takes premoves meanwhile, as it does while the machine thinks.
    sending: RwSignal<Option<String>>,
    /// Arrows and marked squares you drew on the board (right button).
    marks: RwSignal<Vec<brick_chess::Shape>>,
    saved: RwSignal<bool>,
    /// The Library game this one was saved as, so saving again adds no copy.
    saved_id: RwSignal<Option<i64>>,
    /// A save on its way: another waits for it instead of importing twice.
    saving: RwSignal<bool>,
    /// The game this page last showed in progress. Only a game seen to finish
    /// here is saved by itself; reopening an old one does not import it again.
    live: RwSignal<Option<String>>,
    /// Wall-clock time, refreshed while a timed game runs.
    now: RwSignal<i64>,
    /// The game and ply a timeout was reported for, and the time (ms) before
    /// which it is not reported again.
    flagged: RwSignal<Option<(String, usize, i64)>>,
}

impl Play {
    fn id(self) -> Option<String> {
        self.selected.get_untracked()
    }

    fn reload_list(self) {
        spawn_in_view(async move {
            if let Ok(list) = ai_api::list_ai_matches().await {
                self.matches.set(list);
            }
        });
    }

    /// Whether the game `id` is still the one on the board.
    fn on_board(self, id: &str) -> bool {
        self.id().as_deref() == Some(id)
    }

    /// Show a payload if it is still the game on the board.
    fn show(self, id: &str, payload: Value) {
        if self.on_board(id) && payload.get("id").is_some() {
            self.detail.set(Some(payload));
        }
    }

    fn load_detail(self, id: String) {
        spawn_in_view(async move {
            match ai_api::get_ai_match(&id).await {
                Ok(value) => self.show(&id, value),
                Err(error) => {
                    if self.on_board(&id) {
                        self.message.set(plain(&error));
                    }
                }
            }
        });
    }

    fn clear_game_state(self) {
        self.replay_ply.set(None);
        self.premove.set(Vec::new());
        self.marks.set(Vec::new());
        self.vote.set(None);
        self.chat_log.set(Vec::new());
        self.chat_ctx.set((None, Vec::new()));
        self.coach_marks.set(Vec::new());
        self.coach_ply.set(None);
        self.saved.set(false);
        self.saved_id.set(None);
        self.message.set(String::new());
        self.offer_bot.set(false);
    }

    fn set_chat(self, chat: &Value) {
        if chat.is_null() {
            return;
        }
        self.chat_ctx.set((
            chat["summary"].as_str().map(str::to_owned),
            chat["recent"].as_array().cloned().unwrap_or_default(),
        ));
    }

    /// What a model turn brings back: the marks and pointer the coach drew,
    /// its remark for the chat, and the chat as the server rolled it.
    fn apply_turn(self, reply: &Value) {
        let tools = &reply["tools"];
        self.coach_marks
            .set(crate::board::shapes_from_coach_marks(&tools["marks"]));
        self.coach_ply
            .set(crate::board::coach_pointer(&tools["ui"]));
        if let Some(text) = tools["reply"].as_str().filter(|t| !t.trim().is_empty()) {
            self.chat_log
                .update(|log| log.push(("assistant".into(), text.to_string())));
        }
        self.set_chat(&reply["chat"]);
        self.vote.set(
            reply
                .get("knightlm_vote")
                .filter(|vote| !vote.is_null())
                .cloned(),
        );
    }

    /// Play the machine's moves while it is a machine's turn in a game against
    /// one person. Watched games (two models) are stepped by hand instead.
    async fn drive(self, id: String) {
        loop {
            if !self.alive.current() {
                return;
            }
            let Some(payload) = self.detail.get_untracked() else {
                return;
            };
            if payload["id"].as_str() != Some(id.as_str()) || your_color(&payload).is_none() {
                return;
            }
            let Some(route) = machine_route(&payload) else {
                return;
            };
            self.busy.set(true);
            let body = if route == "model-move" {
                self.models.turn_options(&self.chat_ctx.get_untracked())
            } else {
                json!({})
            };
            let reply = ai_api::match_action(&id, route, body).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            // Another game (or the setup) is on the board now: this answer is not its.
            if !self.on_board(&id) {
                return;
            }
            match reply {
                Ok(reply) => {
                    if route == "model-move" {
                        self.apply_turn(&reply);
                    }
                    let next = reply.get("match").cloned().unwrap_or(reply);
                    if next.get("id").is_none() {
                        return;
                    }
                    self.show(&id, next);
                }
                Err(error) => {
                    let turn = payload["turn"].as_str().unwrap_or("white");
                    let bot = payload[turn]["provider"] == BOT_PROVIDER;
                    self.message.set(plain(&error));
                    self.offer_bot.set(route == "model-move" && !bot);
                    return;
                }
            }
        }
    }

    fn create(self, config: Value) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.clear_game_state();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let created = ai_api::create_ai_match(config.clone()).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            match created {
                Ok(value) => {
                    let Some(id) = value["id"].as_str().map(str::to_owned) else {
                        self.message.set("The game could not be created.".into());
                        return;
                    };
                    self.last_config.set(Some(config));
                    self.selected.set(Some(id.clone()));
                    self.detail.set(Some(value));
                    self.reload_list();
                    self.drive(id).await;
                }
                Err(error) => self.message.set(plain(&error)),
            }
        });
    }

    /// Start the game the setup panel describes.
    fn start(self) {
        if self.busy.get_untracked() {
            return;
        }
        let opponent = self.setup.opponent.get_untracked();
        let you = self.setup.your_color();
        let time = time_for(opponent, self.setup.time.get_untracked());
        self.setup.save();
        match opponent {
            Opponent::Person => self.create(match_config(opponent, Value::Null, you, time)),
            Opponent::Engine => {
                let seat = engine_seat(self.setup.elo.get_untracked());
                self.create(match_config(opponent, seat, you, time));
            }
            Opponent::Ai => {
                let key = self.setup.ai.get_untracked();
                let default_model = self.ctx.state.settings_model.get_untracked();
                let lang = self.language.get_untracked();
                self.busy.set(true);
                self.message.set(String::new());
                // Outlives the view: "Use the test bot" starts a game and is removed by its own
                // click, which would cancel the start and leave Play busy for good.
                spawn_detached(async move {
                    let seat = self.models.seat_for(&key, &default_model, &lang).await;
                    if !self.alive.current() {
                        return;
                    }
                    self.busy.set(false);
                    match seat {
                        Ok(seat) => self.create(match_config(opponent, seat, you, time)),
                        Err(error) => {
                            self.message.set(plain(&error));
                            self.offer_bot.set(key != "bot");
                        }
                    }
                });
            }
        }
    }

    /// Two models play each other; the game is stepped by hand.
    fn watch(self) {
        if self.busy.get_untracked() {
            return;
        }
        let key = self.setup.ai.get_untracked();
        let default_model = self.ctx.state.settings_model.get_untracked();
        let lang = self.language.get_untracked();
        self.busy.set(true);
        self.message.set(String::new());
        // Outlives the view: as in `start`, the setup panel that holds the
        // button may be rebuilt while the model starts, which would cancel this
        // and leave Play busy for good.
        spawn_detached(async move {
            let seat = self.models.seat_for(&key, &default_model, &lang).await;
            if !self.alive.current() {
                return;
            }
            // Back to idle first: `create` does nothing while Play is busy.
            self.busy.set(false);
            match seat {
                Ok(seat) => {
                    let mut config = match_config(Opponent::Ai, seat.clone(), "white", "none");
                    config["white"] = seat;
                    self.create(config);
                }
                Err(error) => self.message.set(plain(&error)),
            }
        });
    }

    fn play_move(self, uci: String) {
        let Some(id) = self.id() else { return };
        self.replay_ply.set(None);
        self.busy.set(true);
        self.sending.set(Some(uci.clone()));
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_action(&id, "move", json!({"mv": uci})).await;
            if !self.alive.current() {
                return;
            }
            self.sending.set(None);
            self.busy.set(false);
            match reply {
                Ok(value) => {
                    self.show(&id, value.get("match").cloned().unwrap_or(value));
                    self.reload_list();
                    self.drive(id).await;
                }
                Err(error) => {
                    self.message.set(plain(&error));
                    self.load_detail(id);
                }
            }
        });
    }

    /// An action that changes the game: resign, draw, watch steps.
    fn act(self, action: &'static str, body: Value) {
        let Some(id) = self.id() else { return };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_action(&id, action, body).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            let current = self.on_board(&id);
            match reply {
                Ok(value) => {
                    if action == "watch/step" && current {
                        self.apply_turn(&value);
                    }
                    match value.get("match").cloned().unwrap_or(value) {
                        next if next.get("id").is_some() => self.show(&id, next),
                        _ => self.load_detail(id),
                    }
                    self.reload_list();
                }
                Err(error) => {
                    if current {
                        self.message.set(plain(&error));
                    }
                }
            }
        });
    }

    /// Take back your last move. Against a machine on your turn, its reply
    /// goes too, so it is your move again.
    fn takeback(self) {
        let Some(id) = self.id() else { return };
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let plies = payload["moves"].as_array().map_or(0, Vec::len);
        let twice = your_color(&payload).is_some_and(|you| payload["turn"] == you) && plies >= 2;
        self.busy.set(true);
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let mut last = None;
            for _ in 0..if twice { 2 } else { 1 } {
                let reply = ai_api::match_action(&id, "takeback", json!({})).await;
                if !self.alive.current() {
                    return;
                }
                match reply {
                    Ok(value) => last = value.get("match").cloned(),
                    Err(error) => {
                        self.message.set(plain(&error));
                        break;
                    }
                }
            }
            self.busy.set(false);
            match last {
                Some(next) => self.show(&id, next),
                None => self.load_detail(id),
            }
        });
    }

    fn resign(self) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let color = match your_color(&payload) {
            Some(color) => color.to_string(),
            None => payload["turn"].as_str().unwrap_or("white").to_string(),
        };
        self.act("resign", json!({ "color": color }));
    }

    /// The same opponent again. Against a machine, colours swap.
    fn rematch(self) {
        let config = self.last_config.get_untracked().or_else(|| {
            let id = self.id()?;
            self.matches.with_untracked(|rows| {
                rows.iter()
                    .find(|row| row["id"].as_str() == Some(id.as_str()))
                    .and_then(|row| row["config_json"].as_str())
                    .and_then(|json| serde_json::from_str::<Value>(json).ok())
            })
        });
        let Some(mut config) = config else {
            self.message.set("This game has no stored setup.".into());
            return;
        };
        let one_person =
            (config["white"]["kind"] == "human") != (config["black"]["kind"] == "human");
        if one_person {
            let white = config["white"].take();
            config["white"] = config["black"].take();
            config["black"] = white;
        }
        self.create(config);
    }

    fn new_game(self) {
        self.selected.set(None);
        self.detail.set(None);
        self.last_config.set(None);
        self.clear_game_state();
    }

    /// Put the game in the library (once), then go where `then` says.
    fn save(self, then: Then) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let pgn = named_pgn(&payload);
        let ply = self
            .replay_ply
            .get_untracked()
            .unwrap_or_else(|| payload["moves"].as_array().map_or(0, Vec::len));
        let ctx = self.ctx;
        let lang = self.language.get_untracked();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            // Saving finishes after you leave Play, so reads here may find the
            // view's signals gone: try_ reads, and writes to gone signals are
            // dropped.
            while self.saving.try_get_untracked().unwrap_or(false) {
                gloo_timers::future::TimeoutFuture::new(100).await;
            }
            let id = match self.saved_id.try_get_untracked().flatten() {
                Some(id) => id,
                None => {
                    self.saving.set(true);
                    let imported = db_api::import_pgn_ids(&pgn).await;
                    self.saving.set(false);
                    match imported {
                        Ok(ids) if ids.is_empty() => {
                            self.message.set("Nothing was saved.".into());
                            return;
                        }
                        Ok(ids) => ids[0],
                        Err(error) => {
                            self.message.set(plain(&error));
                            return;
                        }
                    }
                }
            };
            self.saved.set(true);
            self.saved_id.set(Some(id));
            if then == Then::Stay {
                return;
            }
            match db_api::get_game_summary(id).await {
                Ok(game) if then == Then::Review => {
                    let title = crate::views::review::review_title(&lang, &game.white, &game.black);
                    ctx.open_review.run((id, title));
                }
                Ok(game) => ctx.open_game_at.run((game, ply)),
                Err(error) => self.message.set(plain(&error)),
            }
        });
    }

    fn send_chat(self) {
        let text = self.chat_input.get_untracked().trim().to_string();
        let Some(id) = self.id() else { return };
        if text.is_empty() || self.busy.get_untracked() {
            return;
        }
        self.chat_input.set(String::new());
        self.chat_log
            .update(|log| log.push(("user".into(), text.clone())));
        self.busy.set(true);
        let (summary, history) = self.chat_ctx.get_untracked();
        let coach = self
            .models
            .coach_seat()
            .map(|(provider, model)| json!({"provider": provider, "model": model}));
        let body = json!({"message": text, "coach": coach, "summary": summary, "history": history});
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_action(&id, "chat", body).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            if !self.on_board(&id) {
                return;
            }
            match reply {
                Ok(value) => {
                    if let Some(reply) = value["reply"].as_str() {
                        self.chat_log
                            .update(|log| log.push(("assistant".into(), reply.to_string())));
                    }
                    self.set_chat(&value["chat"]);
                }
                Err(error) => self.message.set(plain(&error)),
            }
        });
    }

    /// Called as the clocks run: report a flag once, so the server ends the game.
    fn check_flag(self) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        if !payload["result"].is_null() {
            return;
        }
        let now = now_ms();
        let Some((white, black)) = live_clocks(&payload, now) else {
            return;
        };
        let out = if payload["turn"] == "black" {
            black
        } else {
            white
        };
        let Some(id) = payload["id"].as_str().map(str::to_owned) else {
            return;
        };
        let plies = payload["moves"].as_array().map_or(0, Vec::len);
        let due = self
            .flagged
            .with_untracked(|flagged| flag_due(flagged.as_ref(), &id, plies, now));
        if out > 0 || !due {
            return;
        }
        // In flight: the 200 ms timer must not send a second report meanwhile.
        self.flagged.set(Some((id.clone(), plies, i64::MAX)));
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_action(&id, "tick", json!({})).await;
            if !self.alive.current() {
                return;
            }
            let over = reply.as_ref().is_ok_and(|value| !value["result"].is_null());
            if !over {
                // Again in a second: the report failed, or the server's clock
                // still had time left.
                self.flagged
                    .set(Some((id.clone(), plies, now_ms() + 1_000)));
            }
            match reply {
                Ok(value) => {
                    // Over on time: an error the live game showed is moot now.
                    if over && self.on_board(&id) {
                        self.message.set(String::new());
                    }
                    self.show(&id, value);
                    self.reload_list();
                }
                Err(error) => {
                    if self.on_board(&id) {
                        self.message.set(plain(&error));
                    }
                }
            }
        });
    }
}

pub fn play(ctx: AppCtx) -> impl IntoView {
    let language = ctx.state.language;
    let play = Play {
        ctx,
        alive: crate::latest::alive(),
        language,
        setup: Setup::load(),
        models: Models::new(),
        selected: ctx.state.play_match_id,
        detail: RwSignal::new(None),
        matches: RwSignal::new(Vec::new()),
        busy: RwSignal::new(false),
        message: RwSignal::new(String::new()),
        offer_bot: RwSignal::new(false),
        last_config: RwSignal::new(None),
        replay_ply: RwSignal::new(None),
        vote: RwSignal::new(None),
        chat_log: RwSignal::new(Vec::new()),
        chat_ctx: RwSignal::new((None, Vec::new())),
        chat_input: RwSignal::new(String::new()),
        coach_marks: RwSignal::new(Vec::new()),
        coach_ply: RwSignal::new(None),
        premove: RwSignal::new(Vec::new()),
        sending: RwSignal::new(None),
        marks: RwSignal::new(Vec::new()),
        saved: RwSignal::new(false),
        saved_id: RwSignal::new(None),
        saving: RwSignal::new(false),
        live: RwSignal::new(None),
        now: RwSignal::new(now_ms()),
        flagged: RwSignal::new(None),
    };
    play.models.load();
    play.reload_list();
    // The first queued premove plays as soon as it is your turn, if it is still
    // legal there; if it is not, the whole queue goes, as on Chess.com.
    Effect::new(move |_| {
        let queue = play.premove.get();
        let Some(uci) = queue.first().cloned() else {
            return;
        };
        if play.busy.get() {
            return;
        }
        let Some(payload) = play.detail.get() else {
            return;
        };
        let Some(you) = your_color(&payload) else {
            play.premove.set(Vec::new());
            return;
        };
        if !payload["result"].is_null() {
            play.premove.set(Vec::new());
            return;
        }
        if payload["turn"] != you {
            return;
        }
        let fen = payload["fen"].as_str().unwrap_or(START_FEN).to_owned();
        if premove_legal(&fen, &uci) {
            play.premove.set(queue[1..].to_vec());
            play.play_move(uci);
        } else {
            play.premove.set(Vec::new());
        }
    });
    play_keys(play);
    // A game left on the board when the screen was last open comes back.
    if let Some(id) = play.id() {
        play.load_detail(id);
    }
    // KnightLM is the default AI once it is on this computer.
    Effect::new(move |_| {
        if !play.setup.ai_chosen.get_untracked() && play.models.runtime.installed() {
            play.setup.ai.set("knightlm".into());
        }
    });
    // The clocks run between server updates.
    if let Ok(handle) = set_interval_with_handle(
        move || {
            let timed = play.detail.with_untracked(|payload| {
                payload
                    .as_ref()
                    .is_some_and(|p| p["clock"].is_object() && p["result"].is_null())
            });
            if timed {
                play.now.set(now_ms());
                play.check_flag();
            }
        },
        std::time::Duration::from_millis(200),
    ) {
        on_cleanup(move || handle.clear());
    }

    let game_key = Memo::new(move |_| (play.detail.with(Option::is_some), play.selected.get()));
    view! {
        // data-match-id names the game on the board (empty in setup), for tests and tools.
        <section class="play play-screen" data-match-id=move || play.selected.get().unwrap_or_default()>
            <div class="play-stage">
                {move || player_bar(play, true)}
                {move || {
                    // A new board only for another game (or the setup): within a
                    // game the board follows it through signals.
                    let _ = game_key.get();
                    untrack(move || board(play))
                }}
                {move || player_bar(play, false)}
            </div>
            <aside class="play-panel" aria-label=move || i18n::t(&language.get(), "nav.play")>
                {move || match play.detail.get() {
                    None => setup_panel(play).into_any(),
                    Some(payload) if payload["result"].is_null() => {
                        play.live.set(play.selected.get_untracked());
                        game_panel(play, payload).into_any()
                    }
                    Some(payload) => result_panel(play, payload).into_any(),
                }}
            </aside>
        </section>
    }
}

/// Whether a flag at `plies` in game `id` is to be reported at `now`: not
/// while an earlier report for it is in flight or waits out its retry delay.
fn flag_due(flagged: Option<&(String, usize, i64)>, id: &str, plies: usize, now: i64) -> bool {
    !flagged.is_some_and(|(flagged_id, flagged_plies, not_before)| {
        flagged_id == id && *flagged_plies == plies && now < *not_before
    })
}

fn other(color: &'static str) -> &'static str {
    if color == "white" { "black" } else { "white" }
}

/// The seat, colour and clock a player bar shows, before or during a game.
/// The bottom bar is the side the board faces.
fn bar_seat(play: Play, top: bool) -> (Value, &'static str, Option<i64>, bool) {
    match play.detail.get() {
        Some(payload) => {
            let bottom = orientation(&payload, play.setup.turn_board.get());
            let color = if top { other(bottom) } else { bottom };
            let clocks = live_clocks(&payload, play.now.get());
            let clock = clocks.map(|(white, black)| if color == "white" { white } else { black });
            let running =
                payload["result"].is_null() && payload["turn"] == color && clock.is_some();
            (payload[color].clone(), color, clock, running)
        }
        None => {
            let you = if play.setup.color.get() == "black" {
                "black"
            } else {
                "white"
            };
            let color = if top { other(you) } else { you };
            let seat = match play.setup.opponent.get() {
                Opponent::Person => person(if color == "white" { "White" } else { "Black" }),
                _ if color == you => person("You"),
                Opponent::Engine => engine_seat(play.setup.elo.get()),
                Opponent::Ai => match play.setup.ai.get().as_str() {
                    "bot" => model_seat(BOT_PROVIDER, BOT_MODEL),
                    "knightlm" | "lamu" => json!({"kind": "model", "model": "knightlm"}),
                    _ => json!({"kind": "model", "model": "AI model"}),
                },
            };
            let clock = match play.setup.opponent.get() {
                Opponent::Ai => None,
                _ => time_control(play.setup.time.get())["initial_ms"].as_i64(),
            };
            (seat, color, clock, false)
        }
    }
}

fn player_bar(play: Play, top: bool) -> impl IntoView {
    let (seat, color, clock, running) = bar_seat(play, top);
    let piece = seat_piece(&seat, color);
    let low = clock.is_some_and(|ms| ms < 20_000);
    let clock_class = match (running, low) {
        (true, true) => "play-clock run low",
        (true, false) => "play-clock run",
        _ => "play-clock",
    };
    view! {
        <div class=if top { "player-bar top" } else { "player-bar bottom" } data-color=color>
            <span class="player-avatar" inner_html=crate::board::piece_icon(&piece)></span>
            <span class="player-who">
                <b class="player-name">{seat_name(&seat)}</b>
                <small class="player-detail">{seat_detail(&seat)}</small>
            </span>
            {clock.map(|ms| view! {
                <span class=clock_class data-clock=color role="timer">{clock_text(ms)}</span>
            })}
        </div>
    }
}

/// Whether `uci` is a legal move in `fen`.
fn premove_legal(fen: &str, uci: &str) -> bool {
    after_move(fen, uci).is_some()
}

/// `fen` after `uci`, when that move is legal there.
fn after_move(fen: &str, uci: &str) -> Option<String> {
    let mut board = brick_chess::Widget::new();
    board.apply(brick_chess::Command::LoadFen {
        fen: fen.to_owned(),
    });
    board
        .apply(brick_chess::Command::Play {
            san: None,
            uci: Some(uci.to_owned()),
        })
        .iter()
        .any(|event| matches!(event, brick_chess::Event::Move { .. }))
        .then(|| board.fen())
}

/// The position with `color` to move, for picking a premove while the other side
/// thinks; `None` when that position is not one a board can hold (the side
/// that would not be moving is in check).
fn premove_fen(fen: &str, color: &str) -> Option<String> {
    let mut fields: Vec<&str> = fen.split_whitespace().collect();
    if fields.len() < 4 {
        return None;
    }
    fields[1] = if color == "black" { "b" } else { "w" };
    fields[3] = "-";
    let flipped = fields.join(" ");
    let mut board = brick_chess::Widget::new();
    board.apply(brick_chess::Command::LoadFen {
        fen: flipped.clone(),
    });
    // A refused FEN leaves the start position behind.
    let loaded = board.fen();
    (loaded.split_whitespace().next() == flipped.split_whitespace().next()).then_some(flipped)
}

/// The board you premove on: the live position with you to move and every
/// queued premove shown on it, each followed by your turn again. A premove need
/// not be legal yet (a capture of a piece that is not there, a castle through a
/// square the other side attacks), so queued moves are shown by moving the
/// pieces (`premove_shown`), not played. The flag says whether another premove
/// can be added; it cannot once the board would not hold the position (your
/// premove leaves the other king in check). `None` when even the first premove
/// board cannot be set up.
fn premove_board(fen: &str, color: &str, queue: &[String]) -> Option<(String, bool)> {
    let mut current = premove_fen(fen, color)?;
    let them = if color == "black" { "white" } else { "black" };
    for uci in queue {
        let Some(after) = premove_shown(&current, uci) else {
            return Some((current, false));
        };
        match premove_fen(&after, color) {
            Some(next) => current = next,
            // A check: shown with the other side to move, and the queue ends.
            None => return Some((premove_fen(&after, them).unwrap_or(current), false)),
        }
    }
    Some((current, true))
}

/// `fen` with the pieces moved as `uci` would move them: the piece goes to its
/// square (taking what stands there), a castling king brings its rook, a pawn
/// taking en passant removes the pawn it passes, and a promotion names the new
/// piece. The side to move is left for `premove_fen`.
fn premove_shown(fen: &str, uci: &str) -> Option<String> {
    let mut fields: Vec<String> = fen.split_whitespace().map(str::to_owned).collect();
    let mut squares = crate::model::pieces_from_fen(fen);
    let square = |name: &str| brick_chess::scene::name_to_index(name);
    let from = square(uci.get(0..2)?)?;
    let to = square(uci.get(2..4)?)?;
    let piece = squares[from]?;
    let white = piece.is_ascii_uppercase();
    let lower = piece.to_ascii_lowercase();
    if lower == 'p' && from % 8 != to % 8 && squares[to].is_none() {
        // En passant: the pawn beside, if one of the other side's stands there.
        let beside = from / 8 * 8 + to % 8;
        let theirs = if white { 'p' } else { 'P' };
        if squares[beside] == Some(theirs) {
            squares[beside] = None;
        }
    }
    if lower == 'k' && from / 8 == to / 8 && from.abs_diff(to) == 2 {
        let (rook_from, rook_to) = if to > from {
            (from + 3, from + 1)
        } else {
            (from.checked_sub(4)?, from - 1)
        };
        let rook = squares.get_mut(rook_from)?.take();
        *squares.get_mut(rook_to)? = rook;
    }
    squares[from] = None;
    squares[to] = Some(match uci.chars().nth(4) {
        Some(promoted) if white => promoted.to_ascii_uppercase(),
        Some(promoted) => promoted.to_ascii_lowercase(),
        None => piece,
    });
    *fields.first_mut()? = crate::model::placement_from_pieces(&squares);
    // Castling rights follow the pieces, as after a real move: a board will not
    // hold a position whose rights name a king or rook that has left home.
    if let Some(rights) = fields.get_mut(2) {
        let mut kept: String = rights
            .chars()
            .filter(|right| {
                let gone = match right {
                    'K' => (white && lower == 'k') || [from, to].contains(&7),
                    'Q' => (white && lower == 'k') || [from, to].contains(&0),
                    'k' => (!white && lower == 'k') || [from, to].contains(&63),
                    'q' => (!white && lower == 'k') || [from, to].contains(&56),
                    _ => true,
                };
                !gone
            })
            .collect();
        if kept.is_empty() {
            kept.push('-');
        }
        *rights = kept;
    }
    if let Some(ep) = fields.get_mut(3) {
        *ep = "-".to_owned();
    }
    Some(fields.join(" "))
}

/// ← → step through the game, Home and End jump to its ends (your keybinds),
/// Esc drops a queued premove. Keys typed into a field are text.
fn play_keys(play: Play) {
    let keybinds = play.ctx.state.keybinds;
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.default_prevented() || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        if crate::focus::typing(&ev) {
            return;
        }
        let key = ev.key();
        if key == "Escape" && !play.premove.with_untracked(Vec::is_empty) {
            ev.prevent_default();
            play.premove.set(Vec::new());
            return;
        }
        let Some(total) = play
            .detail
            .with_untracked(|d| d.as_ref().and_then(|p| p["moves"].as_array().map(Vec::len)))
        else {
            return;
        };
        let bound = keybinds.get_untracked();
        let current = play.replay_ply.get_untracked().unwrap_or(total);
        let next = if key == bound.previous {
            current.saturating_sub(1)
        } else if key == bound.next {
            (current + 1).min(total)
        } else if key == bound.start {
            0
        } else if key == bound.end {
            total
        } else {
            return;
        };
        ev.prevent_default();
        play.replay_ply.set((next < total).then_some(next));
    });
    on_cleanup(move || handle.remove());
}

/// What the Play board shows for the game on screen: the position (with any
/// queued premoves played on it), which way it faces, whether it takes moves
/// and whether those are premoves, and the squares to highlight.
#[derive(Clone, PartialEq)]
struct BoardState {
    fen: String,
    facing: &'static str,
    locked: bool,
    premoving: bool,
    last_move: Option<brick_chess::Shape>,
    premove_marks: Vec<brick_chess::Shape>,
}

fn board_state(play: Play) -> Option<BoardState> {
    let payload = play.detail.get()?;
    let moves = payload["moves"].as_array().map_or(0, Vec::len);
    let replay = play.replay_ply.get().filter(|ply| *ply < moves);
    let pgn = payload["pgn"].as_str().unwrap_or("").to_string();
    let live_fen = payload["fen"].as_str().unwrap_or(START_FEN).to_owned();
    let fen = replay
        .and_then(|ply| {
            let mut board = brick_chess::Widget::new();
            board.apply(brick_chess::Command::LoadPgn { pgn });
            (ply < board.history_len()).then(|| {
                board.apply(brick_chess::Command::Goto { index: ply });
                board.fen()
            })
        })
        .unwrap_or(live_fen);
    // The move that led to the position shown, highlighted on its squares.
    let shown = replay.unwrap_or(moves);
    let last_move = shown
        .checked_sub(1)
        .and_then(|index| payload["moves"][index]["uci"].as_str())
        .and_then(crate::board::uci_squares)
        .map(|(from, to)| brick_chess::Shape::Highlight {
            squares: vec![from.to_owned(), to.to_owned()],
            color: "last".into(),
        });
    let turn = payload["turn"].as_str().unwrap_or("white");
    let your_turn = payload[turn]["kind"] == "human";
    let read_only = !payload["result"].is_null()
        || !your_turn
        || replay.is_some()
        || payload["tournament"] == true;
    let facing = orientation(&payload, play.setup.turn_board.get_untracked());
    // Your move on its way to the server is shown played, with the other side to move.
    let sending = play.sending.get().filter(|_| replay.is_none());
    let (fen, last_move) = match sending
        .as_deref()
        .and_then(|uci| Some((after_move(&fen, uci)?, uci)))
    {
        Some((after, uci)) => (
            after,
            Some(brick_chess::Shape::Highlight {
                squares: vec![uci[0..2].to_string(), uci[2..4].to_string()],
                color: "last".into(),
            }),
        ),
        None => (fen, last_move),
    };
    // While a machine thinks, or your move is still on its way to it, your pieces
    // can still be moved: that queues a premove.
    let machine_next = match sending {
        Some(_) => your_color(&payload).is_some_and(|you| {
            let them = if you == "white" { "black" } else { "white" };
            payload["result"].is_null()
                && matches!(payload[them]["kind"].as_str(), Some("engine" | "model"))
        }),
        None => machine_route(&payload).is_some(),
    };
    let premove_side = your_color(&payload)
        .filter(|_| machine_next && replay.is_none() && payload["tournament"] != true);
    let queued = play.premove.get();
    let premove_state = premove_side.and_then(|you| premove_board(&fen, you, &queued));
    let premoving = premove_state.as_ref().is_some_and(|(_, more)| *more);
    let fen = premove_state.map_or(fen, |(board, _)| board);
    let premove_marks = queued
        .iter()
        .filter_map(|uci| crate::board::uci_squares(uci))
        .map(|(from, to)| brick_chess::Shape::Highlight {
            squares: vec![from.to_owned(), to.to_owned()],
            color: "premove".into(),
        })
        .collect();
    let locked = !premoving && (read_only || play.busy.get());
    Some(BoardState {
        fen,
        facing,
        locked,
        premoving,
        last_move,
        premove_marks,
    })
}

/// The Play board. One board serves a whole game and follows it through
/// signals, so a piece you are dragging when the other side's move arrives
/// stays in your hand: dropped, it plays (or queues) as usual.
fn board(play: Play) -> impl IntoView {
    let language = play.language;
    if play.detail.with_untracked(Option::is_none) {
        let facing = if play.setup.color.get() == "black" {
            "black"
        } else {
            "white"
        };
        return view! {
            <div class="play-board">
                <Board
                    pgn=Signal::derive(String::new)
                    load_fen=Signal::derive(move || Some((START_FEN.to_string(), "standard".into())))
                    orientation=Signal::derive(move || facing.to_string())
                    board_only=true
                    resize_key="play"
                    read_only=true
                />
            </div>
        }
        .into_any();
    }
    let state = Memo::new(move |_| board_state(play));
    let fen = Memo::new(move |_| state.with(|s| s.as_ref().map(|s| s.fen.clone())));
    let premoving = move || state.with(|s| s.as_ref().is_some_and(|s| s.premoving));
    let queued_count = move || play.premove.with(Vec::len);
    view! {
        <div class="play-board" class:premoving=premoving>
            {move || (queued_count() > 0).then(|| view! {
                <div class="premove-bar" role="status">
                    <span>
                        {move || i18n::tf(&language.get(), "play.premoves", &[("count", queued_count().to_string())])}
                    </span>
                    <button
                        type="button"
                        class="premove-cancel"
                        title=move || i18n::t(&language.get(), "play.premove_cancel_hint")
                        on:click=move |_| play.premove.set(Vec::new())
                    >
                        {move || i18n::t(&language.get(), "play.premove_cancel")}
                    </button>
                </div>
            })}
            <Board
                pgn=Signal::derive(String::new)
                load_fen=Signal::derive(move || fen.get().map(|fen| (fen, "standard".into())))
                orientation=Signal::derive(move || {
                    state.with(|s| s.as_ref().map_or("white", |s| s.facing)).to_string()
                })
                board_only=true
                resize_key="play"
                interaction_disabled=Signal::derive(move || state.with(|s| s.as_ref().is_none_or(|s| s.locked)))
                premove=Signal::derive(premoving)
                shapes=Signal::derive(move || {
                    let mut shapes: Vec<brick_chess::Shape> = state.with(|s| {
                        s.iter()
                            .flat_map(|s| s.last_move.iter().chain(&s.premove_marks).cloned())
                            .collect()
                    });
                    shapes.extend(play.coach_marks.get());
                    shapes.extend(play.marks.get());
                    shapes
                })
                // Right-drag draws an arrow, a right-click marks a square (again
                // removes it); with premoves queued a right-click cancels them instead.
                on_shape=Callback::new(move |shape: brick_chess::Shape| {
                    if matches!(shape, brick_chess::Shape::Circle { .. })
                        && !play.premove.with_untracked(Vec::is_empty)
                    {
                        play.premove.set(Vec::new());
                        return;
                    }
                    play.marks.update(|marks| match marks.iter().position(|m| *m == shape) {
                        Some(at) => {
                            marks.remove(at);
                        }
                        None => marks.push(shape),
                    });
                })
                on_move=Callback::new(move |(uci, _, _): (String, String, String)| {
                    play.marks.set(Vec::new());
                    if state.with_untracked(|s| s.as_ref().is_some_and(|s| s.premoving)) {
                        play.premove.update(|queue| queue.push(uci));
                    } else {
                        play.play_move(uci);
                    }
                })
            />
        </div>
    }
    .into_any()
}

/// A row of choices where one is on.
fn chips(
    class: &'static str,
    choices: Vec<(&'static str, String)>,
    current: RwSignal<&'static str>,
    on_pick: impl Fn() + Copy + 'static,
) -> impl IntoView {
    view! {
        <div class=format!("chips {class}") role="group">
            {choices.into_iter().map(|(value, label)| view! {
                <button type="button"
                    class=move || if current.get() == value { "play-chip on" } else { "play-chip" }
                    aria-pressed=move || (current.get() == value).to_string()
                    data-choice=value
                    on:click=move |_| { current.set(value); on_pick(); }>
                    {label}
                </button>
            }).collect_view()}
        </div>
    }
}

fn setup_panel(play: Play) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let setup = play.setup;
    let models = play.models;
    let save = move || setup.save();
    let opponents = [
        (
            Opponent::Person,
            "wK",
            "play.opp_person",
            "play.opp_person_note",
        ),
        (
            Opponent::Engine,
            "wR",
            "play.opp_engine",
            "play.opp_engine_note",
        ),
        (Opponent::Ai, "wN", "play.opp_ai", "play.opp_ai_note"),
    ];
    let lang = language.get_untracked();
    let time_choices = TIME_CONTROLS
        .iter()
        .map(|(label, _)| {
            let text = if *label == "none" {
                i18n::t(&lang, "play.no_clock").to_string()
            } else {
                label.to_string()
            };
            (*label, text)
        })
        .collect();
    let color_choices = [
        ("white", "common.white"),
        ("random", "play.random"),
        ("black", "common.black"),
    ]
    .into_iter()
    .map(|(value, key)| (value, i18n::t(&lang, key).to_string()))
    .collect();
    let start_blocked = move || {
        play.busy.get()
            || (setup.opponent.get() == Opponent::Ai
                && setup.ai.get() == "knightlm"
                && models.runtime.not_ready())
    };
    view! {
        <div class="play-setup">
            <h2>{t("play.new_game")}</h2>
            <div class="opponents" role="radiogroup" aria-label=t("play.who")>
                {opponents.into_iter().map(|(opponent, piece, title, note)| view! {
                    <button type="button" role="radio"
                        class=move || if setup.opponent.get() == opponent { "opponent on" } else { "opponent" }
                        aria-checked=move || (setup.opponent.get() == opponent).to_string()
                        data-opponent=opponent.key()
                        on:click=move |_| { setup.opponent.set(opponent); save(); }>
                        <span class="opponent-icon" inner_html=crate::board::piece_icon(piece)></span>
                        <span><b>{t(title)}</b><small>{t(note)}</small></span>
                    </button>
                }).collect_view()}
            </div>

            {move || match setup.opponent.get() {
                Opponent::Person => view! {
                    <div class="field">
                        <label class="check">
                            <input type="checkbox" class="play-turn-board"
                                prop:checked=move || setup.turn_board.get()
                                on:change=move |event| { setup.turn_board.set(event_target_checked(&event)); save(); } />
                            {t("play.turn_board")}
                        </label>
                        <p class="hint">{t("play.turn_board_note")}</p>
                    </div>
                }.into_any(),
                Opponent::Engine => view! {
                    <div class="field">
                        <label class="lab" for="play-elo">
                            {move || i18n::tf(&language.get(), "play.strength", &[("elo", setup.elo.get().to_string())])}
                        </label>
                        <input id="play-elo" type="range" class="play-elo"
                            min=ELO_MIN max=ELO_MAX step="10"
                            prop:value=move || setup.elo.get().to_string()
                            on:input=move |event| setup.elo.set(event_target_value(&event).parse().unwrap_or(ELO_DEFAULT))
                            on:change=move |_| save() />
                        <p class="hint">{t("play.strength_note")}</p>
                    </div>
                }.into_any(),
                Opponent::Ai => ai_fields(play).into_any(),
            }}

            <div class="field" hidden=move || setup.opponent.get() == Opponent::Ai>
                <span class="lab">{t("play.time")}</span>
                {chips("play-time", time_choices, setup.time, save)}
            </div>
            <div class="field">
                <span class="lab">{move || i18n::t(&language.get(), if setup.opponent.get() == Opponent::Person { "play.board_faces" } else { "play.you_play" })}</span>
                {chips("play-color", color_choices, setup.color, save)}
            </div>
            <button type="button" class="btn primary big play-start"
                disabled=start_blocked
                on:click=move |_| play.start()>
                {move || i18n::t(&language.get(), if play.busy.get() { "play.starting" } else { "play.play" })}
            </button>
            <p class="match-error" role="alert">{move || play.message.get()}</p>
            {move || play.offer_bot.get().then(|| view! {
                <button type="button" class="btn playai-use-bot" on:click=move |_| {
                    setup.ai.set("bot".into());
                    setup.opponent.set(Opponent::Ai);
                    play.offer_bot.set(false);
                    play.start();
                }>{t("playai.use_bot")}</button>
            })}
            {recent_games(play)}
        </div>
    }
}

fn ai_fields(play: Play) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let setup = play.setup;
    let models = play.models;
    let default_model = play.ctx.state.settings_model;
    view! {
        <div class="field">
            <label class="lab" for="play-ai-model">{t("play.model")}</label>
            <select id="play-ai-model" class="play-ai-model"
                prop:value=move || setup.ai.get()
                on:change=move |event| {
                    setup.ai.set(event_target_value(&event));
                    setup.ai_chosen.set(true);
                    setup.save();
                    models.runtime.poll();
                }>
                {move || models.ai_options(&default_model.get()).into_iter().map(|(key, label)| {
                    let selected = setup.ai.get_untracked() == key;
                    view! { <option value=key selected=selected>{label}</option> }
                }).collect_view()}
            </select>
            <p class="hint">{move || i18n::t(&language.get(), match setup.ai.get().as_str() {
                "knightlm" | "lamu" => "play.model_knightlm_note",
                "bot" => "playai.bot_note",
                _ => "play.model_other_note",
            })}</p>
            <p class="hint">{t("play.ai_untimed")}</p>
            {move || (setup.ai.get() == "knightlm").then(|| models.runtime.panel(language.into()))}
        </div>
        <div class="field">
            <label class="check" title=t("play.chat_hint")>
                <input type="checkbox" class="play-chat-toggle"
                    prop:checked=move || models.chat_on.get()
                    on:change=move |event| { models.chat_on.set(event_target_checked(&event)); models.save_chat(); } />
                {t("play.chat_on")}
            </label>
        </div>
        <details class="play-ai-more">
            <summary>{t("play.model_settings")}</summary>
            <label class="lab">
                {t("play.coach_model")}
                // An option's value is "provider|model"; providers hold no '|'.
                <select class="play-coach" disabled=move || !models.chat_on.get()
                    prop:value=move || {
                        models.coach.get()
                            .filter(|coach| models.coach_options().contains(coach))
                            .map(|(provider, model)| format!("{provider}|{model}"))
                            .unwrap_or_default()
                    }
                    on:change=move |event| {
                        let picked = event_target_value(&event);
                        models.coach.set(
                            picked.split_once('|').map(|(provider, model)| (provider.to_string(), model.to_string())),
                        );
                        models.save_chat();
                    }>
                    <option value="">{t("play.coach_same")}</option>
                    {move || models.coach_options().into_iter().map(|(provider, model)| {
                        let value = format!("{provider}|{model}");
                        let pair = (provider, model.clone());
                        view! {
                            <option value=value selected=move || models.coach.get().as_ref() == Some(&pair)>{model}</option>
                        }
                    }).collect_view()}
                </select>
            </label>
            {move || (setup.ai.get() == "lamu").then(|| view! {
                <label class="check" title=t("play.thinking_hint")>
                    <input type="checkbox" prop:checked=move || models.thinking.get()
                        on:change=move |event| models.thinking.set(event_target_checked(&event)) />
                    {t("play.longer_thinking")}
                </label>
                {move || models.thinking.get().then(|| view! {
                    <label class="lab">
                        {t("play.knightlm_samples")}
                        <select prop:value=move || models.samples.get().to_string()
                            on:change=move |event| models.samples.set(event_target_value(&event).parse().unwrap_or(5))>
                            {(2..=9).map(|count| view! { <option value=count>{count}</option> }).collect_view()}
                        </select>
                    </label>
                    <label class="lab">
                        {t("play.knightlm_temperature")}
                        <input type="range" min="0.1" max="1.5" step="0.1"
                            prop:value=move || models.temperature.get().to_string()
                            on:input=move |event| models.temperature.set(event_target_value(&event).parse().unwrap_or(0.6)) />
                        <output>{move || format!("{:.1}", models.temperature.get())}</output>
                    </label>
                    <p class="hint">{t("play.knightlm_hint")}</p>
                })}
                <div class="play-row">
                    <button type="button" class="btn" on:click=move |_| models.manage_lamu("load")>{t("play.load_model")}</button>
                    <button type="button" class="btn" on:click=move |_| models.manage_lamu("unload")>{t("play.unload_model")}</button>
                </div>
                <p class="hint" role="status">{move || models.lamu_status.get()}</p>
            })}
            <div class="play-row">
                <button type="button" class="btn quiet play-scan-models" disabled=move || models.scanning.get()
                    on:click=move |_| models.scan()>{t("play.scan_models")}</button>
                <button type="button" class="btn quiet play-watch" disabled=move || play.busy.get()
                    on:click=move |_| play.watch()>{t("play.new_watch")}</button>
            </div>
        </details>
    }
}

fn recent_games(play: Play) -> impl IntoView {
    let language = play.language;
    view! {
        <details class="play-recent">
            <summary>{move || i18n::t(&language.get(), "play.recent")}</summary>
            <ul class="match-list">
                {move || {
                    let rows = play.matches.get();
                    if rows.is_empty() {
                        return view! { <li class="hint">{move || i18n::t(&language.get(), "play.empty")}</li> }.into_any();
                    }
                    rows.into_iter().take(12).map(|row| {
                        let id = row["id"].as_str().unwrap_or("").to_string();
                        let seat = |key: &str| {
                            row[key].as_str()
                                .and_then(|json| serde_json::from_str::<Value>(json).ok())
                                .map(|seat| seat_name(&seat))
                                .unwrap_or_default()
                        };
                        let label = format!("{} vs {}", seat("white_json"), seat("black_json"));
                        let ended = !row["ended"].is_null();
                        let open = id.clone();
                        view! {
                            <li>
                                <button type="button" class="match-card" data-match-id=id
                                    on:click=move |_| {
                                        play.clear_game_state();
                                        play.last_config.set(None);
                                        play.selected.set(Some(open.clone()));
                                        play.load_detail(open.clone());
                                    }>
                                    <span class="match-card-seats">{label}</span>
                                    <span class="hint">{move || i18n::t(&language.get(), if ended { "play.ended" } else { "play.live" })}</span>
                                </button>
                            </li>
                        }
                    }).collect_view().into_any()
                }}
            </ul>
        </details>
    }
}

/// The scoresheet: numbered rows, each move a button that shows its position.
fn scoresheet(play: Play, payload: &Value) -> impl IntoView + use<> {
    let moves: Vec<String> = payload["moves"]
        .as_array()
        .map(|moves| {
            moves
                .iter()
                .map(|mv| mv["san"].as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default();
    let total = moves.len();
    let language = play.language;
    let cell = move |ply: usize, san: Option<String>| match san {
        Some(san) => view! {
            <button type="button" data-match-ply=ply
                class=move || {
                    let shown = play.replay_ply.get().unwrap_or(total);
                    let pointed = play.coach_ply.get().is_some_and(|(p, _)| p == ply);
                    match (shown == ply, pointed) {
                        (true, _) => "ply cur",
                        (false, true) => "ply pointed",
                        _ => "ply",
                    }
                }
                aria-pressed=move || (play.replay_ply.get().unwrap_or(total) == ply).to_string()
                on:click=move |_| play.replay_ply.set(if ply == total { None } else { Some(ply) })>
                {san}
            </button>
        }
        .into_any(),
        None => view! { <span></span> }.into_any(),
    };
    let rows: Vec<(usize, Option<String>, Option<String>)> = moves
        .chunks(2)
        .enumerate()
        .map(|(row, pair)| (row, pair.first().cloned(), pair.get(1).cloned()))
        .collect();
    view! {
        <div class="match-moves scoresheet">
            {rows.into_iter().map(|(row, white, black)| view! {
                <span class="move-no">{format!("{}.", row + 1)}</span>
                {cell(row * 2 + 1, white)}
                {cell(row * 2 + 2, black)}
            }).collect_view()}
            {(total == 0).then(|| view! {
                <span class="hint scoresheet-empty">{move || i18n::t(&language.get(), "play.no_moves")}</span>
            })}
        </div>
        {move || play.replay_ply.get().map(|ply| view! {
            <p class="replay-note" role="status">
                {move || i18n::tf(&language.get(), "play.reviewing_ply", &[("ply", ply.to_string())])}
                " "
                <button type="button" class="btn quiet" on:click=move |_| play.replay_ply.set(None)>
                    {move || i18n::t(&language.get(), "play.return_live")}
                </button>
            </p>
        })}
    }
}

fn game_panel(play: Play, payload: Value) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let lang = language.get_untracked();
    let turn = payload["turn"].as_str().unwrap_or("white").to_string();
    let local = is_local(&payload);
    let watching = payload["white"]["kind"] != "human" && payload["black"]["kind"] != "human";
    let tournament = payload["tournament"] == true;
    let opponent_name = your_color(&payload).map(|you| seat_name(&payload[other(you)]));
    let has_model = ["white", "black"]
        .iter()
        .any(|color| payload[*color]["kind"] == "model");
    let machine_turn = machine_route(&payload).is_some() && !watching;
    let title = match (&opponent_name, local) {
        (_, true) => i18n::t(&lang, "play.over_the_board").to_string(),
        (Some(name), _) => i18n::tf(&lang, "play.versus", &[("name", name.clone())]),
        _ => format!(
            "{} vs {}",
            seat_name(&payload["white"]),
            seat_name(&payload["black"])
        ),
    };
    let name = opponent_name.unwrap_or_default();
    let state = payload["state"].as_str().unwrap_or("").replace('_', " ");
    let status = move || {
        let lang = language.get();
        let side_turn = || {
            let side = i18n::side(&lang, turn != "black");
            i18n::tf(&lang, "play.side_turn", &[("side", side.to_string())])
        };
        if tournament {
            i18n::t(&lang, "play.tournament_step_hint").to_string()
        } else if watching {
            format!("{state} · {}", side_turn())
        } else if local {
            side_turn()
        } else if !machine_turn {
            i18n::t(&lang, "play.your_turn").to_string()
        } else if play.busy.get() {
            i18n::tf(&lang, "play.is_thinking", &[("name", name.clone())])
        } else {
            i18n::tf(&lang, "play.to_move", &[("name", name.clone())])
        }
    };
    let plies = payload["moves"].as_array().map_or(0, Vec::len);
    view! {
        <div class="play-game">
            <h2>{title}</h2>
            <div class="match-status" role="status">{status}</div>
            {move || play.vote.get().map(|vote| {
                let summary = i18n::tf(&language.get(), "play.knightlm_vote", &[
                    ("votes", vote["winning_votes"].to_string()),
                    ("legal", vote["legal_samples"].to_string()),
                    ("samples", vote["samples"].to_string()),
                    ("direct", vote["direct_move"].as_str().unwrap_or("").to_string()),
                ]);
                view! { <p class="hint">{summary}</p> }
            })}
            {scoresheet(play, &payload)}
            <p class="match-error" role="alert">{move || play.message.get()}</p>
            {move || play.offer_bot.get().then(|| view! {
                <button type="button" class="btn playai-use-bot" on:click=move |_| {
                    play.setup.ai.set("bot".into());
                    play.setup.opponent.set(Opponent::Ai);
                    play.new_game();
                    play.start();
                }>{t("playai.use_bot")}</button>
            })}
            <div class="match-actions">
                {(machine_turn && !tournament).then(|| view! {
                    <button type="button" class="btn match-model-move" hidden=move || play.busy.get()
                        on:click=move |_| {
                            let Some(id) = play.id() else { return };
                            play.message.set(String::new());
                            spawn_in_view(play.drive(id));
                        }>{t("play.ask_move")}</button>
                })}
                {(!watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-takeback"
                        disabled=move || play.busy.get() || plies == 0
                        on:click=move |_| play.takeback()>{t("play.takeback")}</button>
                })}
                {(local && !tournament).then(|| view! {
                    <button type="button" class="btn match-draw" disabled=move || play.busy.get()
                        on:click=move |_| play.act("draw", json!({}))>{t("play.draw")}</button>
                })}
                {(!watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-resign" disabled=move || play.busy.get()
                        on:click=move |_| play.resign()>{t("play.resign")}</button>
                })}
                {(watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-step" disabled=move || play.busy.get()
                        on:click=move |_| play.act("watch/step", json!({"plies": 1}))>{t("play.step")}</button>
                    <button type="button" class="btn match-step-5" disabled=move || play.busy.get()
                        on:click=move |_| play.act("watch/step", json!({"plies": 5}))>{t("play.step5")}</button>
                    <button type="button" class="btn match-pause"
                        on:click=move |_| play.act("watch/pause", json!({}))>{t("common.pause")}</button>
                    <button type="button" class="btn match-resume"
                        on:click=move |_| play.act("watch/resume", json!({}))>{t("play.resume")}</button>
                    <button type="button" class="btn match-reset"
                        on:click=move |_| play.act("watch/reset", json!({}))>{t("common.reset")}</button>
                })}
            </div>
            {(has_model && !watching).then(|| chat_box(play))}
            <button type="button" class="btn quiet play-leave" on:click=move |_| play.new_game()>
                {t("play.leave")}
            </button>
        </div>
    }
}

fn chat_box(play: Play) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    view! {
        <div class="match-chat">
            {move || if play.models.chat_on.get() {
                view! {
                    <ul class="chat-log" aria-live="polite">
                        {move || play.chat_log.get().into_iter().map(|(role, text)| view! {
                            <li class=format!("chat-line {role}")>{text}</li>
                        }).collect_view()}
                    </ul>
                    {move || play.coach_ply.get().map(|(ply, fen)| view! {
                        <div class="coach-pointer" role="status">
                            <span>{i18n::tf(&language.get(), "play.coach_pointing", &[("ply", ply.to_string())])}</span>
                            <Board
                                pgn=Signal::derive(String::new)
                                load_fen=Signal::derive(move || Some((fen.clone(), "standard".into())))
                                board_only=true
                                read_only=true
                            />
                        </div>
                    })}
                    <div class="chat-compose">
                        <input class="chat-input" type="text"
                            placeholder=t("play.chat_placeholder")
                            prop:value=move || play.chat_input.get()
                            on:input=move |event| play.chat_input.set(event_target_value(&event))
                            on:keydown=move |event| if event.key() == "Enter" { play.send_chat(); } />
                        <button type="button" class="btn chat-send" disabled=move || play.busy.get()
                            on:click=move |_| play.send_chat()>{t("play.chat_send")}</button>
                    </div>
                }.into_any()
            } else {
                view! { <p class="hint">{t("play.chat_off_note")}</p> }.into_any()
            }}
        </div>
    }
}

fn result_panel(play: Play, payload: Value) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let (head, why) = result_keys(&payload).unwrap_or(("play.result_over", "play.game_over"));
    let plies = payload["moves"].as_array().map_or(0, Vec::len);
    // The names the screen shows, as in the Library copy.
    let pgn = named_pgn(&payload);
    let tournament = payload["tournament"] == true;
    // A finished game goes to the Library by itself; tournament games are kept
    // by the tournament.
    let seen_live = play.live.get_untracked().is_some()
        && play.live.get_untracked() == play.selected.get_untracked();
    if !tournament && plies > 0 && seen_live && !play.saved.get_untracked() {
        play.save(Then::Stay);
    }
    view! {
        <div class="play-result">
            <p class="result-head" role="status">{t(head)}</p>
            <p class="result-why">
                {move || i18n::tn(&language.get(), plies.div_ceil(2), "play.result_line_1", "play.result_line", &[
                    ("why", i18n::t(&language.get(), why).to_string()),
                ])}
            </p>
            <div class="result-actions">
                {(!tournament).then(|| view! {
                    <button type="button" class="btn primary match-rematch" disabled=move || play.busy.get()
                        on:click=move |_| play.rematch()>{t("play.rematch")}</button>
                })}
                <button type="button" class="btn match-review" on:click=move |_| play.save(Then::Review)>{t("review.open")}</button>
                <button type="button" class="btn match-open" on:click=move |_| play.save(Then::Analyse)>{t("play.analyse")}</button>
                <button type="button" class="btn match-save" disabled=move || play.saved.get()
                    on:click=move |_| play.save(Then::Stay)>
                    {move || i18n::t(&language.get(), if play.saved.get() { "play.saved" } else { "play.save" })}
                </button>
                <button type="button" class="btn match-export"
                    on:click=move |_| crate::model::download("game.pgn", &pgn)>{t("play.export")}</button>
                <button type="button" class="btn quiet match-new" on:click=move |_| play.new_game()>{t("play.new_game")}</button>
            </div>
            <p class="match-error" role="alert">{move || play.message.get()}</p>
            {scoresheet(play, &payload)}
        </div>
    }
}

/// Where saving a finished game leads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    Stay,
    Analyse,
    Review,
}

#[cfg(test)]
mod tests {
    use super::{after_move, flag_due, premove_board, premove_fen, premove_legal, premove_shown};

    const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";

    /// The board shows a move still on its way to the server as played.
    #[test]
    fn a_move_being_sent_is_shown_played() {
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let after = after_move(start, "e2e4").expect("e4 is legal");
        assert!(
            after.starts_with("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b "),
            "{after}"
        );
        assert_eq!(after_move(start, "e2e5"), None);
    }

    #[test]
    fn white_picks_a_premove_while_black_thinks() {
        let fen = premove_fen(AFTER_E4, "white").expect("white can premove here");
        assert!(fen.contains(" w KQkq - "), "{fen}");
        assert!(premove_legal(&fen, "g1f3"));
    }

    #[test]
    fn a_premove_is_checked_against_the_position_it_meets() {
        // Black answered ...e5: d2d4 is still legal, e4e5 no longer is.
        let after = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2";
        assert!(premove_legal(after, "d2d4"));
        assert!(!premove_legal(after, "e4e5"));
        assert!(!premove_legal(after, "zz99"));
    }

    #[test]
    fn no_premove_board_when_the_waiting_side_would_be_in_check() {
        // Black to move and in check from the e-file rook: white cannot be "to move" here.
        let check = "4k3/8/8/8/8/8/8/4R1K1 b - - 0 1";
        assert_eq!(premove_fen(check, "white"), None);
        assert_eq!(premove_fen("garbage", "white"), None);
    }

    #[test]
    fn queued_premoves_play_out_on_the_premove_board() {
        let queue = vec!["g1f3".to_string(), "f1c4".to_string()];
        let (fen, more) = premove_board(AFTER_E4, "white", &queue).unwrap();
        // Both moves made, and White to move again for a third.
        assert!(
            fen.starts_with("rnbqkbnr/pppppppp/8/8/2B1P3/5N2/PPPP1PPP/RNBQK2R w"),
            "{fen}"
        );
        assert!(more);
    }

    #[test]
    fn a_premove_that_gives_check_ends_the_queue() {
        // Bb5+ leaves Black in check, so White cannot be "to move" again.
        let fen = "rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2";
        let (board, more) = premove_board(fen, "white", &["f1b5".to_string()]).unwrap();
        assert!(!more, "a third premove was allowed after a check");
        assert!(board.contains(" b "), "{board}");
    }

    #[test]
    fn a_premove_capture_is_shown_on_an_empty_square() {
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2";
        let (board, more) = premove_board(fen, "white", &["f3d4".into()]).unwrap();
        assert!(
            board.starts_with("rnbqkbnr/pppp1ppp/8/4p3/3NP3/8/PPPP1PPP/RNBQKB1R w"),
            "{board}"
        );
        assert!(more);
    }

    #[test]
    fn castling_brings_the_rook_and_en_passant_takes_the_pawn() {
        let castled = premove_shown("4k3/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1").unwrap();
        assert!(castled.starts_with("4k3/8/8/8/8/8/8/5RK1 "), "{castled}");
        let ep = premove_shown("4k3/8/8/3pP3/8/8/8/4K3 w - - 0 1", "e5d6").unwrap();
        assert!(ep.starts_with("4k3/8/3P4/8/8/8/8/4K3 "), "{ep}");
        let promoted = premove_shown("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1", "b7b8q").unwrap();
        assert!(promoted.starts_with("1Q2k3/8/"), "{promoted}");
    }

    #[test]
    fn a_castling_premove_shows_the_castled_king_and_rook() {
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/3P1N2/PPP1BPPP/RNBQK2R b KQkq - 1 4";
        let (board, more) = premove_board(fen, "white", &["e1g1".into()]).unwrap();
        assert!(
            board.starts_with("rnbqkbnr/pppp1ppp/8/4p3/4P3/3P1N2/PPP1BPPP/RNBQ1RK1 w"),
            "{board}"
        );
        assert!(more);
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
}
