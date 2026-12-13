//! The Tournaments page: model tournaments the server plays, their rounds and
//! standings, and the leaderboard across every rated game.

mod detail;
mod entry;
mod leaderboard;

use crate::latest::{Latest, Tasks};
use leptos::prelude::*;
use rbc_wire::{Provider, SeatRef, TournamentDetail, TournamentRow};

use crate::i18n;
use crate::views::AppState;
use crate::{ai_api, api};

/// The page's state, shared by its parts.
#[derive(Clone, Copy)]
struct Page {
    ctx: AppState,
    tasks: Tasks,
    language: RwSignal<String>,
    message: RwSignal<String>,
    /// None until the list has loaded once, so a failed load is not shown as
    /// "none yet".
    list: RwSignal<Option<Vec<TournamentRow>>>,
    selected: RwSignal<Option<String>>,
    detail: RwSignal<Option<TournamentDetail>>,
    /// The newest reader of the selected tournament: one that follows a run
    /// stops when another starts.
    following: Latest,
    list_load: Latest,
    log: RwSignal<Vec<String>>,
    busy: RwSignal<bool>,
    /// Registered providers, which name their seats.
    providers: RwSignal<Vec<Provider>>,
}

impl Page {
    fn tr(self, key: &'static str) -> impl Fn() -> &'static str + Copy {
        let language = self.language;
        move || i18n::t(&language.get(), key)
    }

    /// Read the registered providers again: a seat names its provider by
    /// label, and one registered since the page opened would otherwise show
    /// without it.
    fn reload_providers(self) {
        self.tasks.spawn(async move {
            match api::list_providers().await {
                Ok(providers) => self.providers.set(providers),
                Err(error) => self.message.set(error),
            }
        });
    }

    fn reload_list(self) {
        let ticket = self.list_load.ticket();
        self.tasks.spawn(async move {
            let list = ai_api::list_tournaments().await;
            if !ticket.current() {
                return;
            }
            match list {
                Ok(list) => self.list.set(Some(list)),
                Err(error) => self.message.set(error),
            }
        });
    }

    /// Read tournament `id`, and keep reading it every two seconds while the
    /// server plays it.
    fn follow(self, id: String) {
        let ticket = self.following.ticket();
        self.tasks.spawn(async move {
            loop {
                let detail = ai_api::tournament_detail(&id).await;
                if !ticket.current() {
                    return;
                }
                let running = match detail {
                    Ok(detail) => {
                        let running = detail.tournament.status == "Running";
                        self.detail.set(Some(detail));
                        running
                    }
                    Err(error) => {
                        self.message.set(error);
                        false
                    }
                };
                if !running {
                    break;
                }
                gloo_timers::future::TimeoutFuture::new(2000).await;
                if !ticket.current() {
                    return;
                }
            }
            self.reload_list();
        });
    }
}

/// A status as the server spells it, in words.
fn status_key(status: &str) -> &'static str {
    match status {
        "Running" | "running" => "tour.status_running",
        "Finished" | "finished" => "tour.status_finished",
        _ => "tour.status_paused",
    }
}

/// The seat a competitor id names (`llm:<provider>:<model>`), where the
/// provider is one word or a `local:` or `provider:` reference.
fn seat_of(competitor: &str) -> Option<SeatRef> {
    let rest = competitor.strip_prefix("llm:")?;
    let (kind, rest) = rest.split_once(':')?;
    let (provider, model) = match rest.split_once(':') {
        Some((name, model)) if kind == "local" || kind == "provider" => {
            (format!("{kind}:{name}"), model)
        }
        _ => (kind.to_owned(), rest),
    };
    (!model.is_empty()).then(|| SeatRef {
        provider,
        model: model.to_owned(),
    })
}

/// A seat as a person knows it: the model, and where it runs.
fn seat_name(seat: &SeatRef, providers: &[Provider]) -> String {
    let place = match seat.provider.split_once(':') {
        Some(("provider", id)) => providers
            .iter()
            .find(|provider| provider.id == id)
            .map(|provider| provider.label.clone()),
        Some(("local", label)) => Some(label.to_owned()),
        _ if seat.provider == "local" => None,
        _ => Some(seat.provider.clone()),
    };
    match place {
        Some(place) if place != seat.model => format!("{} ({place})", seat.model),
        _ => seat.model.clone(),
    }
}

/// A competitor id as a person knows it.
fn competitor_name(competitor: &str, providers: &[Provider]) -> String {
    seat_of(competitor).map_or_else(|| competitor.to_owned(), |seat| seat_name(&seat, providers))
}

pub fn tournaments(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let page = Page {
        ctx,
        tasks,
        language: ctx.settings.language,
        message: ctx.shell.status,
        list: RwSignal::new(None),
        selected: RwSignal::new(None),
        detail: RwSignal::new(None),
        following: Latest::new(),
        list_load: Latest::new(),
        log: RwSignal::new(Vec::new()),
        busy: RwSignal::new(false),
        providers: RwSignal::new(Vec::new()),
    };
    let board = leaderboard::Board::new(page);
    Effect::new(move |_| page.reload_list());
    // A finished game can close a rating period: read the leaderboard again.
    Effect::new(move |decided: Option<Option<usize>>| {
        let now = page.detail.with(|detail| {
            detail.as_ref().map(|d| {
                d.tournament
                    .schedule
                    .rounds
                    .iter()
                    .flat_map(|round| &round.games)
                    .filter(|game| game.outcome.is_some())
                    .count()
            })
        });
        if let (Some(Some(before)), Some(now)) = (decided, now)
            && before != now
        {
            board.reload();
        }
        now
    });
    Effect::new(move |_| {
        if let Some(id) = page.selected.get() {
            page.detail.set(None);
            page.follow(id);
        }
    });

    view! {
        <section class="panel competition-view">
            <div class="panel-head">
                <h2>{page.tr("play.tournaments")}</h2>
                <button class="tournament-refresh" on:click=move |_| {
                    board.reload();
                    page.reload_list();
                    if let Some(id) = page.selected.get_untracked() {
                        page.follow(id);
                    }
                }>{page.tr("approvals.refresh")}</button>
            </div>
            <div class="match-panel">
                {leaderboard::leaderboard(page, board)}
                <section class="tournaments">
                    <h3>{page.tr("play.tournaments")}</h3>
                    {entry::form(page)}
                    {detail::controls(page)}
                    {detail::list(page)}
                    {detail::rounds(page)}
                    {detail::log(page)}
                    {detail::standings(page)}
                </section>
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, label: &str) -> Provider {
        serde_json::from_value(serde_json::json!({
            "id": id, "label": label, "kind": "openai_compatible", "base_url": "http://x",
            "key_ref": null, "key_resolves": false, "key_source": "", "models": [],
            "created": 0, "updated": 0,
        }))
        .unwrap()
    }

    #[test]
    fn a_competitor_reads_as_its_model_and_where_it_runs() {
        let providers = [provider("3f2a", "OpenRouter")];
        for (id, name) in [
            ("llm:provider:3f2a:qwen3:8b", "qwen3:8b (OpenRouter)"),
            ("llm:provider:gone:m", "m"),
            ("llm:local:Ollama:llama3:8b", "llama3:8b (Ollama)"),
            ("llm:local:rbc-test-bot:rbc-test-bot", "rbc-test-bot"),
            ("llm:local:assistant", "assistant"),
            ("llm:fixture:Quartz", "Quartz (fixture)"),
            ("engine:stockfish", "engine:stockfish"),
            ("llm:local:", "llm:local:"),
        ] {
            assert_eq!(competitor_name(id, &providers), name, "{id}");
        }
    }
}
