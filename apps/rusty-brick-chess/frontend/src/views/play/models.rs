//! The AI models on offer, how an AI game talks, and the setup fields that
//! choose them.

use crate::latest::{Tasks, spawn_detached};
use leptos::prelude::*;
use rbc_wire::{LamuAction, ModelMoveOptions, Player, RolledChat, SeatRef, Side};

use super::controller::Play;
use super::knightlm::{Runtime, plain};
use super::seats::*;
use super::setup::{Setup, chips};
use crate::ai_api;
use crate::api as db_api;
use crate::i18n;

/// The models on offer, and how an AI game talks.
#[derive(Clone, Copy)]
pub(super) struct Models {
    tasks: Tasks,
    language: RwSignal<String>,
    /// Models of responding local endpoints: (endpoint label, model).
    local: RwSignal<Vec<(String, String)>>,
    /// Models of registered providers: (provider reference, provider label, model).
    registered: RwSignal<Vec<(String, String, String)>>,
    lamu_up: RwSignal<bool>,
    scanning: RwSignal<bool>,
    pub(super) runtime: Runtime,
    /// Chat on is a coach turn (the model may talk and draw on the board).
    pub(super) chat_on: RwSignal<bool>,
    /// The coach model as (provider, model); None is the opponent itself.
    coach: RwSignal<Option<(String, String)>>,
    thinking: RwSignal<bool>,
    samples: RwSignal<u8>,
    temperature: RwSignal<f32>,
    lamu_status: RwSignal<String>,
    /// Why the last write of the stored seats failed, shown beside the seats.
    seat_error: RwSignal<String>,
    /// A write of the stored seats is in flight.
    seat_writing: RwSignal<bool>,
}

impl Models {
    pub(super) fn new(tasks: Tasks, language: RwSignal<String>) -> Self {
        Self {
            tasks,
            language,
            local: RwSignal::new(Vec::new()),
            registered: RwSignal::new(Vec::new()),
            lamu_up: RwSignal::new(false),
            scanning: RwSignal::new(false),
            runtime: Runtime::new(tasks, language),
            chat_on: RwSignal::new(true),
            coach: RwSignal::new(None),
            thinking: RwSignal::new(false),
            samples: RwSignal::new(5),
            temperature: RwSignal::new(0.6),
            lamu_status: RwSignal::new(String::new()),
            seat_error: RwSignal::new(String::new()),
            seat_writing: RwSignal::new(false),
        }
    }

    fn scan(self) {
        self.scanning.set(true);
        self.tasks.spawn(async move {
            if let Ok(endpoints) = db_api::scan_local_providers().await {
                let responding: Vec<_> = endpoints.into_iter().filter(|e| e.responding).collect();
                self.lamu_up
                    .set(responding.iter().any(|endpoint| endpoint.label == "LAMU"));
                self.local.set(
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
            self.scanning.set(false);
        });
    }

    /// The models on offer, and the stored seats: the coach and chat toggle,
    /// and Play's Black and White models, which win over what this browser
    /// remembered unless the person picks one while they load.
    pub(super) fn load(self, setup: Setup) {
        self.scan();
        self.tasks.spawn(async move {
            if let Ok(list) = db_api::list_providers().await {
                self.registered.set(
                    list.into_iter()
                        .flat_map(|provider| {
                            let reference = format!("provider:{}", provider.id);
                            let label = provider.label;
                            provider
                                .models
                                .into_iter()
                                .map(move |model| (reference.clone(), label.clone(), model.id))
                        })
                        .collect(),
                );
            }
            if let Ok(seats) = db_api::model_seats().await {
                if let Some(chat) = seats.chat {
                    self.chat_on.set(chat);
                }
                // A pick made while the seats loaded wins.
                if self.coach.get_untracked().is_none() {
                    self.coach
                        .set(seats.coach.map(|coach| (coach.provider, coach.model)));
                }
                let knightlm = db_api::knightlm_runtime()
                    .await
                    .ok()
                    .as_ref()
                    .and_then(Runtime::provider);
                if !setup.picked.get_untracked() {
                    if let Some(black) = &seats.black {
                        setup.ai.set(key_for_seat(black, knightlm.as_deref()));
                        setup.ai_chosen.set(true);
                    }
                    if let Some(white) = &seats.white {
                        setup
                            .watch_white
                            .set(key_for_seat(white, knightlm.as_deref()));
                    }
                }
            }
        });
    }

    /// Remember a model picked for Play's White or Black seat on the server,
    /// so it follows the person to another browser. A pick no seat can name
    /// empties the seat, and this browser's memory stands in.
    pub(super) fn remember_seat(self, side: Side, key: &str) {
        let knightlm = self
            .runtime
            .status
            .get_untracked()
            .as_ref()
            .and_then(Runtime::provider);
        let seat = seat_for_key(key, knightlm.as_deref());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            self.seat_turn().await;
            let saved = db_api::save_play_seat(side, seat).await;
            let _ = self.seat_writing.try_set(false);
            let lang = self.language.try_get_untracked().unwrap_or_default();
            let _ = self.seat_error.try_set(
                saved
                    .err()
                    .map(|error| plain(&lang, &error))
                    .unwrap_or_default(),
            );
        });
    }

    /// The AI opponents on offer: (key, label).
    fn ai_options(self, default_model: &str) -> Vec<(String, String)> {
        let lang = self.language.get();
        let mut options = vec![
            ("knightlm".to_string(), "KnightLM".to_string()),
            (
                "bot".to_string(),
                i18n::t(&lang, "play.test_bot_option").to_string(),
            ),
        ];
        if self.lamu_up.get() {
            options.push(("lamu".into(), i18n::t(&lang, "play.lamu_option").into()));
        }
        if !default_model.trim().is_empty() {
            options.push((
                "default".into(),
                i18n::tf(
                    &lang,
                    "play.default_option",
                    &[("model", default_model.trim().to_string())],
                ),
            ));
        }
        for (label, model) in self.local.get() {
            options.push((
                format!("local:{label}|{model}"),
                format!("{model} ({label})"),
            ));
        }
        for (reference, label, model) in self.registered.get() {
            options.push((
                format!("reg:{reference}|{model}"),
                format!("{model} ({label})"),
            ));
        }
        options
    }

    /// The coach models offered: every local model, then every registered one.
    fn coach_options(self) -> Vec<(String, String)> {
        let mut options: Vec<(String, String)> = self
            .local
            .get()
            .into_iter()
            .map(|(label, model)| (format!("local:{label}"), model))
            .collect();
        options.extend(
            self.registered
                .get()
                .into_iter()
                .map(|(reference, _, model)| (reference, model)),
        );
        options
    }

    /// The coach a turn uses: the one chosen, while it is on offer (the coach
    /// list shows "same as opponent" otherwise).
    fn coach_seat(self) -> Option<(String, String)> {
        self.coach
            .get_untracked()
            .filter(|coach| self.coach_options().contains(coach))
    }

    /// Wait for this page's seat write in flight, then take the turn. Each
    /// write reads the stored seats and puts them back changed, so two at once
    /// would undo one another.
    async fn seat_turn(self) {
        while self.seat_writing.try_get_untracked().unwrap_or(false) {
            gloo_timers::future::TimeoutFuture::new(50).await;
        }
        let _ = self.seat_writing.try_set(true);
    }

    fn save_chat(self) {
        let (chat, coach) = (self.chat_on.get_untracked(), self.coach.get_untracked());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            self.seat_turn().await;
            let saved = db_api::save_chat_seats(chat, coach).await;
            let _ = self.seat_writing.try_set(false);
            let lang = self.language.try_get_untracked().unwrap_or_default();
            let _ = self.seat_error.try_set(
                saved
                    .err()
                    .map(|error| plain(&lang, &error))
                    .unwrap_or_default(),
            );
        });
    }

    /// The options a model turn sends with it.
    pub(super) fn turn_options(self, chat: RolledChat) -> ModelMoveOptions {
        ModelMoveOptions {
            thinking: self.thinking.get_untracked(),
            knightlm_samples: Some(self.samples.get_untracked()),
            knightlm_temperature: Some(self.temperature.get_untracked()),
            chat: Some(self.chat_on.get_untracked()),
            coach: self.coach_ref(),
            summary: chat.summary,
            history: chat.recent,
        }
    }

    /// `coach_seat` as a turn names it.
    pub(super) fn coach_ref(self) -> Option<SeatRef> {
        self.coach_seat()
            .map(|(provider, model)| SeatRef { provider, model })
    }

    fn manage_lamu(self, action: LamuAction) {
        let lang = self.language.get_untracked();
        let say =
            move |key: &str| i18n::tf(&lang, key, &[("model", LAMU_KNIGHTLM_MODEL.to_string())]);
        self.lamu_status.set(say(if action == LamuAction::Load {
            "play.lamu_loading"
        } else {
            "play.lamu_unloading"
        }));
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let lang = self.language.get_untracked();
            match ai_api::manage_lamu_model(action, LAMU_KNIGHTLM_MODEL).await {
                Ok(()) if action == LamuAction::Load => {
                    self.lamu_status.set(say("play.lamu_loaded"));
                    self.scan();
                }
                Ok(()) => self.lamu_status.set(say("play.lamu_unloaded")),
                Err(error) => self.lamu_status.set(plain(&lang, &error)),
            }
        });
    }

    /// The seat for an AI key, starting or loading the model if it needs it.
    pub(super) async fn seat_for(
        self,
        key: &str,
        default_model: &str,
        lang: &str,
    ) -> Result<Player, String> {
        match key {
            "bot" => Ok(model_seat(TEST_BOT_PROVIDER, TEST_BOT_MODEL)),
            "knightlm" => {
                let provider = self.runtime.start(lang).await?;
                Ok(model_seat(&provider, "knightlm"))
            }
            "lamu" => {
                ai_api::manage_lamu_model(LamuAction::Load, LAMU_KNIGHTLM_MODEL).await?;
                Ok(model_seat(LAMU_PROVIDER, LAMU_KNIGHTLM_MODEL))
            }
            // The default model plays through Settings' model URL; without one it
            // has nothing to play with.
            "default" if default_model.trim().is_empty() => {
                Err(i18n::t(lang, "play.choose_model").into())
            }
            other => seat_for_key(other, None)
                .map(|seat| model_seat(&seat.provider, &seat.model))
                .ok_or_else(|| i18n::t(lang, "play.choose_model").into()),
        }
    }
}

pub(super) fn ai_fields(play: Play) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let setup = play.setup;
    let models = play.models;
    let default_model = play.ctx.settings.settings_model;
    let lang = language.get_untracked();
    let modes = [
        ("casual", "play.casual"),
        ("competitive", "play.competitive"),
    ]
    .into_iter()
    .map(|(value, key)| (value, i18n::t(&lang, key).to_string()))
    .collect();
    view! {
        <div class="field">
            <label class="lab" for="play-ai-model">{t("play.model")}</label>
            <select id="play-ai-model" class="play-ai-model"
                prop:value=move || setup.ai.get()
                on:change=move |event| {
                    let key = event_target_value(&event);
                    models.remember_seat(Side::Black, &key);
                    setup.ai.set(key);
                    setup.ai_chosen.set(true);
                    setup.picked.set(true);
                    setup.save();
                    models.runtime.poll();
                }>
                {move || models.ai_options(&default_model.get()).into_iter().map(|(key, label)| {
                    let selected = setup.ai.get_untracked() == key;
                    view! { <option value=key selected=selected>{label}</option> }
                }).collect_view()}
            </select>
            <p class="hint">{move || i18n::t(&language.get(), match setup.ai.get().as_str() {
                "knightlm" | "lamu" => "play.model_knightlm_note",
                "bot" => "playai.bot_note",
                _ => "play.model_other_note",
            })}</p>
            <p class="hint">{t("play.ai_untimed")}</p>
            {move || (setup.ai.get() == "knightlm").then(|| models.runtime.panel(language.into()))}
        </div>
        <div class="field">
            <span class="lab">{t("play.game_mode")}</span>
            {chips("play-mode", modes, setup.mode, move || setup.save())}
            <p class="hint">{move || i18n::t(&language.get(), if setup.mode.get() == "competitive" {
                "play.competitive_note"
            } else {
                "play.casual_note"
            })}</p>
        </div>
        <div class="field" hidden=move || setup.mode.get() == "competitive">
            <label class="check" title=t("play.chat_hint")>
                <input type="checkbox" class="play-chat-toggle"
                    prop:checked=move || models.chat_on.get()
                    on:change=move |event| { models.chat_on.set(event_target_checked(&event)); models.save_chat(); } />
                {t("play.chat_on")}
            </label>
        </div>
        {seat_error(models)}
        <details class="play-ai-more">
            <summary>{t("play.model_settings")}</summary>
            <label class="lab">
                {t("play.coach_model")}
                // An option's value is "provider|model"; providers hold no '|'.
                <select class="play-coach" disabled=move || !models.chat_on.get()
                    prop:value=move || {
                        models.coach.get()
                            .filter(|coach| models.coach_options().contains(coach))
                            .map(|(provider, model)| format!("{provider}|{model}"))
                            .unwrap_or_default()
                    }
                    on:change=move |event| {
                        let picked = event_target_value(&event);
                        models.coach.set(
                            picked.split_once('|').map(|(provider, model)| (provider.to_string(), model.to_string())),
                        );
                        models.save_chat();
                    }>
                    <option value="">{t("play.coach_same")}</option>
                    {move || models.coach_options().into_iter().map(|(provider, model)| {
                        let value = format!("{provider}|{model}");
                        let pair = (provider, model.clone());
                        view! {
                            <option value=value selected=move || models.coach.get().as_ref() == Some(&pair)>{model}</option>
                        }
                    }).collect_view()}
                </select>
            </label>
            {move || (setup.ai.get() == "lamu").then(|| view! {
                <label class="check" title=t("play.thinking_hint")>
                    <input type="checkbox" prop:checked=move || models.thinking.get()
                        on:change=move |event| models.thinking.set(event_target_checked(&event)) />
                    {t("play.longer_thinking")}
                </label>
                {move || models.thinking.get().then(|| view! {
                    <label class="lab">
                        {t("play.knightlm_samples")}
                        <select prop:value=move || models.samples.get().to_string()
                            on:change=move |event| models.samples.set(event_target_value(&event).parse().unwrap_or(5))>
                            {(2..=9).map(|count| view! { <option value=count>{count}</option> }).collect_view()}
                        </select>
                    </label>
                    <label class="lab">
                        {t("play.knightlm_temperature")}
                        <input type="range" min="0.1" max="1.5" step="0.1"
                            prop:value=move || models.temperature.get().to_string()
                            on:input=move |event| models.temperature.set(event_target_value(&event).parse().unwrap_or(0.6)) />
                        <output>{move || format!("{:.1}", models.temperature.get())}</output>
                    </label>
                    <p class="hint">{t("play.knightlm_hint")}</p>
                })}
                <div class="play-row">
                    <button type="button" class="btn" on:click=move |_| models.manage_lamu(LamuAction::Load)>{t("play.load_model")}</button>
                    <button type="button" class="btn" on:click=move |_| models.manage_lamu(LamuAction::Unload)>{t("play.unload_model")}</button>
                </div>
                <p class="hint" role="status">{move || models.lamu_status.get()}</p>
            })}
            <div class="play-row">
                <button type="button" class="btn quiet play-scan-models" disabled=move || models.scanning.get()
                    on:click=move |_| models.scan()>{t("play.scan_models")}</button>
            </div>
        </details>
    }
}

/// "Two models": a model for each side, each with its own reasoning toggle.
/// Black's model is the one Play's AI opponent uses.
pub(super) fn watch_fields(play: Play) -> impl IntoView {
    let language = play.language;
    let setup = play.setup;
    let models = play.models;
    let knightlm = move || setup.ai.get() == "knightlm" || setup.watch_white.get() == "knightlm";
    view! {
        {watch_side(play, Side::White, setup.watch_white, setup.white_reasoning)}
        {watch_side(play, Side::Black, setup.ai, setup.black_reasoning)}
        {seat_error(models)}
        <p class="hint">{move || i18n::t(&language.get(), "play.watch_note")}</p>
        {move || knightlm().then(|| models.runtime.panel(language.into()))}
    }
}

fn seat_error(models: Models) -> impl IntoView {
    view! { <p class="match-error play-seat-error" role="alert">{move || models.seat_error.get()}</p> }
}

fn watch_side(
    play: Play,
    side: Side,
    choice: RwSignal<String>,
    keep: RwSignal<bool>,
) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let setup = play.setup;
    let models = play.models;
    let default_model = play.ctx.settings.settings_model;
    let (name, keep_label) = match side {
        Side::White => ("common.white", "play.keep_white_reasoning"),
        Side::Black => ("common.black", "play.keep_black_reasoning"),
    };
    let id = format!("play-watch-{}", side.as_str());
    let (label_for, class) = (id.clone(), id.clone());
    view! {
        <div class="field">
            <label class="lab" for=label_for>{t(name)}</label>
            <select id=id class=class
                prop:value=move || choice.get()
                on:change=move |event| {
                    let key = event_target_value(&event);
                    models.remember_seat(side, &key);
                    choice.set(key);
                    if side == Side::Black {
                        setup.ai_chosen.set(true);
                    }
                    setup.picked.set(true);
                    setup.save();
                    models.runtime.poll();
                }>
                {move || models.ai_options(&default_model.get()).into_iter().map(|(key, label)| {
                    let selected = choice.get_untracked() == key;
                    view! { <option value=key selected=selected>{label}</option> }
                }).collect_view()}
            </select>
            <label class="check">
                <input type="checkbox" class=format!("play-reasoning-{}", side.as_str())
                    prop:checked=move || keep.get()
                    on:change=move |event| { keep.set(event_target_checked(&event)); setup.save(); } />
                {t(keep_label)}
            </label>
        </div>
    }
}
