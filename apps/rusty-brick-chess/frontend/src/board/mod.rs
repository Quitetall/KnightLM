use brick_chess::pieces::{PieceSet, piece_markup};
use brick_chess::scene::{Color, Kind, index_to_name, name_to_index};
use brick_chess::{Command, Orientation, Shape, Widget};

use crate::focus::focus_soon;
use crate::model::white_to_move;
use crate::sound::{self, SoundEvent};
use gloo_timers::callback::Timeout;
use leptos::html::Div;
use leptos::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

mod ghost;
mod keybinds;
mod material;
mod play;
mod shapes;

use ghost::*;
pub use keybinds::*;
use material::*;
use play::*;
pub use play::{piece_icon, uci_squares};
pub use shapes::*;

// ---------------------------------------------------------------------------

/// The look and keys chosen in Settings, which a board follows for every part
/// of it the caller does not set.
#[derive(Clone, Copy)]
pub struct BoardLook {
    pub theme: Signal<String>,
    pub pieces: Signal<String>,
    pub light: Signal<String>,
    pub dark: Signal<String>,
    pub coords: Signal<bool>,
    pub lang: Signal<String>,
    pub keybinds: Signal<Keybinds>,
}

#[component]
pub fn Board(
    #[prop(into)] pgn: Signal<String>,
    #[prop(optional)] title: Option<Signal<String>>,
    #[prop(optional)] on_position: Option<Callback<String>>,
    #[prop(optional)] on_variant: Option<Callback<String>>,
    #[prop(optional)] on_ply: Option<Callback<usize>>,
    /// The line on the board (SAN) and its PGN, whenever the line changes.
    #[prop(optional)]
    on_moves: Option<Callback<(Vec<String>, String)>>,
    /// A pasted PGN with variations, comments or NAGs, which the board's line
    /// would lose: the parent keeps it whole instead of the board loading it.
    #[prop(optional)]
    on_annotated_pgn: Option<Callback<String>>,
    #[prop(optional)] goto: Option<Signal<Option<usize>>>,
    #[prop(optional)] play: Option<Signal<Option<String>>>,
    /// A position to show: its FEN and variant.
    #[prop(optional)]
    load_fen: Option<Signal<Option<(String, String)>>>,
    #[prop(optional)] on_move: Option<Callback<(String, String, String)>>,
    #[prop(optional)] on_play: Option<Callback<(String, String, String)>>,
    /// A move from `play` ended the game: its result and the reason. The board
    /// has the whole game, so it knows a fifth repetition and the 75-move rule,
    /// which the position alone does not show.
    #[prop(optional)]
    on_game_over: Option<Callback<(String, String)>>,
    #[prop(optional)] animate_last: Option<Signal<bool>>,
    #[prop(optional)] animation_ms: Option<Signal<u32>>,
    #[prop(optional)] keybinds: Option<Signal<Keybinds>>,
    /// Ignore pointer input (engine-vs-engine boards).
    #[prop(optional)]
    read_only: bool,
    #[prop(optional)] board_only: bool,
    #[prop(optional)] interaction_disabled: Option<Signal<bool>>,
    /// While true, moves are premoves: any square the piece's pattern reaches
    /// is taken (see `premove_uci`), nothing is played on the board, and
    /// `on_move` hears the move with an empty SAN.
    #[prop(optional)]
    premove: Option<Signal<bool>>,
    #[prop(optional)] shapes: Option<Signal<Vec<Shape>>>,
    #[prop(optional)] on_shape: Option<Callback<Shape>>,
    #[prop(optional, into)] theme: Option<Signal<String>>,
    #[prop(optional, into)] pieces: Option<Signal<String>>,
    #[prop(optional, into)] orientation: Option<Signal<String>>,
    /// Custom square colours (CSS colours) used when the theme is `custom`.
    #[prop(optional)]
    light_color: Option<Signal<String>>,
    #[prop(optional)] dark_color: Option<Signal<String>>,
    /// Show rank/file coordinates in the corners.
    #[prop(optional)]
    coords: Option<Signal<bool>>,
    /// UI language for the board's own labels.
    #[prop(optional)]
    lang: Option<Signal<String>>,
    #[prop(optional)] on_theme: Option<Callback<String>>,
    #[prop(optional)] on_pieces: Option<Callback<String>>,
    /// White's share of an eval bar (0 to 100) and its label; shows the bar.
    #[prop(optional)]
    eval: Option<Signal<Option<(f64, String)>>>,
    /// Show a resize grip; the size is remembered on this device under this name.
    #[prop(optional)]
    resize_key: Option<&'static str>,
) -> impl IntoView {
    let look = use_context::<BoardLook>();
    let theme = theme.or_else(|| look.map(|l| l.theme));
    let pieces = pieces.or_else(|| look.map(|l| l.pieces));
    let light_color = light_color.or_else(|| look.map(|l| l.light));
    let dark_color = dark_color.or_else(|| look.map(|l| l.dark));
    let coords = coords.or_else(|| look.map(|l| l.coords));
    let lang = lang.or_else(|| look.map(|l| l.lang));
    let keybinds = keybinds.or_else(|| look.map(|l| l.keybinds));
    let widget = RwSignal::new(Widget::new());
    let alive = crate::latest::alive();
    let lang = move || {
        lang.map(|signal| signal.get())
            .unwrap_or_else(|| "en".to_owned())
    };
    let piece_html = move |kind: Kind, color: Color| -> String {
        pieces
            .and_then(|signal| custom_piece_img(&signal.get(), piece_code(kind, color)))
            .unwrap_or_else(|| piece_svg(widget.with_untracked(|w| w.pieces()), kind, color))
    };
    let move_cb = on_move;
    let input_disabled =
        move || read_only || interaction_disabled.is_some_and(|signal| signal.get_untracked());
    let premoving = move || premove.is_some_and(|signal| signal.get_untracked());
    // The moves from `from` to `to`: legal ones, or the premove while premoving.
    let move_cands = move |from: usize, to: usize| -> Vec<String> {
        if premoving() {
            widget
                .with_untracked(|w| premove_uci(&w.scene().board, from, to))
                .into_iter()
                .collect()
        } else {
            widget.with_untracked(|w| candidates(w, from, to))
        }
    };

    // The PGN this board last reported through `on_moves`. A parent that
    // stores it hands it back through `pgn`; that is not a new game to load.
    let reported = StoredValue::new(String::new());

    // Load a PGN pushed by the parent (e.g. a game picked in the database).
    Effect::new(move |_| {
        let text = pgn.get();
        if !text.trim().is_empty() && reported.with_value(|r| *r != text) {
            widget.update(|w| {
                w.apply(Command::LoadPgn { pgn: text });
            });
        }
    });

    if let Some(cb) = on_moves {
        // A loaded FEN changes the line without changing its moves.
        let line = Memo::new(move |_| {
            widget.with(|w| (w.initial_fen(), w.variant().to_owned(), w.san_moves()))
        });
        Effect::new(move |_| {
            let (_, _, sans) = line.get();
            let text = widget.with_untracked(|w| w.to_pgn());
            reported.set_value(text.clone());
            cb.run((sans, text));
        });
    }

    // Report the current FEN upward for the engine panel. Every widget update
    // (a theme change, a refused FEN) touches the widget, so the reports go
    // through memos: a parent hears about a position only when it changes.
    if let Some(cb) = on_position {
        let fen = Memo::new(move |_| widget.with(|w| w.fen()));
        Effect::new(move |_| cb.run(fen.get()));
    }

    if let Some(cb) = on_variant {
        let variant = Memo::new(move |_| widget.with(|w| w.variant().to_owned()));
        Effect::new(move |_| {
            let variant = variant.get();
            cb.run(if variant == "chess" {
                "standard".into()
            } else {
                variant
            });
        });
    }

    // Report the current ply (history index) upward for the analysis tree.
    if let Some(cb) = on_ply {
        Effect::new(move |_| {
            let ply = widget.with(|w| w.history_index());
            cb.run(ply);
        });
    }

    if let Some(load_fen) = load_fen {
        Effect::new(move |_| {
            if let Some((fen, variant)) = load_fen.get() {
                widget.update(|w| {
                    // On a board that takes premoves, the position changes under you as the
                    // other side moves. A piece you picked up stays picked up while it still
                    // stands on its square and can move.
                    let held = premove.and_then(|_| {
                        let square = w.selection()?.to_owned();
                        let piece = w.scene().board[name_to_index(&square)?]?;
                        Some((square, piece))
                    });
                    w.apply(Command::SetVariant { variant });
                    w.apply(Command::LoadFen { fen });
                    if let Some((square, piece)) = held
                        && name_to_index(&square).and_then(|at| w.scene().board[at]) == Some(piece)
                    {
                        w.apply(Command::Select { square });
                    }
                });
            }
        });
    }

    // Saved appearance (Settings) and forced orientation (puzzles).
    if let Some(theme) = theme {
        Effect::new(move |_| {
            let value = theme.get();
            widget.update(move |w| {
                w.apply(Command::SetTheme { theme: value });
            });
        });
    }
    if let Some(pieces) = pieces {
        Effect::new(move |_| {
            let value = pieces.get();
            let value = if value.starts_with("custom:") {
                "cburnett".to_owned()
            } else {
                value
            };
            widget.update(move |w| {
                w.apply(Command::SetPieces { pieces: value });
            });
        });
    }
    if let Some(orientation) = orientation {
        Effect::new(move |_| {
            let value = orientation.get();
            widget.update(move |w| {
                w.apply(Command::Orient { color: value });
            });
        });
    }

    let drag: RwSignal<Option<Drag>> = RwSignal::new(None);
    let drag_from: RwSignal<Option<usize>> = RwSignal::new(None);
    let dragged = RwSignal::new(false);
    let shape_from: RwSignal<Option<usize>> = RwSignal::new(None);
    let drop_role: RwSignal<Option<char>> = RwSignal::new(None);
    let board_px: RwSignal<Option<f64>> = RwSignal::new(resize_key.and_then(read_board_px));
    let wrap_ref = NodeRef::<leptos::html::Div>::new();
    let resize_from: StoredValue<Option<(f64, f64, f64)>> = StoredValue::new(None);
    let set_px = move |px: Option<f64>| {
        let px = px.map(|p| p.clamp(MIN_BOARD_PX, MAX_BOARD_PX));
        board_px.set(px);
        if let Some(key) = resize_key {
            write_board_px(key, px);
        }
    };
    let wrap_width = move || {
        wrap_ref
            .get_untracked()
            .map(|el| el.get_bounding_client_rect().width())
            .unwrap_or(480.0)
    };
    let promo: RwSignal<Option<(usize, usize)>> = RwSignal::new(None);
    let status: RwSignal<String> = RwSignal::new(String::new());
    let fen_input: RwSignal<String> = RwSignal::new(String::new());
    // Each board's FEN box needs its own id for its label.
    let fen_id = BOARD_IDS.with(|n| {
        n.set(n.get() + 1);
        format!("board-fen-{}", n.get())
    });
    let pgn_input: RwSignal<String> = RwSignal::new(String::new());
    let show_pgn: RwSignal<bool> = RwSignal::new(false);
    let moves_ref = NodeRef::<leptos::html::Div>::new();
    let board_ref = NodeRef::<Div>::new();
    let ghost_ref = NodeRef::<Div>::new();
    // A board taken down mid-drag must not leave its floating piece behind: the
    // renderer may hand the same element to the board that replaces it.
    on_cleanup(move || {
        if let Some(Some(ghost)) = ghost_ref.try_get_untracked()
            && let Ok(ghost) = ghost.dyn_into::<web_sys::HtmlElement>()
        {
            let _ = ghost.style().set_property("display", "none");
        }
    });
    let promotion_ref = NodeRef::<Div>::new();
    let focus_square = move |idx: usize| {
        focus_soon(move || {
            let board = board_ref.try_get_untracked().flatten()?;
            let square = format!("[data-square='{}']", index_to_name(idx));
            board.query_selector(&square).ok().flatten()
        });
    };
    Effect::new(move |_| {
        if promo.get().is_some() {
            focus_soon(move || {
                let dialog = promotion_ref.try_get_untracked().flatten()?;
                dialog.query_selector("button").ok().flatten()
            });
        }
    });

    // The system's reduced-motion setting wins over any chosen speed.
    let anim_ms = move || {
        if crate::look::reduced_motion() {
            0
        } else {
            animation_ms.map(|s| s.get()).unwrap_or(0).min(1000)
        }
    };

    // Keep the current move visible as the game advances.
    Effect::new(move |_| {
        let _ = widget.with(|w| w.history_index());
        if let Some(el) = moves_ref.get()
            && let Ok(Some(cur)) = el.query_selector(".move.current")
        {
            cur.scroll_into_view_with_bool(false);
        }
    });

    let select_square = move |idx: usize| {
        sound::play(SoundEvent::Select);
        widget.update(|w| {
            w.apply(Command::Select {
                square: index_to_name(idx),
            });
        });
    };

    // A move made on this board: played, sounded, described and reported.
    let play_by_hand = move |uci: &str| {
        let events = play_uci(widget, uci);
        status.set(describe(&events));
        report_moves(move_cb, &events);
    };

    let attempt = move |from: usize, to: usize| {
        if input_disabled() {
            return;
        }
        let cands = move_cands(from, to);
        if cands.is_empty() {
            return;
        }
        if premoving() {
            // A premove is the parent's to queue and show.
            widget.update(|w| {
                w.apply(Command::Select {
                    square: String::new(),
                });
            });
            if let Some(cb) = move_cb {
                let fen = widget.with_untracked(|w| w.fen());
                cb.run((cands[0].clone(), String::new(), fen));
            }
            return;
        }
        if is_promotion(&cands) {
            promo.set(Some((from, to)));
            return;
        }
        play_by_hand(&cands[0]);
    };

    let square_at = move |ev: &leptos::ev::PointerEvent| -> Option<usize> {
        let board = board_ref.get()?;
        let rect = board.get_bounding_client_rect();
        let width = rect.width();
        let height = rect.height();
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = ev.client_x() as f64 - rect.left();
        let y = ev.client_y() as f64 - rect.top();
        if x < 0.0 || y < 0.0 || x >= width || y >= height {
            return None;
        }
        let col = ((x / width) * 8.0).floor().clamp(0.0, 7.0) as usize;
        let row = ((y / height) * 8.0).floor().clamp(0.0, 7.0) as usize;
        Some(widget.with(|w| w.scene().square_at(row * 8 + col)))
    };

    let square_center = move |idx: usize| -> Option<(f64, f64, f64)> {
        let board = board_ref.get()?;
        let rect = board.get_bounding_client_rect();
        let size = rect.width() / 8.0;
        if size <= 0.0 {
            return None;
        }
        let sc = widget.with_untracked(|w| w.scene());
        let file = (idx % 8) as f64;
        let rank = (idx / 8) as f64;
        let (col, row) = match sc.orientation {
            Orientation::White => (file, 7.0 - rank),
            Orientation::Black => (7.0 - file, rank),
        };
        Some((
            rect.left() + (col + 0.5) * size,
            rect.top() + (row + 0.5) * size,
            size,
        ))
    };

    let animate_back = move |from: usize| {
        if anim_ms() == 0 {
            hide_ghost(&ghost_ref);
            drag_from.set(None);
            return;
        }
        if let Some((x, y, size)) = square_center(from) {
            slide_ghost(&ghost_ref, size, x, y);
            later(120, alive, move || {
                hide_ghost(&ghost_ref);
                drag_from.set(None);
            });
        } else {
            hide_ghost(&ghost_ref);
            drag_from.set(None);
        }
    };

    let animate_move = move |from: usize, to: usize| {
        if anim_ms() == 0 {
            hide_ghost(&ghost_ref);
            drag_from.set(None);
            attempt(from, to);
            return;
        }
        let cands = move_cands(from, to);
        if cands.is_empty() {
            hide_ghost(&ghost_ref);
            drag_from.set(None);
            return;
        }
        if is_promotion(&cands) && !premoving() {
            hide_ghost(&ghost_ref);
            drag_from.set(None);
            promo.set(Some((from, to)));
            return;
        }
        let Some((fx, fy, size)) = square_center(from) else {
            attempt(from, to);
            return;
        };
        let Some((tx, ty, _)) = square_center(to) else {
            attempt(from, to);
            return;
        };
        let piece = widget.with(|w| w.scene().board[from]);
        if let Some(p) = piece {
            let html = piece_html(p.kind, p.color);
            show_ghost(&ghost_ref, &html, size, fx, fy);
            drag_from.set(Some(from));
            let ms = anim_ms();
            later(10, alive, move || slide_ghost(&ghost_ref, size, tx, ty));
            later(ms + 15, alive, move || {
                attempt(from, to);
                hide_ghost(&ghost_ref);
                drag_from.set(None);
            });
        } else {
            attempt(from, to);
        }
    };

    let on_board_down = move |ev: leptos::ev::PointerEvent| {
        // Drawing (right button) is not moving: a board that takes shapes takes
        // them while its pieces are locked too, as in a game while the other side thinks.
        if ev.button() == 2 && (on_shape.is_some() || !input_disabled()) {
            if let Some(idx) = square_at(&ev) {
                shape_from.set(Some(idx));
            }
            return;
        }
        if input_disabled() {
            return;
        }
        let Some(idx) = square_at(&ev) else { return };
        if ev.button() != 0 {
            return;
        }
        // A picked-up Chess960 king pressed onto its own rook castles: the
        // release plays it, so the press does not pick the rook up instead.
        if !premoving() && widget.with(|w| press_plays_selection(w, idx)) {
            return;
        }
        let sc = widget.with(|w| w.scene());
        let turn = widget.with(turn_color);
        if let Some(p) = sc.board[idx]
            && p.color == turn
        {
            let size = square_center(idx).map(|(_, _, s)| s).unwrap_or(40.0);
            let x = ev.client_x() as f64;
            let y = ev.client_y() as f64;
            let html = piece_html(p.kind, p.color);
            show_ghost(&ghost_ref, &html, size, x, y);
            select_square(idx);
            drag_from.set(Some(idx));
            dragged.set(false);
            if let Some(target) = ev.current_target()
                && let Ok(el) = target.dyn_into::<web_sys::Element>()
            {
                let _ = el.set_pointer_capture(ev.pointer_id());
            }
            drag.set(Some(Drag {
                from: idx,
                pointer_id: ev.pointer_id(),
                size,
                start_x: x,
                start_y: y,
            }));
        }
    };

    // Coalesce pointer samples into one transform write per animation frame.
    // Browsers can deliver pointermove faster than the compositor paints, so
    // writing style on every event wastes frames and shows up as jitter.
    let pending_xy: Rc<Cell<Option<(f64, f64)>>> = Rc::new(Cell::new(None));
    let frame_scheduled: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let frame_cb: Rc<Closure<dyn FnMut()>> = {
        let pending = Rc::clone(&pending_xy);
        let scheduled = Rc::clone(&frame_scheduled);
        Rc::new(Closure::<dyn FnMut()>::new(move || {
            scheduled.set(false);
            let Some((x, y)) = pending.take() else {
                return;
            };
            let Some(d) = drag.get_untracked() else {
                return;
            };
            if let Some(ghost) = ghost_element(&ghost_ref) {
                move_ghost(&ghost, d.size, x, y);
            }
        }))
    };
    let schedule_ghost = {
        let pending = Rc::clone(&pending_xy);
        let scheduled = Rc::clone(&frame_scheduled);
        let callback = Rc::clone(&frame_cb);
        move |x: f64, y: f64| {
            pending.set(Some((x, y)));
            if !scheduled.replace(true)
                && let Some(window) = web_sys::window()
            {
                let function: &wasm_bindgen::JsValue = (*callback).as_ref();
                let function: &js_sys::Function = function.unchecked_ref();
                let _ = window.request_animation_frame(function);
            }
        }
    };

    let on_board_move = move |ev: leptos::ev::PointerEvent| {
        let Some(d) = drag.get() else { return };
        let dx = ev.client_x() as f64 - d.start_x;
        let dy = ev.client_y() as f64 - d.start_y;
        if !dragged.get() && (dx * dx + dy * dy).sqrt() > 3.0 {
            dragged.set(true);
        }
        if dragged.get() {
            schedule_ghost(ev.client_x() as f64, ev.client_y() as f64);
        }
    };

    let on_board_up = move |ev: leptos::ev::PointerEvent| {
        let idx = square_at(&ev);
        if ev.button() == 2 {
            if let (Some(from), Some(to)) = (shape_from.get(), idx) {
                let color = if ev.shift_key() {
                    "red"
                } else if ev.alt_key() {
                    "blue"
                } else if ev.ctrl_key() {
                    "yellow"
                } else {
                    "green"
                };
                let shape = if from == to {
                    Shape::Circle {
                        square: index_to_name(to),
                        color: color.into(),
                    }
                } else {
                    Shape::Arrow {
                        from: index_to_name(from),
                        to: index_to_name(to),
                        color: color.into(),
                    }
                };
                if let Some(cb) = on_shape {
                    cb.run(shape);
                }
            }
            shape_from.set(None);
            return;
        }
        if ev.button() != 0 {
            return;
        }
        if let Some(role) = drop_role.get() {
            if let Some(to) = idx {
                let empty = widget.with(|w| w.scene().board[to].is_none());
                if empty {
                    play_by_hand(&format!("{role}@{}", index_to_name(to)));
                }
            }
            drop_role.set(None);
            return;
        }
        if let Some(d) = drag.get() {
            if let Some(board) = board_ref.get() {
                let _ = board.release_pointer_capture(d.pointer_id);
            }
            let moved = dragged.get_untracked();
            dragged.set(false);
            drag.set(None);
            if moved {
                match idx {
                    Some(to) if to != d.from => {
                        if !move_cands(d.from, to).is_empty() {
                            animate_move(d.from, to);
                        } else {
                            animate_back(d.from);
                        }
                    }
                    _ => animate_back(d.from),
                }
            } else {
                hide_ghost(&ghost_ref);
                drag_from.set(None);
            }
            return;
        }
        let Some(to) = idx else { return };
        if let Some(from) = widget.with(|w| w.selection().and_then(name_to_index)) {
            let own = widget.with(|w| {
                let turn = turn_color(w);
                w.scene().board[to].is_some_and(|p| p.color == turn)
            });
            // Clicking another of your pieces picks it up, even where a premove could land.
            if !(premoving() && own) && !move_cands(from, to).is_empty() {
                animate_move(from, to);
            } else if widget.with(|w| w.scene().board[to].is_none()) {
                widget.update(|w| {
                    w.apply(Command::Select {
                        square: String::new(),
                    });
                });
            }
        }
    };

    let on_pointer_cancel = move |_| {
        if let Some(d) = drag.get()
            && let Some(board) = board_ref.get()
        {
            let _ = board.release_pointer_capture(d.pointer_id);
        }
        drag.set(None);
        dragged.set(false);
        hide_ghost(&ghost_ref);
        drag_from.set(None);
    };

    // Slide the piece of `uci` to its square. The time (ms) after which the
    // move itself is due, or `None` when nothing slides.
    let slide_move = move |uci: &str| -> Option<u32> {
        let ms = anim_ms();
        if ms == 0 {
            return None;
        }
        let (from, to) = uci_squares(uci)?;
        let (from, to) = (name_to_index(from)?, name_to_index(to)?);
        let (fx, fy, size) = square_center(from)?;
        let (tx, ty, _) = square_center(to)?;
        let piece = widget.with_untracked(|w| w.scene().board[from])?;
        show_ghost(
            &ghost_ref,
            &piece_html(piece.kind, piece.color),
            size,
            fx,
            fy,
        );
        drag_from.set(Some(from));
        later(10, alive, move || slide_ghost(&ghost_ref, size, tx, ty));
        Some(ms + 15)
    };
    let end_slide = move || {
        hide_ghost(&ghost_ref);
        drag_from.set(None);
    };

    // Only `play` and `goto` are tracked: the speed, the piece set and the
    // board element are read too, and a change in one of them must not play
    // the last move again.
    if let Some(play) = play {
        let play_now = move |uci: &str| {
            let events = play_uci(widget, uci);
            report_moves(on_play, &events);
            if let (Some(cb), Some(over)) = (on_game_over, game_over(&events)) {
                cb.run(over);
            }
        };
        Effect::new(move |_| {
            let Some(uci) = play.get() else {
                return;
            };
            untrack(move || match slide_move(&uci) {
                Some(ms) => later(ms, alive, move || {
                    end_slide();
                    play_now(&uci);
                }),
                None => play_now(&uci),
            });
        });
    }

    let load_fen = move |_| {
        let fen = fen_input.get();
        if !fen.trim().is_empty() {
            let mut next = widget.get();
            let events = next.apply(Command::LoadFen { fen: fen.clone() });
            widget.set(next);
            promo.set(None);
            status.set(describe(&events));
        }
    };
    let load_pgn = move |_| {
        let pgn = pgn_input.get();
        if !pgn.trim().is_empty() {
            let mut next = widget.get();
            let events = next.apply(Command::LoadText { text: pgn.clone() });
            if let Some(cb) = on_annotated_pgn
                && !matches!(events.first(), Some(brick_chess::Event::Error { .. }))
                && brick_chess::pgn_is_annotated(&pgn)
            {
                show_pgn.set(false);
                cb.run(pgn);
                return;
            }
            widget.set(next);
            promo.set(None);
            status.set(describe(&events));
            show_pgn.set(false);
        }
    };
    let copy_fen = move |_| {
        let fen = widget.with(|w| w.fen());
        if let Some(win) = web_sys::window() {
            let _ = win.navigator().clipboard().write_text(&fen);
        }
        status.set(crate::i18n::t(&lang(), "board.fen_copied").to_owned());
    };
    let export_format = RwSignal::new("fen".to_owned());
    let copy_as = move |_| {
        let format = export_format.get_untracked();
        match widget.with_untracked(|w| w.export(&format)) {
            Ok(text) => {
                if let Some(win) = web_sys::window() {
                    let _ = win.navigator().clipboard().write_text(&text);
                }
                let name = EXPORT_FORMATS
                    .iter()
                    .find(|(value, _)| *value == format)
                    .map_or("", |(_, key)| crate::i18n::t(&lang(), key));
                status.set(crate::i18n::tf(
                    &lang(),
                    "board.copied_as",
                    &[("format", name.to_owned())],
                ));
            }
            Err(error) => status.set(error.to_string()),
        }
    };
    let flip = move |_| {
        widget.update(|w| {
            w.apply(Command::Flip);
        });
    };
    let reset = move |_| {
        widget.update(|w| {
            w.apply(Command::Reset { fen: None });
        });
        promo.set(None);
        status.set(String::new());
    };
    let set_theme = move |ev: leptos::ev::Event| {
        let v = event_target_value(&ev);
        let applied = v.clone();
        widget.update(move |w| {
            w.apply(Command::SetTheme { theme: applied });
        });
        if let Some(cb) = on_theme {
            cb.run(v);
        }
    };
    let set_pieces = move |ev: leptos::ev::Event| {
        let v = event_target_value(&ev);
        let applied = v.clone();
        widget.update(move |w| {
            w.apply(Command::SetPieces { pieces: applied });
        });
        if let Some(cb) = on_pieces {
            cb.run(v);
        }
    };
    let go = move |index: usize| {
        widget.update(|w| {
            w.apply(Command::Goto { index });
        });
        status.set(String::new());
    };
    let do_prev = move || {
        widget.update(|w| {
            w.apply(Command::Undo);
        });
        status.set(String::new());
    };
    let do_next = move || {
        let (idx, len) = widget.with(|w| (w.history_index(), w.history_len()));
        if idx + 1 < len {
            go(idx + 1);
        }
    };
    let keys = move || keybinds.map(|signal| signal.get()).unwrap_or_default();
    let do_start = move || go(0);
    let do_end = move || {
        let len = widget.with(|w| w.history_len());
        if len > 0 {
            go(len - 1);
        }
    };
    let do_flip = move || {
        let current = widget.with(|w| w.orientation());
        let next = if current == Orientation::White {
            Orientation::Black
        } else {
            Orientation::White
        };
        widget.update(|w| {
            w.apply(Command::Orient {
                color: match next {
                    Orientation::White => "white".into(),
                    Orientation::Black => "black".into(),
                },
            });
        });
    };
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let bound = keys();
        let key = ev.key();
        if key == bound.previous {
            do_prev();
        } else if key == bound.next {
            do_next();
        } else if key == bound.start {
            do_start();
        } else if key == bound.end {
            do_end();
        } else if key.eq_ignore_ascii_case(&bound.flip) {
            do_flip();
        }
    };

    if let Some(goto) = goto {
        // A slide still under way must not put the board back on its ply
        // after a newer `goto`.
        let newest = crate::latest::Latest::new();
        let go_to = move |index: usize| {
            widget.update(|w| {
                w.apply(Command::Goto { index });
            });
        };
        Effect::new(move |_| {
            let Some(index) = goto.get() else {
                return;
            };
            untrack(move || {
                let ticket = newest.ticket();
                let (current, uci) =
                    widget.with_untracked(|w| (w.history_index(), w.move_uci_at(index)));
                let due = uci
                    .filter(|_| index == current + 1)
                    .and_then(|uci| slide_move(&uci));
                match due {
                    Some(ms) => later(ms, alive, move || {
                        if ticket.current() {
                            go_to(index);
                        }
                        end_slide();
                    }),
                    None => go_to(index),
                }
            });
        });
    }

    let cells = move || {
        let sc = widget.with(|w| w.scene());
        let dragging = drag_from.get();
        // Square highlights tint the square itself, under the piece: drawn in
        // the shapes layer they sat on top and washed the piece out.
        let tints = shapes
            .map(|s| s.get())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Highlight { squares, color } => Some((squares, highlight_tint(&color))),
                _ => None,
            })
            .flat_map(|(squares, tint)| squares.into_iter().map(move |sq| (sq, tint.clone())))
            .collect::<std::collections::HashMap<String, String>>();
        (0..64)
            .map(|display| {
                let idx = sc.square_at(display);
                let piece = sc.board[idx];
                let is_light = sc.is_light(display);
                let selected = sc.selected == Some(idx);
                let target = if premove.is_some_and(|signal| signal.get()) {
                    sc.selected.is_some_and(|from| premove_uci(&sc.board, from, idx).is_some())
                } else {
                    sc.targets.contains(&idx)
                };
                let last = sc.last_move.is_some_and(|(f, t)| f == idx || t == idx);
                let dest = sc.last_move.is_some_and(|(_, t)| t == idx);
                let check = sc.check == Some(idx);
                let mut class = String::from(if is_light { "sq light" } else { "sq dark" });
                if selected {
                    class.push_str(" selected");
                }
                if target {
                    class.push_str(if piece.is_some() {
                        " capture"
                    } else {
                        " target"
                    });
                }
                if last {
                    class.push_str(" last");
                }
                if dest {
                    class.push_str(" dest");
                }
                if check {
                    class.push_str(" check");
                }
                if dragging == Some(idx) {
                    class.push_str(" dragging-src");
                }
                let show_coords = coords.map(|value| value.get()).unwrap_or(true);
                // coordinates: rank on the left edge, file on the bottom edge
                let rank_label = if show_coords && display % 8 == 0 {
                    let rank = 8 - display / 8;
                    format!("<span class=\"coord rank\">{rank}</span>")
                } else {
                    String::new()
                };
                let file_label = if show_coords && display / 8 == 7 {
                    let file = (b'a' + (display % 8) as u8) as char;
                    format!("<span class=\"coord file\">{file}</span>")
                } else {
                    String::new()
                };
                let inner = format!(
                    "{}{}{}",
                    piece
                        .map(|p| piece_html(p.kind, p.color))
                        .unwrap_or_default(),
                    rank_label,
                    file_label
                );
                let label = format!(
                    "{}, {}",
                    index_to_name(idx),
                    match piece {
                        Some(p) => piece_label(&lang(), p.kind, p.color),
                        None => crate::i18n::t(&lang(), "board.empty"),
                    }
                );
                let tint = tints
                    .get(&index_to_name(idx))
                    .map(|tint| format!("background-image: linear-gradient({tint}, {tint})"));
                view! {
                    <button
                        class=class
                        style=tint
                        data-square=index_to_name(idx)
                        aria-label=label
                        aria-pressed=if selected { "true" } else { "false" }
                        on:click=move |event| {
                            if event.detail() != 0 || input_disabled() {
                                return;
                            }
                            let from = widget.with_untracked(|w| w.selection().and_then(name_to_index));
                            let own = widget.with_untracked(|w| {
                                let turn = turn_color(w);
                                w.scene().board[idx].is_some_and(|p| p.color == turn)
                            });
                            if let Some(from) = from
                                && !(premoving() && own)
                                && !move_cands(from, idx).is_empty()
                            {
                                attempt(from, idx);
                            } else {
                                select_square(idx);
                            }
                            if promo.get_untracked().is_none() {
                                focus_square(idx);
                            }
                        }
                        inner_html=inner
                    ></button>
                }
            })
            .collect_view()
    };

    let promo_modal = move || {
        promo.get().map(|(from, to)| {
            let from_name = index_to_name(from);
            let to_name = index_to_name(to);
            let color = widget.with(turn_color);
            let set = widget.with(|w| w.pieces());
            let opts = [(Kind::Queen, 'q'), (Kind::Rook, 'r'), (Kind::Bishop, 'b'), (Kind::Knight, 'n')];
            view! {
                <div class="promo-overlay">
                    <div class="promo-card" role="dialog" aria-modal="true"
                        aria-label=move || crate::i18n::t(&lang(), "board.promote")
                        node_ref=promotion_ref
                        on:keydown=move |event| {
                            if event.key() == "Escape" {
                                event.prevent_default();
                                promo.set(None);
                                focus_square(from);
                            } else if event.key() == "Tab" {
                                let (boundary, destination) = if event.shift_key() {
                                    (".promo-btn:first-child", ".promo-btn:last-child")
                                } else {
                                    (".promo-btn:last-child", ".promo-btn:first-child")
                                };
                                if let Some(dialog) = promotion_ref.try_get_untracked().flatten()
                                    && let Some(target) = event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                                    && let Ok(Some(edge)) = dialog.query_selector(boundary)
                                    && target == edge
                                    && let Ok(Some(next)) = dialog.query_selector(destination)
                                    && let Ok(next) = next.dyn_into::<web_sys::HtmlElement>()
                                {
                                    event.prevent_default();
                                    let _ = next.focus();
                                }
                            }
                        }>
                        <div class="promo-title">
                            {move || crate::i18n::t(&lang(), "board.promote")}
                        </div>
                        <div class="promo-row">
                            {opts
                                .into_iter()
                                .map(|(kind, letter)| {
                                    let html = piece_svg(set, kind, color);
                                    let from_name = from_name.clone();
                                    let to_name = to_name.clone();
                                    view! {
                                        <button
                                            class="promo-btn"
                                            aria-label=piece_label(&lang(), kind, color)
                                            inner_html=html
                                            on:click=move |_| {
                                                play_by_hand(&format!("{from_name}{to_name}{letter}"));
                                                promo.set(None);
                                                focus_square(to);
                                            }
                                        ></button>
                                    }
                                })
                                .collect_view()}
                        </div>
                    </div>
                </div>
            }
        })
    };

    let captured = move || {
        let w = widget.get();
        let set = w.pieces();
        let white_lost = captured_list(&w, 0); // white pieces captured (missing)
        let black_lost = captured_list(&w, 1);
        let diff = material(&w);
        let white_html: String = white_lost
            .iter()
            .map(|k| {
                format!(
                    "<span class=\"cap\">{}</span>",
                    piece_svg(set, *k, Color::White)
                )
            })
            .collect();
        let black_html: String = black_lost
            .iter()
            .map(|k| {
                format!(
                    "<span class=\"cap\">{}</span>",
                    piece_svg(set, *k, Color::Black)
                )
            })
            .collect();
        let adv = if diff == 0 {
            String::new()
        } else if diff > 0 {
            format!("+{diff}")
        } else {
            format!("{diff}")
        };
        // Rows with nothing captured stay out of sight (see `.cap-row.none`).
        let row = |lost: bool| if lost { "cap-row" } else { "cap-row none" };
        let (white_row, black_row) = (row(!white_lost.is_empty()), row(!black_lost.is_empty()));
        let even = adv.is_empty();
        view! {
            <div class="captured">
                <div class=white_row><span class="cap-side">{move || crate::i18n::t(&lang(), "board.white_lost")}</span><span inner_html=white_html></span></div>
                <div class=black_row><span class="cap-side">{move || crate::i18n::t(&lang(), "board.black_lost")}</span><span inner_html=black_html></span></div>
                <div class="cap-adv" hidden=even>{move || crate::i18n::t(&lang(), "board.material")} " " <b>{adv}</b></div>
            </div>
        }
    };

    let move_rows = move || {
        let (sans, start, current) =
            widget.with(|w| (w.san_moves(), w.initial_fen(), w.history_index()));
        // A line Black starts leaves White's first cell empty.
        let mut cells = vec![None; usize::from(!white_to_move(&start))];
        cells.extend(sans.into_iter().enumerate().map(Some));
        let rows = cells
            .chunks(2)
            .map(|pair| {
                let first = pair.iter().flatten().next().map_or(0, |(ply, _)| *ply);
                let moves = pair
                    .iter()
                    .map(|cell| match cell {
                        None => view! { <span></span> }.into_any(),
                        Some((ply, san)) => {
                            let index = ply + 1;
                            let class = if current == index {
                                "move current"
                            } else {
                                "move"
                            };
                            view! {
                                <button class=class on:click=move |_| go(index)>{san.clone()}</button>
                            }
                            .into_any()
                        }
                    })
                    .collect_view();
                view! {
                    <div class="move-row">
                        <span class="move-no">{crate::review::move_number(first, &start)}</span>
                        {moves}
                    </div>
                }
            })
            .collect_view();
        view! { <div class="moves" node_ref=moves_ref>{rows}</div> }
    };

    // Only crazyhouse has pieces in hand; elsewhere the rows would be empty space.
    let no_pockets = move || widget.with(|w| w.variant() != "crazyhouse");
    let pocket_row = move |color: Color| {
        let roles = [
            (Kind::Queen, 'Q'),
            (Kind::Rook, 'R'),
            (Kind::Bishop, 'B'),
            (Kind::Knight, 'N'),
            (Kind::Pawn, 'P'),
        ];
        let sc = widget.with(|w| w.scene());
        let turn = widget.with(turn_color);
        let active = turn == color;
        let set = sc.pieces;

        roles
            .into_iter()
            .filter_map(|(kind, letter)| {
                let count = sc.pocket(color, kind);
                (count > 0).then(|| {
                    let html = piece_svg(set, kind, color);
                    view! {
                        <button
                            class=if active { "pocket-piece active" } else { "pocket-piece" }
                            data-piece=letter.to_string()
                            title=crate::i18n::tf(&lang(), "board.drop", &[("piece", piece_label(&lang(), kind, color).to_owned())])
                            on:click=move |_| {
                                if active {
                                    drop_role.set(Some(letter));
                                }
                            }
                            inner_html=format!("{html}<span class=\"pocket-count\">{count}</span>")
                        ></button>
                    }
                })
            })
            .collect_view()
    };

    let shapes_layer = move || {
        let list = shapes
            .map(|s| s.get())
            .unwrap_or_default()
            .into_iter()
            .filter(|shape| !matches!(shape, Shape::Highlight { .. }))
            .collect::<Vec<_>>();
        if list.is_empty() {
            return None;
        }
        let orientation = widget.with(|w| w.orientation());
        let items = list
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Arrow { from, to, color } => {
                    let (x1, y1) = display_xy(&from, orientation)?;
                    let (x2, y2) = display_xy(&to, orientation)?;
                    let stroke = shape_color(&color);
                    Some(
                        view! {
                            <line
                                x1=x1 + 0.5
                                y1=y1 + 0.5
                                x2=x2 + 0.5
                                y2=y2 + 0.5
                                style=format!("stroke: {stroke}")
                                stroke-width="0.09"
                                stroke-linecap="round"
                                opacity="0.85"
                                marker-end="url(#rbc-arrow)"
                            ></line>
                        }
                        .into_any(),
                    )
                }
                Shape::Circle { square, color } => {
                    let (cx, cy) = display_xy(&square, orientation)?;
                    let stroke = shape_color(&color);
                    Some(
                        view! {
                            <circle
                                cx=cx + 0.5
                                cy=cy + 0.5
                                r="0.42"
                                fill="none"
                                style=format!("stroke: {stroke}")
                                stroke-width="0.07"
                                opacity="0.85"
                            ></circle>
                        }
                        .into_any(),
                    )
                }
                // Drawn on the squares themselves (see `cells`).
                Shape::Highlight { .. } => None,
            })
            .collect_view();
        Some(view! {
            <svg class="shapes" viewBox="0 0 8 8" preserveAspectRatio="none">
                <defs>
                    <marker
                        id="rbc-arrow"
                        markerWidth="3"
                        markerHeight="3"
                        refX="2.2"
                        refY="1.5"
                        orient="auto"
                    >
                        <path d="M0,0 L3,1.5 L0,3 Z" fill="context-stroke"></path>
                    </marker>
                </defs>
                {items}
            </svg>
        })
    };

    view! {
        <div class="layout" style=move || match (board_only, board_px.get().is_some()) {
            (true, false) => "grid-template-columns: minmax(0, 1fr); max-width: var(--board-max, 600px)",
            (true, true) => "grid-template-columns: minmax(0, 1fr); max-width: none",
            _ => "",
        }>
            <div class="board-col">
                <div
                    class=if eval.is_some() { "board-wrap has-eval" } else { "board-wrap" }
                    node_ref=wrap_ref
                    style=move || {
                        // A size chosen with the grip wins over the fit-the-window default.
                        if let Some(px) = board_px.get() {
                            return format!("width: min({px:.0}px, 100%); margin-inline: auto;");
                        }
                        let viewport_limit = if board_only { "max(240px, 100dvh - var(--board-reserve, 300px))" } else { "calc(100vh - 240px)" };
                        format!("width: min(100%, {viewport_limit}); margin-inline: auto;")
                    }
                    tabindex="0"
                    on:keydown=move |ev| { if !board_only { on_key(ev); } }
                    on:contextmenu=move |ev| ev.prevent_default()
                >
                    <div class="pockets pockets-black" hidden=no_pockets>{move || pocket_row(Color::Black)}</div>
                    <div
                        class=move || {
                            let t = match widget.with(|w| w.theme()) {
                                brick_chess::Theme::Green => "green",
                                brick_chess::Theme::Brown => "brown",
                                brick_chess::Theme::Blue => "blue",
                                brick_chess::Theme::Custom => "custom",
                                brick_chess::Theme::Look => "look",
                            };
                            let animated = animate_last.map(|s| s.get()).unwrap_or(false);
                            format!(
                                "board {t}{}",
                                if animated { " animate-last" } else { "" }
                            )
                        }
                        role="group"
                        aria-label=move || crate::i18n::t(&lang(), "board.label")
                        style=move || {
                            let light = light_color
                                .map(|value| value.get())
                                .unwrap_or_else(|| "#eeeed2".into());
                            let dark = dark_color
                                .map(|value| value.get())
                                .unwrap_or_else(|| "#769656".into());
                            format!("--board-light: {light}; --board-dark: {dark};")
                        }
                        node_ref=board_ref
                        on:pointerdown=on_board_down
                        on:pointermove=on_board_move
                        on:pointerup=on_board_up
                        on:pointercancel=on_pointer_cancel
                    >
                        {cells}
                    </div>
                    <div class="pockets pockets-white" hidden=no_pockets>{move || pocket_row(Color::White)}</div>
                    {shapes_layer}
                    <div class="drag-ghost" node_ref=ghost_ref></div>
                    {promo_modal}
                    {eval.map(|eval| {
                        let share = move || eval.get().map_or(50.0, |(w, _)| w);
                        let label = move || eval.get().map(|(_, t)| t).unwrap_or_default();
                        view! {
                            <div
                                class=move || {
                                    let mut c = String::from("eval-bar");
                                    if widget.with(|w| w.orientation()) == Orientation::Black {
                                        c.push_str(" flipped");
                                    }
                                    if eval.get().is_none() {
                                        c.push_str(" pending");
                                    }
                                    c
                                }
                                role="meter"
                                aria-label=move || crate::i18n::t(&lang(), "board.eval")
                                aria-valuemin="0"
                                aria-valuemax="100"
                                aria-valuenow=move || format!("{:.0}", share())
                                aria-valuetext=label
                            >
                                <div class="eval-fill" style=move || format!("height: {:.1}%", share())></div>
                                <span class=move || { if share() >= 50.0 { "eval-label white" } else { "eval-label black" } }>
                                    {label}
                                </span>
                            </div>
                        }
                    })}
                    {resize_key.map(|_| view! {
                        <button
                            type="button"
                            class="board-resize"
                            aria-label=move || crate::i18n::t(&lang(), "board.resize")
                            title=move || crate::i18n::t(&lang(), "board.resize")
                            on:pointerdown=move |ev: leptos::ev::PointerEvent| {
                                ev.prevent_default();
                                ev.stop_propagation();
                                if let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                                    let _ = target.set_pointer_capture(ev.pointer_id());
                                }
                                resize_from.set_value(Some((ev.client_x() as f64, ev.client_y() as f64, wrap_width())));
                            }
                            on:pointermove=move |ev: leptos::ev::PointerEvent| {
                                if let Some((x, y, width)) = resize_from.get_value() {
                                    let grow = (ev.client_x() as f64 - x).max(ev.client_y() as f64 - y);
                                    board_px.set(Some((width + grow).clamp(MIN_BOARD_PX, MAX_BOARD_PX)));
                                }
                            }
                            on:pointerup=move |_| {
                                if resize_from.get_value().is_some() {
                                    resize_from.set_value(None);
                                    set_px(board_px.get_untracked());
                                }
                            }
                            on:pointercancel=move |_| resize_from.set_value(None)
                            on:dblclick=move |_| set_px(None)
                            on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                                let step = match ev.key().as_str() {
                                    "ArrowUp" | "ArrowRight" => 24.0,
                                    "ArrowDown" | "ArrowLeft" => -24.0,
                                    _ => return,
                                };
                                ev.prevent_default();
                                ev.stop_propagation();
                                set_px(Some(wrap_width() + step));
                            }
                        ></button>
                    })}
                </div>
            </div>

            {(!board_only).then(|| view! {
            <aside class="panel">
                <div class="panel-title">
                    {move || {
                        title
                            .as_ref()
                            .map(|t| t.get())
                            .unwrap_or_else(|| crate::i18n::t(&lang(), "board.title").to_owned())
                    }}
                </div>
                {captured}
                <div class="movelist">
                    <div class="panel-sub">{move || crate::i18n::t(&lang(), "board.moves")}</div>
                    {move_rows}
                </div>
                <div class="controls">
                    <button
                        class="icon-btn"
                        on:click=move |_| do_prev()
                        title=move || crate::i18n::t(&lang(), "board.previous")
                        aria-label=move || crate::i18n::t(&lang(), "board.previous")
                    >
                        {crate::views::icons::icon("prev")}
                    </button>
                    <button
                        class="icon-btn"
                        on:click=move |_| do_next()
                        title=move || crate::i18n::t(&lang(), "board.next")
                        aria-label=move || crate::i18n::t(&lang(), "board.next")
                    >
                        {crate::views::icons::icon("next")}
                    </button>
                    <button on:click=flip>{move || crate::i18n::t(&lang(), "board.flip")}</button>
                    <button on:click=reset>{move || crate::i18n::t(&lang(), "common.reset")}</button>
                </div>
                <label class="load-label" for=fen_id.clone()>{move || crate::i18n::t(&lang(), "board.position")}</label>
                <div class="load">
                    <input
                        id=fen_id.clone()
                        type="text"
                        placeholder=move || crate::i18n::t(&lang(), "board.load_fen_ph")
                        prop:value=move || fen_input.get()
                        on:input=move |ev| fen_input.set(event_target_value(&ev))
                    />
                    <button on:click=load_fen>{move || crate::i18n::t(&lang(), "board.load")}</button>
                </div>
                <div class="fen-line">
                    <code>{move || widget.with(|w| w.fen())}</code>
                    <button class="link" on:click=copy_fen>{move || crate::i18n::t(&lang(), "board.copy")}</button>
                </div>
                // The board's look and a pasted game: used now and then, so folded away.
                <details class="board-tools">
                <summary>{move || crate::i18n::t(&lang(), "board.tools")}</summary>
                <div class="selects">
                    <label>
                        {move || crate::i18n::t(&lang(), "board.theme")}
                        <select
                            prop:value=move || match widget.with(|w| w.theme()) {
                                brick_chess::Theme::Green => "green",
                                brick_chess::Theme::Brown => "brown",
                                brick_chess::Theme::Blue => "blue",
                                brick_chess::Theme::Custom => "custom",
                                brick_chess::Theme::Look => "look",
                            }
                            on:change=set_theme
                        >
                            {crate::look::BOARD_THEMES
                                .into_iter()
                                .map(|(theme, key)| view! {
                                    <option value=theme>{move || crate::i18n::t(&lang(), key)}</option>
                                })
                                .collect_view()}
                        </select>
                    </label>
                    <label>
                        {move || crate::i18n::t(&lang(), "board.pieces")}
                        <select
                            prop:value=move || widget.with(|w| w.pieces()).slug()
                            on:change=set_pieces
                        >
                            {PieceSet::ALL
                                .into_iter()
                                .map(|s| view! { <option value=s.slug()>{s.label()}</option> })
                                .collect_view()}
                        </select>
                    </label>
                </div>
                <div class="row-btns export-row">
                    <label>
                        {move || crate::i18n::t(&lang(), "board.copy_as")}
                        <select
                            prop:value=move || export_format.get()
                            on:change=move |ev| export_format.set(event_target_value(&ev))
                        >
                            {move || {
                                let every = widget.with(|w| w.notation_formats());
                                EXPORT_FORMATS
                                    .into_iter()
                                    .filter(|(value, _)| every || matches!(*value, "fen" | "pgn"))
                                    .map(|(value, key)| view! {
                                        <option value=value>{move || crate::i18n::t(&lang(), key)}</option>
                                    })
                                    .collect_view()
                            }}
                        </select>
                    </label>
                    <button on:click=copy_as>{move || crate::i18n::t(&lang(), "board.copy")}</button>
                </div>
                <button class="link" on:click=move |_| show_pgn.update(|v| *v = !*v)>
                    {move || {
                        if show_pgn.get() {
                            crate::i18n::t(&lang(), "board.hide_pgn")
                        } else {
                            crate::i18n::t(&lang(), "board.paste_pgn")
                        }
                    }}
                </button>
                {move || show_pgn.get().then(|| view! {
                    <div class="pgn-box">
                        <textarea
                            placeholder=move || crate::i18n::t(&lang(), "board.paste_pgn_ph")
                            prop:value=move || pgn_input.get()
                            on:input=move |ev| pgn_input.set(event_target_value(&ev))
                        ></textarea>
                        <button on:click=load_pgn>{move || crate::i18n::t(&lang(), "board.load_pgn")}</button>
                    </div>
                })}
                </details>
                <div class="status" role="status" aria-live="polite">{move || status.get()}</div>
            </aside>
            })}
        </div>
    }
}

/// Run `f` after `ms`, unless the board that asked is gone by then: a timer
/// outlives its board (a tab switch, another Study chapter), and reading a gone
/// board's signals panics the whole app.
fn later(ms: u32, board: crate::latest::Ticket, f: impl FnOnce() + 'static) {
    Timeout::new(ms, move || {
        if board.current() {
            f();
        }
    })
    .forget();
}

thread_local! {
    static BOARD_IDS: Cell<u32> = const { Cell::new(0) };
}

/// What Copy as offers: the export format and its label's key. Only FEN and
/// PGN are written for variants other than standard chess and Chess960.
const EXPORT_FORMATS: [(&str, &str); 8] = [
    ("fen", "board.fmt_fen"),
    ("shredder", "board.fmt_shredder"),
    ("epd", "board.fmt_epd"),
    ("pgn", "board.fmt_pgn"),
    ("san", "board.fmt_san"),
    ("uci", "board.fmt_uci"),
    ("uci960", "board.fmt_uci960"),
    ("position", "board.fmt_position"),
];

const MIN_BOARD_PX: f64 = 240.0;
const MAX_BOARD_PX: f64 = 1600.0;

fn board_px_item(key: &str) -> String {
    format!("rbc.board_px.{key}")
}

/// The board width chosen with the grip for `key`, if any.
fn read_board_px(key: &str) -> Option<f64> {
    let value: f64 = crate::store::get(&board_px_item(key))?.parse().ok()?;
    (value.is_finite() && value >= MIN_BOARD_PX).then_some(value.min(MAX_BOARD_PX))
}

fn write_board_px(key: &str, px: Option<f64>) {
    let item = board_px_item(key);
    match px {
        Some(px) => crate::store::set(&item, &format!("{px:.0}")),
        None => crate::store::remove(&item),
    }
}

/// A piece's name, for screen readers.
fn piece_label(lang: &str, kind: Kind, color: Color) -> &'static str {
    let key = match (kind, color) {
        (Kind::King, Color::White) => "board.white_king",
        (Kind::Queen, Color::White) => "board.white_queen",
        (Kind::Rook, Color::White) => "board.white_rook",
        (Kind::Bishop, Color::White) => "board.white_bishop",
        (Kind::Knight, Color::White) => "board.white_knight",
        (Kind::Pawn, Color::White) => "board.white_pawn",
        (Kind::King, Color::Black) => "board.black_king",
        (Kind::Queen, Color::Black) => "board.black_queen",
        (Kind::Rook, Color::Black) => "board.black_rook",
        (Kind::Bishop, Color::Black) => "board.black_bishop",
        (Kind::Knight, Color::Black) => "board.black_knight",
        (Kind::Pawn, Color::Black) => "board.black_pawn",
    };
    crate::i18n::t(lang, key)
}

/// The colour a square highlight tints its square: the look's own last-move and
/// premove colours, or a light wash of an arrow brush.
fn highlight_tint(color: &str) -> String {
    match color {
        "last" => "var(--hl-last)".to_owned(),
        "premove" => "var(--hl-pre)".to_owned(),
        other => format!(
            "color-mix(in srgb, {} 22%, transparent)",
            shape_color(other)
        ),
    }
}

/// The `<img>` of an uploaded set's piece when `pieces` names one. The name goes
/// into markup, so only an upload's name (the server's rule) is used; anything
/// else draws the built-in pieces.
fn custom_piece_img(pieces: &str, code: &str) -> Option<String> {
    let set = pieces.strip_prefix("custom:")?;
    let upload_name = !set.is_empty()
        && set.len() <= 32
        && set
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    upload_name.then(|| {
        format!("<img class=\"piece-img\" alt=\"\" src=\"/api/pieces/{set}/{code}.svg\">")
    })
}

#[cfg(test)]
mod tests {
    use super::custom_piece_img;

    #[test]
    fn only_an_upload_name_reaches_the_piece_markup() {
        assert_eq!(
            custom_piece_img("custom:parity-long", "K").as_deref(),
            Some(r#"<img class="piece-img" alt="" src="/api/pieces/parity-long/K.svg">"#)
        );
        for value in [
            r#"custom:a"><img src=x onerror=alert(1)>"#,
            r#"custom:x" onerror="fetch('/api/mcp/config')"#,
            "custom:",
            "custom:UPPER",
            "cburnett",
        ] {
            assert_eq!(custom_piece_img(value, "K"), None, "{value}");
        }
    }
}
