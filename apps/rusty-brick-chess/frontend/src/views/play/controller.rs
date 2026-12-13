//! The Play page's controller: the game on the board, the page's own state
//! around it, and every transition that changes them.

use crate::latest::{Tasks, Ticket, spawn_detached};
use leptos::prelude::*;
use rbc_wire::{
    AiMatch, CoachTools, KnightLmVote, MatchChat, MatchConfig, MatchView, Player, RolledChat, Side,
};

use super::knightlm::plain;
use super::models::Models;
use super::now_ms;
use super::seats::*;
use super::setup::Setup;
use crate::ai_api::{self, MatchAction};
use crate::api as db_api;
use crate::i18n;
use crate::sound::{self, SoundEvent};
use crate::views::AppState;

/// The game on the board, and everything that changes it. Which game is on
/// the board and whether it is saved are read-only outside this file, and the
/// bookkeeping only these methods touch is private to it, so a panel opens,
/// saves or flags a game only through them.
#[derive(Clone, Copy)]
pub(super) struct Play {
    pub(super) ctx: AppState,
    tasks: Tasks,
    /// Current while the Play view exists; async work checks it before
    /// touching the view again (its signals are gone once you leave).
    alive: Ticket,
    pub(super) language: RwSignal<String>,
    pub(super) setup: Setup,
    pub(super) models: Models,
    pub(super) selected: ReadSignal<Option<String>>,
    set_selected: WriteSignal<Option<String>>,
    pub(super) detail: ReadSignal<Option<MatchView>>,
    set_detail: WriteSignal<Option<MatchView>>,
    pub(super) matches: RwSignal<Vec<AiMatch>>,
    pub(super) busy: RwSignal<bool>,
    pub(super) message: RwSignal<String>,
    /// After a model failed: offer the test bot instead.
    pub(super) offer_bot: RwSignal<bool>,
    /// The game waits on a model call this view did not start (one asked for
    /// before it was reopened): Stop is offered for it.
    pub(super) waiting_elsewhere: RwSignal<bool>,
    /// The config of the game on the board, for a rematch.
    last_config: RwSignal<Option<MatchConfig>>,
    pub(super) replay_ply: RwSignal<Option<usize>>,
    pub(super) vote: RwSignal<Option<KnightLmVote>>,
    pub(super) chat_log: RwSignal<Vec<(String, String)>>,
    /// The chat as the server rolled it: the summary and the recent messages.
    chat_ctx: RwSignal<RolledChat>,
    pub(super) chat_input: RwSignal<String>,
    pub(super) coach_marks: RwSignal<Vec<brick_chess::Shape>>,
    pub(super) coach_ply: RwSignal<Option<(usize, String)>>,
    /// A move queued (UCI) while the machine thinks; played on your turn if legal.
    pub(super) premove: RwSignal<Vec<String>>,
    /// Your move (UCI) on its way to the server. The board shows it played and
    /// takes premoves meanwhile, as it does while the machine thinks.
    pub(super) sending: RwSignal<Option<String>>,
    /// Arrows and marked squares you drew on the board (right button).
    pub(super) marks: RwSignal<Vec<brick_chess::Shape>>,
    pub(super) saved: ReadSignal<bool>,
    set_saved: WriteSignal<bool>,
    /// The Library game this one was saved as, so saving again adds no copy.
    saved_id: RwSignal<Option<i64>>,
    /// A save on its way: another waits for it instead of importing twice.
    saving: RwSignal<bool>,
    /// The game this page last showed in progress. Only a game seen to finish
    /// here is saved by itself; reopening an old one does not import it again.
    live: RwSignal<Option<String>>,
    /// The game whose end this page sounded, so it sounds once.
    ended: RwSignal<Option<String>>,
    /// The clocks (game, side) whose running low this page sounded.
    low_sounded: RwSignal<Vec<(String, Side)>>,
    /// Wall-clock time, refreshed while a timed game runs.
    pub(super) now: RwSignal<i64>,
    /// The game and ply a timeout was reported for, and the time (ms) before
    /// which it is not reported again.
    flagged: RwSignal<Option<(String, usize, i64)>>,
}

impl Play {
    /// The page's controller, made by the page with its own `tasks` and `alive`.
    pub(super) fn new(ctx: AppState, tasks: Tasks, alive: Ticket) -> Self {
        let selected = ctx.shell.play_match_id;
        let (detail, set_detail) = signal(None);
        let (saved, set_saved) = signal(false);
        Self {
            ctx,
            tasks,
            alive,
            language: ctx.settings.language,
            setup: Setup::load(),
            models: Models::new(tasks, ctx.settings.language),
            selected: selected.read_only(),
            set_selected: selected.write_only(),
            detail,
            set_detail,
            matches: RwSignal::new(Vec::new()),
            busy: RwSignal::new(false),
            message: RwSignal::new(String::new()),
            offer_bot: RwSignal::new(false),
            waiting_elsewhere: RwSignal::new(false),
            last_config: RwSignal::new(None),
            replay_ply: RwSignal::new(None),
            vote: RwSignal::new(None),
            chat_log: RwSignal::new(Vec::new()),
            chat_ctx: RwSignal::new(RolledChat::default()),
            chat_input: RwSignal::new(String::new()),
            coach_marks: RwSignal::new(Vec::new()),
            coach_ply: RwSignal::new(None),
            premove: RwSignal::new(Vec::new()),
            sending: RwSignal::new(None),
            marks: RwSignal::new(Vec::new()),
            saved,
            set_saved,
            saved_id: RwSignal::new(None),
            saving: RwSignal::new(false),
            live: RwSignal::new(None),
            ended: RwSignal::new(None),
            low_sounded: RwSignal::new(Vec::new()),
            now: RwSignal::new(now_ms()),
            flagged: RwSignal::new(None),
        }
    }

    /// Show a failure in words, in the page's language.
    fn fail(self, error: &str) {
        let language = self.language.get_untracked();
        self.waiting_elsewhere
            .set(error == rbc_wire::MODEL_CALL_BUSY);
        self.message.set(match error {
            rbc_wire::MODEL_CALL_STOPPED => i18n::t(&language, "play.stopped").to_string(),
            rbc_wire::MODEL_CALL_BUSY => i18n::t(&language, "play.call_busy").to_string(),
            _ => plain(&language, error),
        });
    }

    pub(super) fn id(self) -> Option<String> {
        self.selected.get_untracked()
    }

    pub(super) fn reload_list(self) {
        self.tasks.spawn(async move {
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
    fn show(self, id: &str, payload: MatchView) {
        if self.on_board(id) {
            self.set_detail.set(Some(payload));
        }
    }

    /// Bring back the game left on the board when the page was last open.
    pub(super) fn resume(self) {
        if let Some(id) = self.id() {
            self.load_detail(id);
        }
    }

    fn load_detail(self, id: String) {
        self.tasks.spawn(async move {
            match ai_api::get_ai_match(&id).await {
                Ok(value) => self.show(&id, value),
                Err(error) => {
                    if self.on_board(&id) {
                        self.fail(&error);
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
        self.chat_ctx.set(RolledChat::default());
        self.coach_marks.set(Vec::new());
        self.coach_ply.set(None);
        self.set_saved.set(false);
        self.saved_id.set(None);
        self.message.set(String::new());
        self.offer_bot.set(false);
        self.waiting_elsewhere.set(false);
    }

    /// What a model turn brings back: the marks and pointer the coach drew,
    /// its remark for the chat, the chat as the server rolled it, and the vote
    /// of a sampled turn. A turn without them clears what the last one drew.
    fn apply_turn(
        self,
        tools: Option<&CoachTools>,
        chat: Option<RolledChat>,
        vote: Option<KnightLmVote>,
    ) {
        let (marks, ui) = tools.map_or((&[][..], &[][..]), |tools| {
            (&tools.marks[..], &tools.ui[..])
        });
        self.coach_marks
            .set(crate::board::shapes_from_coach_marks(marks));
        self.coach_ply.set(crate::board::coach_pointer(ui));
        if let Some(text) = tools
            .and_then(|tools| tools.reply.as_deref())
            .filter(|t| !t.trim().is_empty())
        {
            self.chat_log
                .update(|log| log.push(("assistant".into(), text.to_string())));
        }
        if let Some(chat) = chat {
            self.chat_ctx.set(chat);
        }
        self.vote.set(vote);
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
            if payload.id != id || your_side(&payload).is_none() {
                return;
            }
            let Some(route) = machine_route(&payload) else {
                return;
            };
            self.busy.set(true);
            let reply = if route == "model-move" {
                let options = self.models.turn_options(self.chat_ctx.get_untracked());
                ai_api::model_match_move(&id, &options)
                    .await
                    .map(|turn| (turn.view.clone(), Some(turn)))
            } else {
                ai_api::engine_match_move(&id)
                    .await
                    .map(|view| (view, None))
            };
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            // Another game (or the setup) is on the board now: this answer is not its.
            if !self.on_board(&id) {
                return;
            }
            match reply {
                Ok((next, turn)) => {
                    if let Some(turn) = turn {
                        self.apply_turn(turn.tools.as_ref(), turn.chat, turn.knightlm_vote);
                    }
                    self.show(&id, next);
                }
                Err(error) => {
                    let bot = matches!(payload.seat(payload.turn),
                        Player::Model { provider, .. } if provider == TEST_BOT_PROVIDER);
                    self.fail(&error);
                    // Stop, or a call already running, is no failure of the model.
                    let model_failed = ![rbc_wire::MODEL_CALL_STOPPED, rbc_wire::MODEL_CALL_BUSY]
                        .contains(&error.as_str());
                    self.offer_bot
                        .set(route == "model-move" && !bot && model_failed);
                    return;
                }
            }
        }
    }

    /// Let the machine to move play, as it does after your move: in a game
    /// opened on its turn, or after its turn failed.
    pub(super) fn ask_move(self) {
        let Some(id) = self.id() else { return };
        self.message.set(String::new());
        self.tasks.spawn(self.drive(id));
    }

    fn create(self, config: MatchConfig) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.clear_game_state();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let created = ai_api::create_ai_match(&config).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            match created {
                Ok(value) => {
                    let id = value.id.clone();
                    self.last_config.set(Some(config));
                    self.set_selected.set(Some(id.clone()));
                    self.set_detail.set(Some(value));
                    self.reload_list();
                    self.drive(id).await;
                }
                Err(error) => self.fail(&error),
            }
        });
    }

    /// Start the game the setup panel describes.
    pub(super) fn start(self) {
        if self.busy.get_untracked() {
            return;
        }
        let opponent = self.setup.opponent.get_untracked();
        let competitive = self.setup.competitive();
        let you = self.setup.your_side();
        let time = time_for(opponent, self.setup.time.get_untracked());
        let chess960 = self.setup.chess960();
        self.setup.save();
        match opponent {
            Opponent::Person => self.create(match_config(
                opponent,
                person("Black"),
                you,
                time,
                false,
                chess960,
            )),
            Opponent::Engine => {
                let seat = engine_seat(self.setup.elo.get_untracked());
                self.create(match_config(opponent, seat, you, time, false, chess960));
            }
            Opponent::Ai => {
                let key = self.setup.ai.get_untracked();
                let default_model = self.ctx.settings.settings_model.get_untracked();
                let lang = self.language.get_untracked();
                self.busy.set(true);
                self.message.set(String::new());
                self.tasks.spawn(async move {
                    let seat = self.models.seat_for(&key, &default_model, &lang).await;
                    self.busy.set(false);
                    match seat {
                        Ok(seat) => {
                            self.create(match_config(opponent, seat, you, time, competitive, None))
                        }
                        Err(error) => {
                            self.fail(&error);
                            self.offer_bot.set(key != "bot");
                        }
                    }
                });
            }
            Opponent::Watch => self.watch(),
        }
    }

    /// Two models play each other, White's and Black's as the setup chose
    /// them; the game is stepped by hand.
    fn watch(self) {
        let (white, black) = (
            self.setup.watch_white.get_untracked(),
            self.setup.ai.get_untracked(),
        );
        let watch = self.setup.watch_settings();
        let default_model = self.ctx.settings.settings_model.get_untracked();
        let lang = self.language.get_untracked();
        self.busy.set(true);
        self.message.set(String::new());
        self.tasks.spawn(async move {
            let seats = async {
                let white = self.models.seat_for(&white, &default_model, &lang).await?;
                let black = self.models.seat_for(&black, &default_model, &lang).await?;
                Ok::<_, String>((white, black))
            }
            .await;
            // Back to idle first: `create` does nothing while Play is busy.
            self.busy.set(false);
            match seats {
                Ok((white, black)) => self.create(watch_config(white, black, watch)),
                Err(error) => self.fail(&error),
            }
        });
    }

    /// Play the test bot instead of a model that failed.
    pub(super) fn use_bot(self) {
        self.setup.ai.set("bot".into());
        self.setup.opponent.set(Opponent::Ai);
        self.offer_bot.set(false);
        self.start();
    }

    pub(super) fn play_move(self, uci: String) {
        let Some(id) = self.id() else { return };
        self.replay_ply.set(None);
        self.busy.set(true);
        self.sending.set(Some(uci.clone()));
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::play_match_move(&id, &uci).await;
            if !self.alive.current() {
                return;
            }
            self.sending.set(None);
            self.busy.set(false);
            match reply {
                Ok(next) => {
                    self.show(&id, next);
                    self.reload_list();
                    self.drive(id).await;
                }
                Err(error) => {
                    self.fail(&error);
                    self.load_detail(id);
                }
            }
        });
    }

    /// An action that changes the game: resign, draw, watch steps.
    pub(super) fn act(self, action: MatchAction) {
        let Some(id) = self.id() else { return };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_action(&id, action).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            let current = self.on_board(&id);
            match reply {
                Ok(next) => {
                    if matches!(action, MatchAction::Step(_)) && current {
                        self.apply_turn(None, None, None);
                    }
                    match next {
                        Some(next) => self.show(&id, next),
                        None => self.load_detail(id),
                    }
                    self.reload_list();
                }
                Err(error) => {
                    if current {
                        self.fail(&error);
                    }
                }
            }
        });
    }

    /// Take back your last move. Against a machine on your turn, its reply
    /// goes too, so it is your move again.
    pub(super) fn takeback(self) {
        let Some(id) = self.id() else { return };
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let plies = payload.moves.len();
        let twice = your_side(&payload) == Some(payload.turn) && plies >= 2;
        self.busy.set(true);
        self.message.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let mut last = None;
            for _ in 0..if twice { 2 } else { 1 } {
                let reply = ai_api::take_back(&id).await;
                if !self.alive.current() {
                    return;
                }
                match reply {
                    Ok(taken) => last = Some(taken.view),
                    Err(error) => {
                        self.fail(&error);
                        break;
                    }
                }
            }
            self.busy.set(false);
            match last {
                Some(next) => {
                    sound::play(SoundEvent::Confirmation);
                    self.show(&id, next);
                }
                None => self.load_detail(id),
            }
        });
    }

    pub(super) fn resign(self) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let color = your_side(&payload).unwrap_or(payload.turn);
        self.act(MatchAction::Resign(color));
    }

    /// The same opponent again. Against a machine, colours swap.
    pub(super) fn rematch(self) {
        let config = self.last_config.get_untracked().or_else(|| {
            let id = self.id()?;
            self.matches.with_untracked(|rows| {
                rows.iter()
                    .find(|row| row.id == id)
                    .and_then(|row| row.config.clone())
            })
        });
        let Some(mut config) = config else {
            self.message
                .set(i18n::t(&self.language.get_untracked(), "play.no_setup").into());
            return;
        };
        if is_person(&config.white) != is_person(&config.black) {
            std::mem::swap(&mut config.white, &mut config.black);
        }
        self.create(config);
    }

    pub(super) fn new_game(self) {
        self.set_selected.set(None);
        self.set_detail.set(None);
        self.last_config.set(None);
        self.clear_game_state();
    }

    /// Put a game from the recent list on the board. A rematch of it uses the
    /// setup stored with it, not the last game's.
    pub(super) fn open(self, id: String) {
        self.clear_game_state();
        self.last_config.set(None);
        self.set_selected.set(Some(id.clone()));
        self.load_detail(id);
    }

    /// The panel shows `payload`. A game in progress is marked as seen live;
    /// one seen live sounds its end once, and goes to the Library by itself.
    /// Tournament games are kept by the tournament.
    pub(super) fn shown(self, payload: &MatchView) {
        if payload.result.is_none() {
            self.live.set(self.selected.get_untracked());
            return;
        }
        let seen_live = self.live.get_untracked().is_some()
            && self.live.get_untracked() == self.selected.get_untracked();
        if seen_live && self.ended.get_untracked().as_ref() != Some(&payload.id) {
            self.ended.set(Some(payload.id.clone()));
            if let Some(end) = end_sound(payload) {
                sound::play(end);
            }
        }
        if !payload.tournament
            && !payload.moves.is_empty()
            && seen_live
            && !self.saved.get_untracked()
        {
            self.save(Then::Stay);
        }
    }

    /// Put the game in the library (once), then go where `then` says.
    pub(super) fn save(self, then: Then) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let lang = self.language.get_untracked();
        let pgn = named_pgn(&lang, &payload);
        let ply = self
            .replay_ply
            .get_untracked()
            .unwrap_or(payload.moves.len());
        let ctx = self.ctx;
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
                            self.message
                                .set(i18n::t(&lang, "play.nothing_saved").into());
                            return;
                        }
                        Ok(ids) => ids[0],
                        Err(error) => {
                            self.fail(&error);
                            return;
                        }
                    }
                }
            };
            self.set_saved.set(true);
            self.saved_id.set(Some(id));
            if then == Then::Stay {
                return;
            }
            match db_api::get_game(id).await {
                Ok(game) if then == Then::Review => {
                    let title = crate::views::review::review_title(&lang, &game.white, &game.black);
                    crate::handlers::open_review(ctx)((id, title));
                }
                Ok(game) => crate::handlers::open_game_at(ctx)((game, ply)),
                Err(error) => self.fail(&error),
            }
        });
    }

    pub(super) fn send_chat(self) {
        let text = self.chat_input.get_untracked().trim().to_string();
        let Some(id) = self.id() else { return };
        if text.is_empty() || self.busy.get_untracked() {
            return;
        }
        self.chat_input.set(String::new());
        self.chat_log
            .update(|log| log.push(("user".into(), text.clone())));
        self.busy.set(true);
        let chat = self.chat_ctx.get_untracked();
        let body = MatchChat {
            message: text,
            coach: self.models.coach_ref(),
            summary: chat.summary,
            history: chat.recent,
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let reply = ai_api::match_chat(&id, &body).await;
            if !self.alive.current() {
                return;
            }
            self.busy.set(false);
            if !self.on_board(&id) {
                return;
            }
            match reply {
                Ok(answer) => {
                    self.chat_log
                        .update(|log| log.push(("assistant".into(), answer.reply)));
                    self.chat_ctx.set(answer.chat);
                }
                Err(error) => self.fail(&error),
            }
        });
    }

    /// Called as the clocks run: a person's clock that runs low warns once.
    pub(super) fn check_low_time(self) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        let Some(side) = low_clock(&payload, now_ms()) else {
            return;
        };
        let clock = (payload.id, side);
        if self
            .low_sounded
            .with_untracked(|done| done.contains(&clock))
        {
            return;
        }
        self.low_sounded.update(|done| done.push(clock));
        sound::play(SoundEvent::LowTime);
    }

    /// Called as the clocks run: report a flag once, so the server ends the game.
    pub(super) fn check_flag(self) {
        let Some(payload) = self.detail.get_untracked() else {
            return;
        };
        if payload.result.is_some() {
            return;
        }
        let now = now_ms();
        let Some((white, black)) = live_clocks(&payload, now) else {
            return;
        };
        let out = if payload.turn == Side::Black {
            black
        } else {
            white
        };
        let id = payload.id;
        let plies = payload.moves.len();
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
            let reply = ai_api::tick_match(&id).await;
            if !self.alive.current() {
                return;
            }
            let over = matches!(&reply, Ok(next) if next.result.is_some());
            if !over {
                // Again in a second: the report failed, or the server's clock
                // still had time left.
                self.flagged
                    .set(Some((id.clone(), plies, now_ms() + 1_000)));
            }
            match reply {
                Ok(next) => {
                    // Over on time: an error the live game showed is moot now.
                    if over && self.on_board(&id) {
                        self.message.set(String::new());
                    }
                    self.show(&id, next);
                    self.reload_list();
                }
                Err(error) => {
                    if self.on_board(&id) {
                        self.fail(&error);
                    }
                }
            }
        });
    }
}

/// Where saving a finished game leads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    Stay,
    Analyse,
    Review,
}
