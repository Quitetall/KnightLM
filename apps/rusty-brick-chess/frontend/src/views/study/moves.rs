//! A study board's moves: a comment and a mark on each move, and arrows and
//! circles kept with each position.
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

/// Where `line`, played on the board, parts from `stored`: the index of its
/// first different move, `stored.len()` when it only adds moves, or `None`
/// when it is the same line. Check and quality marks are not differences.
pub fn parting(stored: &[String], line: &[String]) -> Option<usize> {
    let plain = |san: &str| san.trim_end_matches(['+', '#', '!', '?']).to_owned();
    let common = stored
        .iter()
        .zip(line)
        .take_while(|(a, b)| plain(a) == plain(b))
        .count();
    (common < stored.len() || common < line.len()).then_some(common)
}

/// Makes the stored line its first `keep` moves followed by `line`'s moves
/// from there. The comments and marks on moves after `keep`, and the shapes
/// on positions after it, belonged to the moves it replaces and go with them.
pub fn set_line(content: &mut Value, line: &[String], keep: usize) {
    if !content.is_object() {
        *content = json!({});
    }
    let Some(obj) = content.as_object_mut() else {
        return;
    };
    let mut moves: Vec<Value> = obj
        .get("moves")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    moves.truncate(keep);
    moves.extend(line.iter().skip(moves.len()).map(|san| json!(san)));
    obj.insert("moves".into(), Value::Array(moves));
    if let Some(items) = obj.get_mut("annotations").and_then(Value::as_array_mut) {
        items.retain(|item| {
            item.get("ply")
                .and_then(Value::as_u64)
                .is_some_and(|ply| ply < keep as u64)
        });
    }
    if let Some(map) = obj.get_mut("ply_shapes").and_then(Value::as_object_mut) {
        map.retain(|pos, _| pos.parse::<usize>().is_ok_and(|pos| pos <= keep));
    }
}

/// "12. e4" for White's move, "12… e5" for Black's, counted from the board's
/// start FEN: its side to move and its move number.
pub fn move_label(start_fen: &str, index: usize, san: &str) -> String {
    format!("{} {san}", review::move_number(index, start_fen))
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
    pub fn load(self, board: &api::Board, content: Value) {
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
    async fn save(self, put: impl AsyncFn(&str, i64, &str) -> Result<api::Board, String>) {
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

    fn sans(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_played_line_parts_where_its_moves_first_differ() {
        let stored = sans("e4 e5 Nf3+ Nc6");
        assert_eq!(
            parting(&stored, &sans("e4 e5 Nf3 Nc6")),
            None,
            "marks differ only"
        );
        assert_eq!(parting(&stored, &sans("e4 e5 Nf3 Nc6 Bb5")), Some(4));
        assert_eq!(parting(&stored, &sans("e4 e5 Bc4")), Some(2));
        assert_eq!(parting(&[], &sans("d4")), Some(0));
    }

    #[test]
    fn a_new_line_drops_the_notes_of_the_moves_it_replaces() {
        let mut content = json!({
            "moves": ["e4", "e5", "Nf3+", "Nc6"],
            "annotations": [{"ply": 1, "comment": "kept"}, {"ply": 2, "nag": "!"}, {"ply": 3, "comment": "gone"}],
            "ply_shapes": {"0": [], "2": [{"kind": "circle", "square": "e5", "color": "red"}], "3": [], "4": []},
            "notes_md": "kept too"
        });
        set_line(&mut content, &sans("e4 e5 Bc4"), 2);
        assert_eq!(content["moves"], json!(["e4", "e5", "Bc4"]));
        assert_eq!(
            content["annotations"],
            json!([{"ply": 1, "comment": "kept"}])
        );
        let positions: Vec<&String> = content["ply_shapes"].as_object().unwrap().keys().collect();
        assert_eq!(
            positions,
            ["0", "2"],
            "the position the lines share keeps its shapes"
        );
        assert_eq!(content["notes_md"], "kept too");

        // Adding a move keeps the stored moves as they were written.
        set_line(&mut content, &sans("e4 e5 Bc4 Nf6"), 3);
        assert_eq!(content["moves"], json!(["e4", "e5", "Bc4", "Nf6"]));
        let mut empty = json!({});
        set_line(&mut empty, &sans("d4"), 0);
        assert_eq!(empty, json!({"moves": ["d4"]}));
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

    fn board(id: &str, revision: i64) -> api::Board {
        api::Board {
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
}
