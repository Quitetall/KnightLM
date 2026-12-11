//! The position editor in the Tools pane: set up a position by hand or
//! from a picture, and put it on the board.

use crate::i18n;
use crate::model::*;
use crate::views::{AppState, EditorState, SettingsState};
use brick_chess::scene::index_to_name;
use leptos::prelude::*;

pub(super) fn editor(ctx: AppState) -> impl IntoView {
    let EditorState {
        editor_castling,
        editor_ep,
        editor_open,
        editor_palette,
        editor_pieces,
        editor_turn,
        editor_variant,
        ..
    } = ctx.editor;
    let SettingsState {
        language,
        vision_msg,
        ..
    } = ctx.settings;
    let apply_editor = crate::handlers::apply_editor(ctx);
    let open_editor = crate::handlers::open_editor(ctx);
    let scan_image = crate::handlers::scan_image(ctx);
    view! {
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.board_editor")}</div>
        <div class="row-btns">
            <button on:click=open_editor>
                {move || if editor_open.get() {
                    i18n::t(&language.get(), "editor.close")
                } else {
                    i18n::t(&language.get(), "analysis.edit_position")
                }}
            </button>
        </div>
        {move || {
            editor_open
                .get()
                .then(|| {
                    let palette = editor_palette.get();
                    let options = ['K', 'Q', 'R', 'B', 'N', 'P', 'k', 'q', 'r', 'b', 'n', 'p'];
                    view! {
                        <div class="editor">
                            <div class="editor-palette">
                                {options
                                    .into_iter()
                                    .map(|ch| {
                                        let cls = if palette == Some(ch) { "palette-btn active" } else { "palette-btn" };
                                        view! {
                                            <button
                                                class=cls
                                                on:click=move |_| editor_palette.set(Some(ch))
                                            >
                                                {piece_glyph(ch)}
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                                <button
                                    class=if palette.is_none() { "palette-btn active" } else { "palette-btn" }
                                    on:click=move |_| editor_palette.set(None)
                                >
                                    "⌫"
                                </button>
                            </div>
                            <div class="editor-grid">
                                {move || {
                                    let pieces = editor_pieces.get();
                                    (0..64)
                                        .map(|display| {
                                            let rank = 7 - display / 8;
                                            let file = display % 8;
                                            let idx = rank * 8 + file;
                                            let ch = pieces[idx];
                                            let cls = format!(
                                                "edit-sq {} {}",
                                                if (display / 8 + display % 8) % 2 == 0 { "light" } else { "dark" },
                                                ch.map(|c| if c.is_ascii_uppercase() { "white" } else { "black" }).unwrap_or(""),
                                            );
                                            view! {
                                                <button
                                                    class=cls
                                                    data-edit-square=index_to_name(idx)
                                                    on:click=move |_| {
                                                        let piece = editor_palette.get_untracked();
                                                        editor_pieces.update(|v| v[idx] = piece);
                                                    }
                                                >
                                                    {ch.map(piece_glyph).unwrap_or("·")}
                                                </button>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </div>
                            <div class="editor-fields">
                                <label>"Turn"<input type="text" prop:value=move || editor_turn.get() on:input=move |ev| editor_turn.set(event_target_value(&ev))/></label>
                                <label>{move || i18n::t(&language.get(), "editor.castling")}<input type="text" prop:value=move || editor_castling.get() on:input=move |ev| editor_castling.set(event_target_value(&ev))/></label>
                                <label>{move || i18n::t(&language.get(), "editor.en_passant")}<input type="text" prop:value=move || editor_ep.get() on:input=move |ev| editor_ep.set(event_target_value(&ev))/></label>
                                <label class="checkline">
                                    {move || i18n::t(&language.get(), "settings.scan_image")}
                                    <input
                                        type="file"
                                        accept="image/*"
                                        on:change=scan_image
                                    />
                                </label>
                                <label>
                                    {move || i18n::t(&language.get(), "db.variant")}
                                    <select
                                        prop:value=move || editor_variant.get()
                                        on:change=move |ev| editor_variant.set(event_target_value(&ev))
                                    >
                                        {VARIANTS
                                            .into_iter()
                                            .map(|(value, label)| view! { <option value=value>{label}</option> })
                                            .collect_view()}
                                    </select>
                                </label>
                            </div>
                            <div class="row-btns">
                                <button on:click=move |_| {
                                    editor_pieces.update(|pieces| {
                                        for rank in 0..4 {
                                            for file in 0..8 {
                                                pieces.swap(rank * 8 + file, (7 - rank) * 8 + file);
                                            }
                                        }
                                    });
                                }>{move || i18n::t(&language.get(), "editor.flip_ranks")}</button>
                                <button on:click=move |_| {
                                    editor_pieces.update(|pieces| {
                                        for rank in 0..8 {
                                            for file in 0..4 {
                                                pieces.swap(rank * 8 + file, rank * 8 + (7 - file));
                                            }
                                        }
                                    });
                                }>{move || i18n::t(&language.get(), "editor.flip_files")}</button>
                                <button on:click=move |_| {
                                    editor_pieces.update(|pieces| {
                                        pieces.reverse();
                                    });
                                }>{move || i18n::t(&language.get(), "editor.rotate")}</button>
                            </div>
                            <button on:click=apply_editor>{move || i18n::t(&language.get(), "editor.use_position")}</button>
                            <div class="muted">{move || vision_msg.get()}</div>
                        </div>
                    }
                })
        }}
    }
}
