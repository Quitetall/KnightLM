//! The stage: the board between two player bars, and the keys that step
//! through the game on it.

use leptos::prelude::*;
use rbc_wire::{Player, Side};

use super::controller::Play;
use super::premove::{after_move, premove_board};
use super::seats::*;
use crate::board::Board;
use crate::i18n;

/// The seat, side and clock a player bar shows, before or during a game.
/// The bottom bar is the side the board faces.
fn bar_seat(play: Play, top: bool) -> (Player, Side, Option<i64>, bool) {
    match play.detail.get() {
        Some(payload) => {
            let bottom = orientation(&payload, play.setup.turn_board.get());
            let side = if top { bottom.other() } else { bottom };
            let clocks = live_clocks(&payload, play.now.get());
            let clock = clocks.map(|(white, black)| match side {
                Side::White => white,
                Side::Black => black,
            });
            let running = payload.result.is_none() && payload.turn == side && clock.is_some();
            (payload.seat(side).clone(), side, clock, running)
        }
        None => {
            let you = play.setup.facing();
            let side = if top { you.other() } else { you };
            // A model chosen by its key, before the seat behind it is resolved.
            let model = |key: String| match key.as_str() {
                "bot" => model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL),
                "knightlm" | "lamu" => model_seat("", "knightlm"),
                _ => model_seat("", i18n::t(&play.language.get(), "play.ai_model")),
            };
            let seat = match play.setup.opponent.get() {
                Opponent::Person => person(match side {
                    Side::White => "White",
                    Side::Black => "Black",
                }),
                Opponent::Watch => model(match side {
                    Side::White => play.setup.watch_white.get(),
                    Side::Black => play.setup.ai.get(),
                }),
                _ if side == you => person("You"),
                Opponent::Engine => engine_seat(play.setup.elo.get()),
                Opponent::Ai => model(play.setup.ai.get()),
            };
            let clock = match play.setup.opponent.get() {
                Opponent::Ai | Opponent::Watch => None,
                _ => time_control(play.setup.time.get())
                    .and_then(|control| i64::try_from(control.initial_ms).ok()),
            };
            (seat, side, clock, false)
        }
    }
}

pub(super) fn player_bar(play: Play, top: bool) -> impl IntoView {
    let (seat, side, clock, running) = bar_seat(play, top);
    let lang = play.language.get();
    let piece = seat_piece(&seat, side);
    let low = clock.is_some_and(|ms| ms < LOW_TIME_MS);
    let clock_class = match (running, low) {
        (true, true) => "play-clock run low",
        (true, false) => "play-clock run",
        _ => "play-clock",
    };
    view! {
        <div class=if top { "player-bar top" } else { "player-bar bottom" } data-color=side.as_str()>
            <span class="player-avatar" inner_html=crate::board::piece_icon(&piece)></span>
            <span class="player-who">
                <b class="player-name">{seat_name(&lang, &seat)}</b>
                <small class="player-detail">{seat_detail(&lang, &seat)}</small>
            </span>
            {clock.map(|ms| view! {
                <span class=clock_class data-clock=side.as_str() role="timer">{clock_text(ms)}</span>
            })}
        </div>
    }
}

/// ← → step through the game, Home and End jump to its ends (your keybinds),
/// Esc drops a queued premove. Keys typed into a field are text.
pub(super) fn play_keys(play: Play) {
    let keybinds = play.ctx.settings.keybinds;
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
            .with_untracked(|d| d.as_ref().map(|p| p.moves.len()))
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
    /// The board's rules: "chess960" castles the Chess960 way.
    variant: &'static str,
    facing: Side,
    locked: bool,
    premoving: bool,
    last_move: Option<brick_chess::Shape>,
    premove_marks: Vec<brick_chess::Shape>,
}

fn board_state(play: Play) -> Option<BoardState> {
    let payload = play.detail.get()?;
    let moves = payload.moves.len();
    let replay = play.replay_ply.get().filter(|ply| *ply < moves);
    let pgn = payload.pgn.clone();
    let live_fen = payload.fen.clone();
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
        .and_then(|index| payload.moves.get(index))
        .map(|mv| mv.uci.as_str())
        .and_then(crate::board::uci_squares)
        .map(|(from, to)| brick_chess::Shape::Highlight {
            squares: vec![from.to_owned(), to.to_owned()],
            color: "last".into(),
        });
    let your_turn = matches!(payload.seat(payload.turn), Player::Human { .. });
    let read_only =
        payload.result.is_some() || !your_turn || replay.is_some() || payload.tournament;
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
        Some(_) => your_side(&payload).is_some_and(|you| {
            payload.result.is_none()
                && matches!(
                    payload.seat(you.other()),
                    Player::Engine { .. } | Player::Model { .. }
                )
        }),
        None => machine_route(&payload).is_some(),
    };
    let premove_side =
        your_side(&payload).filter(|_| machine_next && replay.is_none() && !payload.tournament);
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
    let variant = if payload.ruleset == rbc_wire::CHESS960_RULESET {
        "chess960"
    } else {
        "standard"
    };
    Some(BoardState {
        fen,
        variant,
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
pub(super) fn board(play: Play) -> impl IntoView {
    let language = play.language;
    if play.detail.with_untracked(Option::is_none) {
        return view! {
            <div class="play-board">
                <Board
                    pgn=Signal::derive(String::new)
                    load_fen=Signal::derive(move || Some((START_FEN.to_string(), "standard".into())))
                    orientation=Signal::derive(move || play.setup.facing().as_str().to_string())
                    board_only=true
                    resize_key="play"
                    read_only=true
                />
            </div>
        }
        .into_any();
    }
    let state = Memo::new(move |_| board_state(play));
    let position = Memo::new(move |_| {
        state.with(|s| s.as_ref().map(|s| (s.fen.clone(), s.variant.to_string())))
    });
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
                load_fen=Signal::derive(move || position.get())
                orientation=Signal::derive(move || {
                    state.with(|s| s.as_ref().map_or(Side::White, |s| s.facing)).as_str().to_string()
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
