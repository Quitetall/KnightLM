//! A study board's moves: a comment and a mark on each move, arrows and
//! circles kept with each position, and a guess-the-move practice.
//!
//! Everything is stored in the board's own content, beside its moves:
//! `annotations` is `[{ply, nag, comment}]` where `ply` is the move's index
//! (0 is the first move), as the assistant's board tool writes it, and
//! `ply_shapes` maps a position (0 is the start, n is after n moves) to the
//! shapes drawn there. The server keeps keys it does not model, so older
//! builds carry `ply_shapes` through untouched.

use crate::latest::spawn_detached;
use brick_chess::Shape;
use leptos::prelude::*;
use serde_json::{Value, json};

use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::review;

/// The marks the palette offers: move marks, then position marks.
pub const GLYPHS: [&str; 9] = ["!!", "!", "!?", "?!", "?", "??", "+=", "=", "∞"];

/// The comment and mark on move `index`.
pub fn note(content: &Value, index: usize) -> (String, String) {
    content
        .get("annotations")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("ply").and_then(Value::as_u64) == Some(index as u64))
        })
        .map(|item| {
            let text = |key| {
                item.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            (text("comment"), text("nag"))
        })
        .unwrap_or_default()
}

/// Sets the comment and mark on move `index`; both empty removes the entry.
pub fn set_note(content: &mut Value, index: usize, comment: &str, nag: &str) {
    if !content.is_object() {
        *content = json!({});
    }
    let Some(obj) = content.as_object_mut() else {
        return;
    };
    let items = obj.entry("annotations").or_insert_with(|| json!([]));
    if !items.is_array() {
        *items = json!([]);
    }
    let Some(items) = items.as_array_mut() else {
        return;
    };
    items.retain(|item| item.get("ply").and_then(Value::as_u64) != Some(index as u64));
    let comment = comment.trim();
    if !comment.is_empty() || !nag.is_empty() {
        let mut item = json!({ "ply": index });
        if !comment.is_empty() {
            item["comment"] = json!(comment);
        }
        if !nag.is_empty() {
            item["nag"] = json!(nag);
        }
        items.push(item);
        items.sort_by_key(|item| item.get("ply").and_then(Value::as_u64).unwrap_or(0));
    }
}

/// The shapes drawn at position `pos`.
pub fn shapes_at(content: &Value, pos: usize) -> Vec<Shape> {
    content
        .get("ply_shapes")
        .and_then(|map| map.get(pos.to_string()))
        .and_then(|list| serde_json::from_value(list.clone()).ok())
        .unwrap_or_default()
}

/// Adds `shape` at position `pos`, or takes it away if it is there.
pub fn toggle_shape(content: &mut Value, pos: usize, shape: Shape) {
    let mut shapes = shapes_at(content, pos);
    match shapes.iter().position(|s| *s == shape) {
        Some(at) => {
            shapes.remove(at);
        }
        None => shapes.push(shape),
    }
    if !content.is_object() {
        *content = json!({});
    }
    let Some(obj) = content.as_object_mut() else {
        return;
    };
    let map = obj.entry("ply_shapes").or_insert_with(|| json!({}));
    if !map.is_object() {
        *map = json!({});
    }
    let Some(map) = map.as_object_mut() else {
        return;
    };
    if shapes.is_empty() {
        map.remove(&pos.to_string());
    } else {
        map.insert(
            pos.to_string(),
            serde_json::to_value(shapes).unwrap_or_default(),
        );
    }
    if map.is_empty() {
        obj.remove("ply_shapes");
    }
}

/// "12. e4" for White's move, "12… e5" for Black's, counted from the board's
/// start FEN: its side to move and its move number.
pub fn move_label(start_fen: &str, index: usize, san: &str) -> String {
    format!("{} {san}", review::move_number(index, start_fen))
}

/// Whether a played move is the study's move (check marks may differ).
pub fn same_move(played: &str, wanted: &str) -> bool {
    let plain = |s: &str| s.trim_end_matches(['+', '#', '!', '?']).to_owned();
    plain(played) == plain(wanted)
}

/// The study board's live content and revision, and how it is saved.
#[derive(Clone, Copy)]
pub struct Notes {
    pub board_id: RwSignal<Option<String>>,
    pub content: RwSignal<Value>,
    pub revision: RwSignal<i64>,
    pub message: RwSignal<String>,
    saving: StoredValue<bool>,
    again: StoredValue<bool>,
    /// Bumped by every `load`: a save's answer applies only to the load it was
    /// sent from.
    loads: StoredValue<u64>,
}

impl Notes {
    pub fn new(message: RwSignal<String>) -> Self {
        Self {
            board_id: RwSignal::new(None),
            content: RwSignal::new(Value::Null),
            revision: RwSignal::new(0),
            message,
            saving: StoredValue::new(false),
            again: StoredValue::new(false),
            loads: StoredValue::new(0),
        }
    }

    /// Takes a freshly loaded board as the one being written to.
    pub fn load(self, board: &api::BoardInfo, content: Value) {
        // A change still waiting to be sent belonged to the content this replaces.
        self.again.set_value(false);
        self.loads.update_value(|n| *n = n.wrapping_add(1));
        self.board_id.set(Some(board.id.clone()));
        self.revision.set(board.revision);
        self.content.set(content);
    }

    /// Changes the content and saves it. Saves run one at a time; a change
    /// made while one is on its way is sent when it lands, to the board then
    /// open, at that board's revision.
    pub fn change(self, edit: impl FnOnce(&mut Value)) {
        self.content.update(edit);
        if self.saving.get_value() {
            self.again.set_value(true);
            return;
        }
        if self.board_id.with_untracked(Option::is_none) {
            return;
        }
        self.saving.set_value(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(self.save(api::update_board));
    }

    /// Sends the open board's content with `put`, and again for every change
    /// made while a send was on its way.
    async fn save(self, put: impl AsyncFn(&str, i64, &str) -> Result<api::BoardInfo, String>) {
        // The save finishes after the editor closes; the editor's state
        // may be gone by then, so every read is a try_ read.
        loop {
            let _ = self.again.try_set_value(false);
            // `load` sets the board, its revision and its content at once,
            // so reading them together always gives one board's values.
            let (Some(Some(id)), Some(body), Some(revision), Some(load)) = (
                self.board_id.try_get_untracked(),
                self.content.try_with_untracked(Value::to_string),
                self.revision.try_get_untracked(),
                self.loads.try_get_value(),
            ) else {
                break;
            };
            let answer = put(&id, revision, &body).await;
            // A board loaded meanwhile (another one, or this one again) keeps
            // its own revision, and a change made on it still has to be sent.
            let reloaded = self.loads.try_get_value() != Some(load);
            match answer {
                Ok(saved) if !reloaded => self.revision.set(saved.revision),
                Ok(_) => {}
                Err(error) => {
                    self.message.set(error);
                    // Sent again at the same revision, it would fail the same way.
                    if !reloaded {
                        break;
                    }
                }
            }
            if !self.again.try_get_value().unwrap_or(false) {
                break;
            }
        }
        let _ = self.saving.try_set_value(false);
    }
}

/// The comment box and mark palette for the move the board is on.
pub fn editor(
    language: RwSignal<String>,
    notes: Notes,
    moves: RwSignal<Vec<String>>,
    start_fen: Signal<String>,
    ply: RwSignal<usize>,
    read_only: Signal<bool>,
) -> impl IntoView {
    let t = move |key: &'static str| i18n::t(&language.get(), key);
    // The move the board shows: the last one played to reach this position.
    let index = move || {
        ply.get()
            .checked_sub(1)
            .filter(|i| *i < moves.with(Vec::len))
    };
    let current = move || {
        index()
            .map(|i| notes.content.with(|c| note(c, i)))
            .unwrap_or_default()
    };
    view! {
        <div class="move-note" data-move-index=move || index().map(|i| i.to_string()).unwrap_or_default()>
            {move || match index() {
                None => view! { <p class="muted move-note-start">{t("study.note_pick")}</p> }.into_any(),
                Some(i) => {
                    let san = moves.with(|m| m.get(i).cloned().unwrap_or_default());
                    let label = move_label(&start_fen.get_untracked(), i, &san);
                    view! {
                        <label class="move-note-label">
                            {move || i18n::tf(&language.get(), "study.comment_on", &[("move", label.clone())])}
                            <textarea
                                class="move-comment"
                                rows="3"
                                placeholder=move || t("study.comment_placeholder")
                                prop:value=move || current().0
                                disabled=move || read_only.get()
                                on:change=move |ev| {
                                    let text = event_target_value(&ev);
                                    notes.change(|c| {
                                        let (_, nag) = note(c, i);
                                        set_note(c, i, &text, &nag);
                                    });
                                }
                            ></textarea>
                        </label>
                        <div class="move-glyphs" role="group" aria-label=move || t("study.marks")>
                            {GLYPHS.iter().map(|glyph| {
                                let glyph = *glyph;
                                view! {
                                    <button
                                        type="button"
                                        data-nag=glyph
                                        aria-pressed=move || (current().1 == glyph).to_string()
                                        disabled=move || read_only.get()
                                        on:click=move |_| {
                                            notes.change(|c| {
                                                let (comment, nag) = note(c, i);
                                                let next = if nag == glyph { "" } else { glyph };
                                                set_note(c, i, &comment, next);
                                            });
                                        }
                                    >{glyph}</button>
                                }
                            }).collect_view()}
                        </div>
                    }.into_any()
                }
            }}
            <p class="muted move-note-hint">{move || t("study.shapes_hint")}</p>
        </div>
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Guess {
    Waiting,
    Wrong,
    Right,
    Done,
}

/// Guess the move: you play one side of the board's line, the other side
/// answers, a wrong move is taken back.
pub fn practice(
    language: RwSignal<String>,
    moves: RwSignal<Vec<String>>,
    start_fen: Signal<String>,
    variant: Signal<String>,
    notes: Notes,
    on_done: Callback<(usize, usize)>,
) -> impl IntoView {
    let t = move |key: &'static str| i18n::t(&language.get(), key);
    let steps =
        Memo::new(move |_| moves.with(|m| review::replay(&start_fen.get(), m, &variant.get())));
    // Which side you play: the side that makes the first move, unless you pick.
    let first_white = move || start_fen.with(|f| crate::model::white_to_move(f));
    let as_white = RwSignal::new(first_white());
    // The position you are to move in, and how the attempt is going.
    let at = RwSignal::new(0usize);
    let state = RwSignal::new(Guess::Waiting);
    let tries = RwSignal::new((0usize, 0usize)); // (moves, missed first time)
    let missed_here = RwSignal::new(false);
    let hint = RwSignal::new(0u8); // 0 none, 1 piece, 2 the move
    // The move you last found and the study's comment on it, kept in view
    // until your next move.
    let found = RwSignal::new(None::<(String, String)>);
    let load = RwSignal::new(String::new());
    let total = move || steps.with(Vec::len).saturating_sub(1);
    let yours =
        move |pos: usize| pos.is_multiple_of(2) == (as_white.get_untracked() == first_white());
    let show = move |pos: usize| {
        let fen = steps.with_untracked(|s| s.get(pos).map(|s| s.fen.clone()).unwrap_or_default());
        load.set(fen);
    };
    // Moves on to your next turn, playing the other side's move first.
    let start = move || {
        let mut pos = 0;
        if !yours(pos) && pos < total() {
            pos += 1;
        }
        at.set(pos);
        state.set(if pos >= total() {
            Guess::Done
        } else {
            Guess::Waiting
        });
        tries.set((0, 0));
        missed_here.set(false);
        hint.set(0);
        found.set(None);
        show(pos);
    };
    Effect::new(move |_| {
        steps.track();
        as_white.track();
        start();
    });
    let wanted = move || steps.with(|s| s.get(at.get() + 1).and_then(|s| s.played.clone()));
    let on_move = move |san: String| {
        if state.get_untracked() == Guess::Done {
            return;
        }
        let Some(want) = wanted() else {
            return;
        };
        let pos = at.get_untracked();
        if same_move(&san, &want.san) {
            tries.update(|t| {
                t.0 += 1;
                if missed_here.get_untracked() {
                    t.1 += 1;
                }
            });
            missed_here.set(false);
            hint.set(0);
            found.set(Some((
                want.san.clone(),
                notes.content.with_untracked(|c| note(c, pos).0),
            )));
            state.set(Guess::Right);
            let next = (pos + 2).min(total());
            set_timeout(
                move || {
                    if at.try_get_untracked() != Some(pos) {
                        return;
                    }
                    at.set(next);
                    show(next);
                    if next >= total() || pos + 1 >= total() {
                        state.set(Guess::Done);
                        let (moves, missed) = tries.get_untracked();
                        on_done.run((moves, missed));
                    } else {
                        state.set(Guess::Waiting);
                    }
                },
                std::time::Duration::from_millis(450),
            );
        } else {
            missed_here.set(true);
            found.set(None);
            state.set(Guess::Wrong);
            set_timeout(
                move || {
                    if at.try_get_untracked() == Some(pos) {
                        show(pos);
                    }
                },
                std::time::Duration::from_millis(500),
            );
        }
    };
    let shapes = Signal::derive(move || {
        let Some(want) = wanted() else {
            return Vec::new();
        };
        if state.get() == Guess::Done {
            return Vec::new();
        }
        let Some((from, to)) = crate::board::uci_squares(&want.uci) else {
            return Vec::new();
        };
        match hint.get() {
            1 => vec![Shape::Circle {
                square: from.to_owned(),
                color: "yellow".into(),
            }],
            2 => vec![Shape::Arrow {
                from: from.to_owned(),
                to: to.to_owned(),
                color: "green".into(),
            }],
            _ => Vec::new(),
        }
    });
    view! {
        <div class="study-practice-pane" data-guess=move || match state.get() {
            Guess::Waiting => "waiting",
            Guess::Wrong => "wrong",
            Guess::Right => "right",
            Guess::Done => "done",
        }>
            <Board
                pgn=Signal::derive(String::new)
                board_only=true
                resize_key="study-practice"
                load_fen=Signal::derive(move || {
                    let fen = load.get();
                    (!fen.is_empty()).then(|| (fen, variant.get()))
                })
                orientation=Signal::derive(move || if as_white.get() { "white".to_owned() } else { "black".to_owned() })
                interaction_disabled=Signal::derive(move || matches!(state.get(), Guess::Done | Guess::Right))
                shapes=shapes
                on_move=Callback::new(move |(_, san, _): (String, String, String)| on_move(san))
            />
            <div class="practice-side">
                <h3 class="practice-turn">{move || {
                    let pos = at.get();
                    let label = moves.with(|m| m.get(pos).map(|_| move_label(&start_fen.get(), pos, ""))).unwrap_or_default();
                    match state.get() {
                        Guess::Done => t("study.practice_done").to_owned(),
                        _ => i18n::tf(&language.get(), "study.practice_turn", &[("move", label.trim_end().to_owned())]),
                    }
                }}</h3>
                <p class="practice-feedback" aria-live="polite">{move || {
                    let lang = language.get();
                    let found_text = found.get().map(|(san, note)| {
                        let yes = i18n::tf(&lang, "study.practice_right", &[("move", san)]);
                        if note.is_empty() { yes } else { format!("{yes} {note}") }
                    });
                    match state.get() {
                        Guess::Wrong => t("study.practice_wrong").to_owned(),
                        Guess::Right => found_text.unwrap_or_default(),
                        Guess::Done => {
                            let (moves, missed) = tries.get();
                            let score = i18n::tf(&lang, "study.practice_score", &[("first", (moves - missed).to_string()), ("total", moves.to_string())]);
                            match found_text {
                                Some(text) => format!("{text} {score}"),
                                None => score,
                            }
                        }
                        Guess::Waiting => match found_text {
                            Some(text) => format!("{text} {}", t("study.practice_next")),
                            None => t("study.practice_find").to_owned(),
                        },
                    }
                }}</p>
                <div class="practice-buttons">
                    <button type="button" data-practice="hint" disabled=move || state.get() == Guess::Done
                        on:click=move |_| { missed_here.set(true); hint.update(|h| *h = (*h + 1).min(2)); }>
                        {move || t(if hint.get() == 0 { "puzzles.hint" } else { "study.show_move" })}
                    </button>
                    <button type="button" data-practice="restart" on:click=move |_| start()>{move || t("study.practice_restart")}</button>
                    <button type="button" data-practice="side" on:click=move |_| as_white.update(|w| *w = !*w)>
                        {move || t(if as_white.get() { "study.play_black" } else { "study.play_white" })}
                    </button>
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_set_changed_and_removed_by_move_index() {
        let mut content =
            json!({"moves": ["e4", "e5"], "annotations": [{"ply": 0, "comment": "old"}]});
        assert_eq!(note(&content, 0), ("old".into(), String::new()));
        set_note(&mut content, 1, "  a reply ", "!?");
        set_note(&mut content, 0, "new", "");
        assert_eq!(note(&content, 1), ("a reply".into(), "!?".into()));
        assert_eq!(note(&content, 0), ("new".into(), String::new()));
        assert_eq!(content["annotations"][0]["ply"], 0, "kept in move order");
        set_note(&mut content, 0, " ", "");
        assert_eq!(
            content["annotations"].as_array().unwrap().len(),
            1,
            "an empty note is removed"
        );
        assert_eq!(content["moves"], json!(["e4", "e5"]), "other keys are kept");
    }

    #[test]
    fn shapes_toggle_per_position() {
        let mut content = json!({});
        let arrow = Shape::Arrow {
            from: "e2".into(),
            to: "e4".into(),
            color: "green".into(),
        };
        toggle_shape(&mut content, 3, arrow.clone());
        assert_eq!(shapes_at(&content, 3), vec![arrow.clone()]);
        assert!(shapes_at(&content, 2).is_empty());
        toggle_shape(&mut content, 3, arrow);
        assert!(shapes_at(&content, 3).is_empty());
        assert!(content.get("ply_shapes").is_none(), "nothing left, no key");
    }

    #[test]
    fn move_labels_count_from_the_start_position() {
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        assert_eq!(move_label(start, 0, "e4"), "1. e4");
        assert_eq!(move_label(start, 3, "Nc6"), "2… Nc6");
        let black = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        assert_eq!(move_label(black, 0, "e5"), "1… e5");
        assert_eq!(move_label(black, 1, "Nf3"), "2. Nf3");
        let late = "8/8/8/8/8/8/k7/K7 b - - 0 30";
        assert_eq!(move_label(late, 0, "Kb1"), "30… Kb1");
        assert_eq!(move_label(late, 1, "Ka3"), "31. Ka3");
    }

    fn board(id: &str, revision: i64) -> api::BoardInfo {
        api::BoardInfo {
            id: id.to_owned(),
            kind: "study".to_owned(),
            variant: "standard".to_owned(),
            revision,
            mutability: "mutable".to_owned(),
            lifecycle: "draft".to_owned(),
            content_json: "{}".to_owned(),
            ..Default::default()
        }
    }

    /// Runs a save to its end; its sends never wait.
    fn run(save: impl Future<Output = ()>) {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(std::pin::pin!(save).poll(&mut cx).is_ready());
    }

    /// Saves board A, during which `meanwhile` runs; A's save fails, and later
    /// sends succeed. Returns the board and revision of each send.
    fn fail_first_save(notes: Notes, meanwhile: impl Fn()) -> Vec<(String, i64)> {
        notes.load(&board("a", 3), json!({}));
        notes.saving.set_value(true);
        let sent = std::cell::RefCell::new(Vec::new());
        run(notes.save(async |id: &str, revision, _body: &str| {
            sent.borrow_mut().push((id.to_owned(), revision));
            if id == "a" && revision == 3 {
                meanwhile();
                return Err("conflict".to_owned());
            }
            Ok(board(id, revision + 1))
        }));
        assert!(!notes.saving.get_value());
        assert_eq!(notes.message.get_untracked(), "conflict");
        sent.into_inner()
    }

    #[test]
    fn a_change_on_a_board_opened_during_a_failed_save_is_still_sent() {
        Owner::new().with(|| {
            let notes = Notes::new(RwSignal::new(String::new()));
            let sent = fail_first_save(notes, || {
                notes.load(&board("b", 7), json!({}));
                notes.change(|c| set_note(c, 0, "on b", ""));
            });
            assert_eq!(sent, [("a".to_owned(), 3), ("b".to_owned(), 7)]);
            assert_eq!(notes.revision.get_untracked(), 8);
        });
    }

    #[test]
    fn a_failed_save_is_not_sent_again_at_the_same_revision() {
        Owner::new().with(|| {
            let notes = Notes::new(RwSignal::new(String::new()));
            let sent = fail_first_save(notes, || notes.change(|c| set_note(c, 0, "on a", "")));
            assert_eq!(sent, [("a".to_owned(), 3)]);
            assert_eq!(notes.revision.get_untracked(), 3);
        });
    }

    #[test]
    fn a_guess_matches_whatever_its_check_mark() {
        assert!(same_move("Qxf7#", "Qxf7"));
        assert!(same_move("Nf3", "Nf3+"));
        assert!(!same_move("Nf3", "Nc3"));
    }
}
