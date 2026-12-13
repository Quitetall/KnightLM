//! The managed KnightLM runtime, as the Play screen shows it: whether the model
//! is on this computer, getting it (about 1.4 GB), starting it for a game and
//! stopping it to free its memory.
//! Talks to `/api/knightlm/runtime/...`; every failure becomes a sentence.

use crate::latest::{Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api::{self, Phase, RuntimeMode, RuntimeStatus};
use crate::i18n;

/// A failure as a sentence: a body that is JSON (or empty) never reaches the screen.
pub fn plain(lang: &str, error: &str) -> String {
    let text = error.trim();
    if text.is_empty() || text.starts_with('{') || text.starts_with('[') || text.starts_with('<') {
        i18n::t(lang, "play.went_wrong").to_string()
    } else {
        text.to_string()
    }
}

fn mb(bytes: u64) -> String {
    format!("{}", bytes / 1_000_000)
}

/// The runtime's state and the calls that change it.
#[derive(Clone, Copy)]
pub struct Runtime {
    tasks: Tasks,
    language: RwSignal<String>,
    pub status: RwSignal<Option<RuntimeStatus>>,
    polling: RwSignal<bool>,
    pub error: RwSignal<String>,
}

impl Runtime {
    pub fn new(tasks: Tasks, language: RwSignal<String>) -> Self {
        let runtime = Self {
            tasks,
            language,
            status: RwSignal::new(None),
            polling: RwSignal::new(false),
            error: RwSignal::new(String::new()),
        };
        runtime.poll();
        runtime
    }

    /// Installed and able to start (or already running).
    pub fn installed(self) -> bool {
        self.status
            .with(|s| s.as_ref().is_some_and(|s| s.installed))
    }

    /// Downloading or setting up: a game cannot start yet.
    pub fn not_ready(self) -> bool {
        self.status.with(|s| {
            s.as_ref().is_some_and(|s| {
                matches!(
                    s.phase,
                    Phase::NotInstalled
                        | Phase::Downloading { .. }
                        | Phase::Verifying
                        | Phase::SettingUp { .. }
                )
            })
        })
    }

    /// Poll the runtime while something is in flight.
    pub fn poll(self) {
        if self.polling.get_untracked() {
            return;
        }
        self.polling.set(true);
        self.tasks.spawn(async move {
            while let Ok(status) = api::knightlm_runtime().await {
                let active = matches!(
                    status.phase,
                    Phase::Downloading { .. }
                        | Phase::Verifying
                        | Phase::SettingUp { .. }
                        | Phase::Starting
                );
                self.status.set(Some(status));
                if !active {
                    break;
                }
                gloo_timers::future::TimeoutFuture::new(800).await;
            }
            self.polling.set(false);
        });
    }

    pub fn install(self) {
        self.error.set(String::new());
        self.tasks.spawn(async move {
            match api::install_knightlm_runtime().await {
                Ok(status) => self.status.set(Some(status)),
                Err(error) => self
                    .error
                    .set(plain(&self.language.get_untracked(), &error)),
            }
            self.poll();
        });
    }

    /// Stop the model to free its memory; the next game starts it again.
    pub fn stop(self) {
        self.error.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::stop_knightlm_runtime().await {
                Ok(status) => {
                    let _ = self.status.try_set(Some(status));
                }
                Err(error) => {
                    let lang = self.language.try_get_untracked().unwrap_or_default();
                    let _ = self.error.try_set(plain(&lang, &error));
                }
            }
        });
    }

    /// The provider reference a seat names the registered model by.
    pub fn provider(status: &RuntimeStatus) -> Option<String> {
        status
            .provider_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(|id| format!("provider:{id}"))
    }

    /// Start the model and return the provider reference its seat uses.
    pub async fn start(self, lang: &str) -> Result<String, String> {
        match api::start_knightlm_runtime().await {
            Ok(status) => {
                let provider = Self::provider(&status);
                self.status.set(Some(status));
                provider.ok_or_else(|| i18n::t(lang, "playai.not_registered").to_string())
            }
            Err(error) => {
                self.poll();
                Err(plain(lang, &error))
            }
        }
    }

    /// What the runtime is doing, in words, with a button to get the model.
    pub fn panel(self, language: Signal<String>) -> impl IntoView {
        move || {
            let lang = language.get();
            let status = self.status.get();
            let mut lines: Vec<String> = Vec::new();
            let mut progress: Option<(u64, u64)> = None;
            let mut can_get = false;
            let mut can_stop = false;
            match status.as_ref().map(|s| (&s.phase, s)) {
                Some((Phase::NotInstalled, s)) => {
                    lines.push(i18n::t(&lang, "playai.get_size").to_string());
                    can_get = true;
                    if !s.python.found && !s.python_downloadable && s.mode == RuntimeMode::Real {
                        lines.push(i18n::t(&lang, "playai.no_python").to_string());
                    }
                }
                Some((Phase::Downloading { bytes, total, .. }, _)) => {
                    let (done, total) = (*bytes, (*total).max(1));
                    progress = Some((done, total));
                    lines.push(i18n::tf(
                        &lang,
                        "playai.downloading",
                        &[("done", mb(done)), ("total", mb(total))],
                    ));
                }
                Some((Phase::Verifying, _)) => {
                    lines.push(i18n::t(&lang, "playai.verifying").to_string())
                }
                Some((Phase::SettingUp { step }, _)) => {
                    lines.push(i18n::t(&lang, "playai.setting_up").to_string());
                    if !step.is_empty() {
                        lines.push(step.clone());
                    }
                }
                Some((Phase::Ready, _)) => lines.push(i18n::t(&lang, "playai.ready").to_string()),
                Some((Phase::Starting, _)) => {
                    lines.push(i18n::t(&lang, "playai.starting").to_string());
                    can_stop = true;
                }
                Some((Phase::Running { .. }, _)) => {
                    lines.push(i18n::t(&lang, "playai.running").to_string());
                    can_stop = true;
                }
                Some((Phase::Error { message, .. }, _)) => {
                    lines.push(plain(&lang, message));
                    can_get = true;
                }
                None => lines.push(i18n::t(&lang, "playai.checking").to_string()),
            }
            if let Some(s) = status.as_ref().filter(|s| s.installed) {
                lines.push(s.device_note.clone());
            }
            if status.as_ref().is_some_and(|s| s.mode == RuntimeMode::Fake) {
                lines.push(i18n::t(&lang, "playai.fake_note").to_string());
            }
            view! {
                <div class="playai-model" role="status">
                    {lines.into_iter().map(|line| view! { <p>{line}</p> }).collect_view()}
                    {progress.map(|(done, total)| view! {
                        <progress class="playai-progress" max=total.to_string() value=done.to_string()></progress>
                    })}
                    {can_get.then(|| view! {
                        <button type="button" class="btn playai-get" on:click=move |_| self.install()>
                            {move || i18n::t(&language.get(), "playai.get_model")}
                        </button>
                    })}
                    {can_stop.then(|| view! {
                        <button type="button" class="btn playai-stop"
                            title=move || i18n::t(&language.get(), "playai.stop_hint")
                            on:click=move |_| self.stop()>
                            {move || i18n::t(&language.get(), "playai.stop")}
                        </button>
                    })}
                    <p class="playai-error" role="alert">{move || self.error.get()}</p>
                </div>
            }
        }
    }
}
