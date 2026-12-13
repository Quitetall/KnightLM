//! The move tree in the Tools pane, and the edits made from its selected
//! move.

use crate::api;
use crate::i18n;
use crate::model::*;
use crate::views::{AnalysisState, AppState, SettingsState};
use leptos::prelude::*;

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

/// The move tree: the main line and its variations, each a button that
/// selects its node.
fn nodes(s: AppState) -> impl Fn() -> AnyView + Copy + 'static {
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
    move || {
        let detail = game_detail.get();
        let start_fen = detail.as_ref().map(|d| d.fen.clone()).unwrap_or_default();
        let movetext = detail
            .as_ref()
            .and_then(|d| d.movetext.as_deref())
            .map(api::parse_movetext)
            .unwrap_or_default();
        let notes = api::move_notes(&movetext);
        let mut items = tree_items(&movetext);
        if items.is_empty() {
            items = plain_items(&selected_moves.get());
        }
        let current = tree_current.get();
        let labels: std::collections::BTreeMap<usize, api::MoveLabel> = report
            .get()
            .map(|r| r.moves.iter().map(|m| (m.ply, m.lichess)).collect())
            .unwrap_or_default();
        let anns = annotations.get();
        let start_cls = if current.is_empty() {
            "tnode current"
        } else {
            "tnode"
        };
        let rows = items
            .into_iter()
            .map(|item| {
                let label = if item.depth == 0 {
                    labels.get(&item.ply).copied().unwrap_or_default()
                } else {
                    api::MoveLabel::default()
                };
                let ann = find_annotation(&anns, &item.path, item.ply as i64);
                let marked = ann
                    .map(|a| {
                        a.comment.is_some()
                            || a.nag.unwrap_or(0) != 0
                            || a.shapes.as_deref().map(|s| s.len() > 2).unwrap_or(false)
                    })
                    .unwrap_or(false);
                let cls = format!(
                    "tnode {}{}{}",
                    if current == item.path { "current " } else { "" },
                    label,
                    if item.depth > 0 { " variation" } else { "" },
                );
                let prefix = format!("{} ", crate::review::move_number(item.ply, &start_fen));
                let own = notes.get(&item.path).cloned().unwrap_or_default();
                let text = format!(
                    "{prefix}{}{}{}",
                    item.san,
                    own.glyphs,
                    if marked { " •" } else { "" },
                );
                let clock = item.clock.clone();
                let style = if item.depth > 0 {
                    Some(format!("margin-left:{}px", 10 + item.depth * 14))
                } else {
                    None
                };
                let clicked = item.clone();
                view! {
                    <button class=cls style=style on:click=move |_| select_node(clicked.clone())>
                        {text}
                        {clock.map(|c| view! { <span class="clock">{c}</span> })}
                        {own.comment.map(|c| view! { <span class="tcomment">{c}</span> })}
                    </button>
                }
            })
            .collect_view();
        view! {
            <div class="tree">
                <button
                    class=start_cls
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
                {rows}
            </div>
        }
        .into_any()
    }
}
