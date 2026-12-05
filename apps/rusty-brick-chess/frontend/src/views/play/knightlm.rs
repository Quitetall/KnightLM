//! The managed KnightLM runtime, as the Play screen shows it: whether the model
//! is on this computer, getting it (about 1.4 GB), and starting it for a game.
//! Talks to `/api/knightlm/runtime/...`; every failure becomes a sentence.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use crate::i18n;

/// A failure as a sentence: a body that is JSON (or empty) never reaches the screen.
pub fn plain(error: &str) -> String {
    let text = error.trim();
    if text.is_empty() || text.starts_with('{') || text.starts_with('[') || text.starts_with('<') {
        "Something went wrong. Please try again.".to_string()
    } else {
        text.to_string()
    }
}

async fn runtime_call(method: &str, path: &str) -> Result<Value, String> {
    let request = if method == "POST" {
        gloo_net::http::Request::post(path)
    } else {
        gloo_net::http::Request::get(path)
    };
    let response = request.send().await.map_err(|e| e.to_string())?;
    let ok = response.ok();
    let text = response.text().await.map_err(|e| e.to_string())?;
    let value = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    if ok {
        Ok(value)
    } else {
        Err(value["error"].as_str().unwrap_or("").to_string())
    }
}

fn mb(bytes: u64) -> String {
    format!("{}", bytes / 1_000_000)
}

/// The runtime's state and the calls that change it.
#[derive(Clone, Copy)]
pub struct Runtime {
    pub status: RwSignal<Value>,
    polling: RwSignal<bool>,
    pub error: RwSignal<String>,
}

impl Runtime {
    pub fn new() -> Self {
        let runtime = Self {
            status: RwSignal::new(Value::Null),
            polling: RwSignal::new(false),
            error: RwSignal::new(String::new()),
        };
        runtime.poll();
        runtime
    }

    pub fn state(self) -> String {
        self.status
            .with(|s| s["phase"]["state"].as_str().unwrap_or("").to_string())
    }

    /// Installed and able to start (or already running).
    pub fn installed(self) -> bool {
        self.status.with(|s| s["installed"] == true)
    }

    /// Downloading or setting up: a game cannot start yet.
    pub fn not_ready(self) -> bool {
        matches!(
            self.state().as_str(),
            "not_installed" | "downloading" | "verifying" | "setting_up"
        )
    }

    /// Poll the runtime while something is in flight.
    pub fn poll(self) {
        if self.polling.get_untracked() {
            return;
        }
        self.polling.set(true);
        spawn_local(async move {
            loop {
                match runtime_call("GET", "/api/knightlm/runtime").await {
                    Ok(value) => {
                        let active = matches!(
                            value["phase"]["state"].as_str().unwrap_or(""),
                            "downloading" | "verifying" | "setting_up" | "starting"
                        );
                        self.status.set(value);
                        if !active {
                            break;
                        }
                    }
                    Err(_) => break,
                }
                gloo_timers::future::TimeoutFuture::new(800).await;
            }
            self.polling.set(false);
        });
    }

    pub fn install(self) {
        self.error.set(String::new());
        spawn_local(async move {
            match runtime_call("POST", "/api/knightlm/runtime/install").await {
                Ok(value) => self.status.set(value),
                Err(error) => self.error.set(plain(&error)),
            }
            self.poll();
        });
    }

    /// Start the model and return the provider reference its seat uses.
    pub async fn start(self) -> Result<String, String> {
        match runtime_call("POST", "/api/knightlm/runtime/start").await {
            Ok(value) => {
                let provider = value["provider_id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                self.status.set(value);
                Ok(format!("provider:{provider}"))
            }
            Err(error) => {
                self.poll();
                Err(plain(&error))
            }
        }
    }

    /// What the runtime is doing, in words, with a button to get the model.
    pub fn panel(self, language: Signal<String>) -> impl IntoView {
        move || {
            let lang = language.get();
            let s = self.status.get();
            let phase = &s["phase"];
            let mut lines: Vec<String> = Vec::new();
            let mut progress: Option<(u64, u64)> = None;
            let mut can_get = false;
            match phase["state"].as_str().unwrap_or("") {
                "not_installed" => {
                    lines.push(i18n::t(&lang, "playai.get_size").to_string());
                    can_get = true;
                    if s["python"]["found"] == false
                        && s["python_downloadable"] == false
                        && s["mode"] == "real"
                    {
                        lines.push(i18n::t(&lang, "playai.no_python").to_string());
                    }
                }
                "downloading" => {
                    let done = phase["bytes"].as_u64().unwrap_or(0);
                    let total = phase["total"].as_u64().unwrap_or(1).max(1);
                    progress = Some((done, total));
                    lines.push(i18n::tf(
                        &lang,
                        "playai.downloading",
                        &[("done", mb(done)), ("total", mb(total))],
                    ));
                }
                "verifying" => lines.push(i18n::t(&lang, "playai.verifying").to_string()),
                "setting_up" => {
                    lines.push(i18n::t(&lang, "playai.setting_up").to_string());
                    if let Some(step) = phase["step"].as_str().filter(|s| !s.is_empty()) {
                        lines.push(step.to_string());
                    }
                }
                "ready" => lines.push(i18n::t(&lang, "playai.ready").to_string()),
                "starting" => lines.push(i18n::t(&lang, "playai.starting").to_string()),
                "running" => lines.push(i18n::t(&lang, "playai.running").to_string()),
                "error" => {
                    lines.push(plain(phase["message"].as_str().unwrap_or("")));
                    can_get = true;
                }
                _ => lines.push(i18n::t(&lang, "playai.checking").to_string()),
            }
            if let Some(note) = s["device_note"].as_str().filter(|_| s["installed"] == true) {
                lines.push(note.to_string());
            }
            if s["mode"] == "fake" {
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
                    <p class="playai-error" role="alert">{move || self.error.get()}</p>
                </div>
            }
        }
    }
}
