//! A new tournament: its name and format, its limits, and the models that
//! play, chosen from the same list Play offers.

use leptos::prelude::*;
use rbc_wire::{
    CreateTournament, LAMU_KNIGHTLM_MODEL, LAMU_PROVIDER, LamuAction, SeatRef, TEST_BOT_MODEL,
    TEST_BOT_PROVIDER,
};

use super::Page;
use crate::latest::spawn_detached;
use crate::views::number_input::{on_number_commit, on_number_input};
use crate::{ai_api, api, i18n};

/// The seat a model on offer plays from, by its key in the list. KnightLM is
/// started, and LAMU's model loaded, first, as Play does.
async fn seat_for(key: &str, lang: &str) -> Result<SeatRef, String> {
    let seat = |provider: &str, model: &str| SeatRef {
        provider: provider.to_owned(),
        model: model.to_owned(),
    };
    match key {
        "bot" => Ok(seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL)),
        "knightlm" => {
            let status = api::start_knightlm_runtime().await?;
            let id = status
                .provider_id
                .filter(|id| !id.is_empty())
                .ok_or_else(|| i18n::t(lang, "playai.not_registered").to_string())?;
            Ok(seat(&format!("provider:{id}"), "knightlm"))
        }
        "lamu" => {
            ai_api::manage_lamu_model(LamuAction::Load, LAMU_KNIGHTLM_MODEL).await?;
            Ok(seat(LAMU_PROVIDER, LAMU_KNIGHTLM_MODEL))
        }
        "default" => Ok(seat("local", "assistant")),
        // `<provider>|<model>`: a scanned local model or a registered one.
        other => {
            let (provider, model) = other.split_once('|').unwrap_or(("local", other));
            Ok(seat(provider, model))
        }
    }
}

/// A number box's text as a number, or none when it is empty or not one.
fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.trim().parse().ok()
}

pub(super) fn form(page: Page) -> impl IntoView {
    let t = move |key: &'static str| page.tr(key);
    let name = RwSignal::new(String::new());
    let format = RwSignal::new("double-round-robin".to_string());
    let rounds = RwSignal::new(String::new());
    let concurrency = RwSignal::new(1u32);
    let cap = RwSignal::new(String::new());
    let chosen = RwSignal::new(Vec::<String>::new());
    let creating = RwSignal::new(false);
    // Models of responding local endpoints: (endpoint label, model).
    let local = RwSignal::new(Vec::<(String, String)>::new());
    let lamu_up = RwSignal::new(false);

    page.tasks.spawn(async move {
        if let Ok(endpoints) = api::scan_local_providers().await {
            let responding: Vec<_> = endpoints.into_iter().filter(|e| e.responding).collect();
            lamu_up.set(responding.iter().any(|endpoint| endpoint.label == "LAMU"));
            local.set(
                responding
                    .into_iter()
                    .flat_map(|endpoint| {
                        let label = endpoint.label;
                        endpoint
                            .models
                            .into_iter()
                            .map(move |model| (label.clone(), model))
                    })
                    .filter(|(label, model)| label != "LAMU" || model != LAMU_KNIGHTLM_MODEL)
                    .collect(),
            );
        }
    });
    page.tasks.spawn(async move {
        match api::list_providers().await {
            Ok(providers) => page.providers.set(providers),
            Err(error) => page.message.set(error),
        }
    });

    // (key, label): the models Play offers.
    let offers = move || {
        let lang = page.language.get();
        let mut offers = vec![
            (
                "bot".to_string(),
                i18n::t(&lang, "tour.seat_bot").to_string(),
            ),
            (
                "knightlm".to_string(),
                i18n::t(&lang, "tour.seat_knightlm").to_string(),
            ),
        ];
        if lamu_up.get() {
            offers.push(("lamu".into(), i18n::t(&lang, "tour.seat_lamu").into()));
        }
        let default = page.ctx.settings.settings_model.get();
        if !default.trim().is_empty() {
            offers.push((
                "default".into(),
                i18n::tf(
                    &lang,
                    "tour.seat_default",
                    &[("url", default.trim().to_string())],
                ),
            ));
        }
        for (label, model) in local.get() {
            offers.push((
                format!("local:{label}|{model}"),
                format!("{model} ({label})"),
            ));
        }
        for provider in page.providers.get() {
            for model in provider.models {
                offers.push((
                    format!("provider:{}|{}", provider.id, model.id),
                    format!("{} ({})", model.id, provider.label),
                ));
            }
        }
        offers
    };

    let create = move |_| {
        if creating.get_untracked() {
            return;
        }
        let lang = page.language.get_untracked();
        let keys = chosen.get_untracked();
        if keys.len() < 2 {
            page.message
                .set(i18n::t(&lang, "tour.pick_two").to_string());
            return;
        }
        let name = match name.get_untracked().trim() {
            "" => i18n::t(&lang, "play.tournaments").to_string(),
            typed => typed.to_string(),
        };
        let format = format.get_untracked();
        let mut body = CreateTournament {
            name: name.clone(),
            rounds: (format == "swiss")
                .then(|| number(&rounds.get_untracked()))
                .flatten(),
            format,
            competitors: Vec::new(),
            concurrency: Some(concurrency.get_untracked()),
            max_tokens: number(&cap.get_untracked()),
        };
        creating.set(true);
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            for key in &keys {
                match seat_for(key, &lang).await {
                    Ok(seat) => body.competitors.push(seat),
                    Err(error) => {
                        page.message.set(error);
                        creating.set(false);
                        return;
                    }
                }
            }
            match ai_api::create_tournament(&body).await {
                Ok(created) => {
                    page.log.update(|lines| {
                        lines.push(i18n::tf(&lang, "tour.created", &[("name", name)]))
                    });
                    page.reload_list();
                    page.selected.set(Some(created.id));
                }
                Err(error) => page.message.set(error),
            }
            creating.set(false);
        });
    };

    view! {
        <div class="tournament-form">
            <label>
                {t("play.tournament_name")}
                <input
                    class="tournament-name"
                    prop:value=move || name.get()
                    on:input=move |event| name.set(event_target_value(&event))
                />
            </label>
            <label>
                {t("play.format")}
                <select
                    class="tournament-format"
                    prop:value=move || format.get()
                    on:change=move |event| format.set(event_target_value(&event))
                >
                    <option value="double-round-robin">{t("play.format_rr")}</option>
                    <option value="swiss">{t("play.format_swiss")}</option>
                    <option value="knockout">{t("play.format_knockout")}</option>
                </select>
            </label>
            <label hidden=move || format.get() != "swiss">
                {t("tour.rounds")}
                <input
                    type="number"
                    min="1"
                    max="20"
                    class="tournament-rounds"
                    placeholder=t("tour.rounds_auto")
                    prop:value=move || rounds.get()
                    on:input=move |event| rounds.set(event_target_value(&event))
                />
            </label>
            <label>
                {t("tour.concurrency")}
                <input
                    type="number"
                    min="1"
                    max="8"
                    class="tournament-concurrency"
                    prop:value=move || concurrency.get().to_string()
                    on:input=on_number_input(concurrency)
                    on:change=on_number_commit(concurrency, 1, 8)
                />
            </label>
            <label>
                {t("tour.cap")}
                <input
                    type="number"
                    min="1"
                    class="tournament-cap"
                    placeholder=t("tour.no_cap")
                    prop:value=move || cap.get()
                    on:input=move |event| cap.set(event_target_value(&event))
                />
            </label>
        </div>
        <fieldset class="tournament-seats">
            <legend>{t("tour.competitors")}</legend>
            {move || {
                offers()
                    .into_iter()
                    .map(|(key, label)| {
                        let toggled = key.clone();
                        let shown = key.clone();
                        view! {
                            <label>
                                <input
                                    type="checkbox"
                                    class="tournament-seat"
                                    value=key
                                    prop:checked=move || chosen.with(|keys| keys.contains(&shown))
                                    on:change=move |event| {
                                        let on = event_target_checked(&event);
                                        chosen.update(|keys| {
                                            keys.retain(|k| *k != toggled);
                                            if on {
                                                keys.push(toggled.clone());
                                            }
                                        });
                                    }
                                />
                                {label}
                            </label>
                        }
                    })
                    .collect_view()
            }}
        </fieldset>
        <div class="tournament-actions">
            <button
                class="tournament-create"
                disabled=move || creating.get() || chosen.with(|keys| keys.len() < 2)
                on:click=create
            >
                {t("tour.create")}
            </button>
            <span class="muted">
                {move || i18n::tn(
                    &page.language.get(),
                    chosen.with(Vec::len),
                    "tour.chosen_one",
                    "tour.chosen_many",
                    &[],
                )}
            </span>
        </div>
    }
}
