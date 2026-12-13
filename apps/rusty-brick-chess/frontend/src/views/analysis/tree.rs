//! The move tree in the Tools pane, and the edits made from its selected
//! move.

use crate::api;
use crate::i18n;
use crate::model::*;
use crate::views::{AnalysisState, AppState, SettingsState};
use leptos::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) fn tree(ctx: AppState) -> impl IntoView {
    let variant_only = ctx.analysis.variant_only;
    let record_moves = ctx.clock.record_moves;
    let language = ctx.settings.language;
    let delete_tree_from_here = crate::handlers::delete_tree_from_here(ctx);
    let promote_selected = crate::handlers::promote_selected(ctx);
    view! {
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.tree")}</div>
        {nodes(ctx)}
        <div class="row-btns">
            <button on:click=delete_tree_from_here disabled=move || variant_only.get()>
                {move || i18n::t(&language.get(), "analysis.delete_from")}
            </button>
            <button on:click=promote_selected disabled=move || variant_only.get()>
                {move || i18n::t(&language.get(), "analysis.promote")}
            </button>
            <label class="checkline">
                <input
                    type="checkbox"
                    prop:checked=move || record_moves.get()
                    disabled=move || variant_only.get()
                    on:change=move |ev| record_moves.set(event_target_checked(&ev))
                />
                {move || i18n::t(&language.get(), "analysis.record_moves")}
            </label>
        </div>
    }
}

/// One move's button in the tree, as far as the game alone decides it: a row
/// whose game did not change keeps its button.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Row {
    path: String,
    ply: usize,
    depth: usize,
    text: String,
    clock: Option<String>,
    comment: Option<String>,
}

#[derive(PartialEq)]
struct Tree {
    items: Vec<TreeItem>,
    rows: Vec<Row>,
}

fn build_tree(detail: Option<&api::Game>, moves: impl FnOnce() -> Vec<String>) -> Tree {
    let start_fen = detail.map(|d| d.fen.as_str()).unwrap_or_default();
    let movetext = detail
        .and_then(|d| d.movetext.as_deref())
        .map(api::parse_movetext)
        .unwrap_or_default();
    let mut notes = api::move_notes(&movetext);
    let mut items = tree_items(&movetext);
    if items.is_empty() {
        items = plain_items(&moves());
    }
    let rows = items
        .iter()
        .map(|item| {
            let own = notes.remove(&item.path).unwrap_or_default();
            Row {
                path: item.path.clone(),
                ply: item.ply,
                depth: item.depth,
                text: format!(
                    "{} {}{}",
                    crate::review::move_number(item.ply, start_fen),
                    item.san,
                    own.glyphs
                ),
                clock: item.clock.clone(),
                comment: own.comment,
            }
        })
        .collect();
    Tree { items, rows }
}

/// The moves whose stored annotation has something in it, by the rule of
/// `find_annotation`: the note at the move's path, else a pathless one at its ply.
fn marked_paths(items: &[TreeItem], anns: &[api::Annotation]) -> HashSet<String> {
    let mut by_path = HashMap::new();
    let mut by_ply = HashMap::new();
    for ann in anns {
        match ann.path.as_deref().filter(|path| !path.is_empty()) {
            Some(path) => by_path.entry(path).or_insert(ann),
            None => by_ply.entry(ann.ply).or_insert(ann),
        };
    }
    items
        .iter()
        .filter(|item| {
            by_path
                .get(item.path.as_str())
                .or_else(|| by_ply.get(&(item.ply as i64)))
                .is_some_and(|a| {
                    a.comment.is_some()
                        || a.nag.unwrap_or(0) != 0
                        || a.shapes.as_deref().is_some_and(|s| s.len() > 2)
                })
        })
        .map(|item| item.path.clone())
        .collect()
}

/// The move tree: the main line and its variations, each a button that
/// selects its node. A click or a new report changes only the rows it
/// concerns; the rows are built again only when the game's moves change.
fn nodes(s: AppState) -> impl IntoView {
    let AnalysisState {
        ann_ply,
        annotations,
        game_detail,
        goto_sig,
        report,
        selected_moves,
        selected_pgn,
        tree_current,
        tree_ply,
        variant_only,
        ..
    } = s.analysis;
    let SettingsState { language, .. } = s.settings;
    let select_node = crate::handlers::select_node(s);
    let tree = Memo::new(move |_| {
        game_detail.with(|detail| build_tree(detail.as_ref(), || selected_moves.get()))
    });
    let current = Selector::new(move || tree_current.get());
    let labels = Memo::new(move |_| {
        report.with(|r| {
            r.as_ref()
                .map(|r| r.moves.iter().map(|m| (m.ply, m.lichess)).collect())
                .unwrap_or_else(BTreeMap::<usize, api::MoveLabel>::new)
        })
    });
    let marked =
        Memo::new(move |_| annotations.with(|anns| tree.with(|t| marked_paths(&t.items, anns))));
    let start_current = current.clone();
    let row = move |row: Row| {
        let Row {
            path,
            ply,
            depth,
            text,
            clock,
            comment,
        } = row;
        let class = {
            let path = path.clone();
            let current = current.clone();
            move || {
                let label = if depth == 0 {
                    labels.with(|l| l.get(&ply).copied().unwrap_or_default())
                } else {
                    api::MoveLabel::default()
                };
                format!(
                    "tnode {}{}{}",
                    if current.selected(&path) {
                        "current "
                    } else {
                        ""
                    },
                    label,
                    if depth > 0 { " variation" } else { "" },
                )
            }
        };
        let dot = {
            let path = path.clone();
            move || marked.with(|m| m.contains(&path)).then_some(" •")
        };
        let style = (depth > 0).then(|| format!("margin-left:{}px", 10 + depth * 14));
        let select = move |_| {
            tree.with_untracked(|t| {
                if let Some(index) = t.items.iter().position(|item| item.path == path) {
                    select_node(&t.items, index);
                }
            })
        };
        view! {
            <button class=class style=style on:click=select>
                {text}
                {dot}
                {clock.map(|c| view! { <span class="clock">{c}</span> })}
                {comment.map(|c| view! { <span class="tcomment">{c}</span> })}
            </button>
        }
    };
    view! {
        <div class="tree">
            <button
                class=move || {
                    if start_current.selected(&String::new()) { "tnode current" } else { "tnode" }
                }
                on:click=move |_| {
                    tree_current.set(String::new());
                    ann_ply.set(0);
                    tree_ply.set(0);
                    if variant_only.get_untracked() {
                        return;
                    }
                    let full = game_detail
                        .with_untracked(|d| d.as_ref().map(crate::model::game_pgn))
                        .unwrap_or_default();
                    if !full.is_empty() {
                        selected_pgn.set(full);
                    }
                    goto_sig.set(Some(0));
                }
            >
                {move || i18n::t(&language.get(), "common.start")}
            </button>
            <For each=move || tree.with(|t| t.rows.clone()) key=|row| row.clone() children=row />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marked_moves_follow_find_annotation() {
        let items = tree_items(&api::parse_movetext(
            r#"[{"san":"e4"},{"san":"e5","variations":[[{"san":"c5"}]]},{"san":"Nf3"}]"#,
        ));
        let ann = |ply: i64, path: Option<&str>, comment: Option<&str>| api::Annotation {
            id: 0,
            game_id: 1,
            ply,
            path: path.map(Into::into),
            comment: comment.map(Into::into),
            nag: None,
            shapes: Some("[]".into()),
        };
        let anns = [
            // At its path, but empty: hides the pathless note at the same ply.
            ann(0, Some("0"), None),
            ann(0, None, Some("old note")),
            ann(1, Some(""), Some("by ply")),
            ann(1, Some("1~0.0"), Some("on the variation")),
            ann(2, None, None),
        ];
        let expected: HashSet<String> = items
            .iter()
            .filter(|item| {
                find_annotation(&anns, &item.path, item.ply as i64).is_some_and(|a| {
                    a.comment.is_some()
                        || a.nag.unwrap_or(0) != 0
                        || a.shapes.as_deref().is_some_and(|s| s.len() > 2)
                })
            })
            .map(|item| item.path.clone())
            .collect();
        assert_eq!(marked_paths(&items, &anns), expected);
        assert_eq!(
            expected,
            HashSet::from(["1".to_owned(), "1~0.0".to_owned()])
        );
    }
}
