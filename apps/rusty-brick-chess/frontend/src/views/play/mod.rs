//! The Play screen. The board is the hero, with a player bar and clock above
//! and below it; one panel beside it goes from setting up a game, to the game
//! (moves, actions, chat), to the result.
//!
//! The opponent is a person at this device, an engine at a chosen strength, or
//! an AI model. Every game goes through the match routes (`/api/ai/matches/...`).
//! `controller` holds the game and what changes it; `seats` and `premove` hold
//! the pure parts (configs, names, clocks, results, premoves).

mod board;
mod controller;
mod knightlm;
mod models;
mod panels;
mod premove;
pub mod seats;
mod setup;

use crate::latest::Tasks;
use leptos::prelude::*;
use rbc_wire::RolledChat;

use crate::i18n;
use crate::views::AppState;
use board::{board, play_keys, player_bar};
use controller::Play;
use models::Models;
use panels::{game_panel, result_panel};
use premove::premove_legal;
use seats::your_color;
use setup::{Setup, setup_panel};

fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

pub fn play(ctx: AppState) -> impl IntoView {
    let language = ctx.settings.language;
    let tasks = Tasks::new();
    let alive = crate::latest::alive();
    let play = Play {
        ctx,
        tasks,
        alive,
        language,
        setup: Setup::load(),
        models: Models::new(tasks),
        selected: ctx.shell.play_match_id,
        detail: RwSignal::new(None),
        matches: RwSignal::new(Vec::new()),
        busy: RwSignal::new(false),
        message: RwSignal::new(String::new()),
        offer_bot: RwSignal::new(false),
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
        if payload.result.is_some() {
            play.premove.set(Vec::new());
            return;
        }
        if payload.turn.as_str() != you {
            return;
        }
        let fen = payload.fen;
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
                    .is_some_and(|p| p.clock.is_some() && p.result.is_none())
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
                    Some(payload) if payload.result.is_none() => {
                        play.live.set(play.selected.get_untracked());
                        game_panel(play, payload).into_any()
                    }
                    Some(payload) => result_panel(play, payload).into_any(),
                }}
            </aside>
        </section>
    }
}
