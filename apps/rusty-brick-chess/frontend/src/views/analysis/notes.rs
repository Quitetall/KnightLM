//! The Notes pane: the game's tags and the selected move's annotation.

use crate::i18n;
use crate::views::{AnalysisState, AppState};
use leptos::prelude::*;

pub(super) fn notes(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        ann_nag,
        ann_text,
        game_detail,
        show_tags,
        tag_black,
        tag_black_elo,
        tag_date,
        tag_event,
        tag_result,
        tag_round,
        tag_site,
        tag_time_control,
        tag_white,
        tag_white_elo,
        ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let save_annotation = crate::handlers::save_annotation(ctx);
    let save_tags = crate::handlers::save_tags(ctx);
    view! {
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.game_tags")}</div>
        <div class="row-btns">
            <button on:click=move |_| show_tags.update(|v| *v = !*v)>
                {move || {
                    if show_tags.get() {
                        i18n::t(&language.get(), "db.hide_tags")
                    } else {
                        i18n::t(&language.get(), "db.edit_tags")
                    }
                }}
            </button>
            <span class="muted">{move || game_detail.get().map(|d| d.event.unwrap_or_default()).unwrap_or_default()}</span>
        </div>
        {move || {
            show_tags
                .get()
                .then(|| {
                    view! {
                        <div class="tag-form">
                            <label>{move || i18n::t(&language.get(), "db.event")}<input type="text" prop:value=move || tag_event.get() on:input=move |ev| tag_event.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.site")}<input type="text" prop:value=move || tag_site.get() on:input=move |ev| tag_site.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.date")}<input type="text" placeholder="YYYY.MM.DD" prop:value=move || tag_date.get() on:input=move |ev| tag_date.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.round")}<input type="text" prop:value=move || tag_round.get() on:input=move |ev| tag_round.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "common.white")}<input type="text" prop:value=move || tag_white.get() on:input=move |ev| tag_white.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "common.black")}<input type="text" prop:value=move || tag_black.get() on:input=move |ev| tag_black.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.result")}<input type="text" prop:value=move || tag_result.get() on:input=move |ev| tag_result.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.white_elo")}<input type="text" prop:value=move || tag_white_elo.get() on:input=move |ev| tag_white_elo.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.black_elo")}<input type="text" prop:value=move || tag_black_elo.get() on:input=move |ev| tag_black_elo.set(event_target_value(&ev))/></label>
                            <label>{move || i18n::t(&language.get(), "db.time_control")}<input type="text" prop:value=move || tag_time_control.get() on:input=move |ev| tag_time_control.set(event_target_value(&ev))/></label>
                            <button on:click=save_tags>{move || i18n::t(&language.get(), "db.save_tags")}</button>
                        </div>
                    }
                })
        }}
        <div class="panel-sub">{move || i18n::t(&language.get(), "analysis.annotation")}</div>
        <div class="ann-editor">
            <input
                type="text"
                placeholder=move || i18n::t(&language.get(), "analysis.comment_ph")
                prop:value=move || ann_text.get()
                on:input=move |ev| ann_text.set(event_target_value(&ev))
            />
            <select
                prop:value=move || ann_nag.get().to_string()
                on:change=move |ev| ann_nag.set(event_target_value(&ev).parse().unwrap_or(0))
            >
                <option value="0">"—"</option>
                <option value="1">"!"</option>
                <option value="2">"?"</option>
                <option value="3">"!!"</option>
                <option value="4">"??"</option>
                <option value="5">"!?"</option>
                <option value="6">"?!"</option>
            </select>
            <button on:click=save_annotation>{move || i18n::t(&language.get(), "common.save")}</button>
        </div>
    }
}
