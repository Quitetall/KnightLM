use crate::i18n;
use crate::latest::{Latest, Tasks};
use crate::model::*;
use crate::views::AccountsState;
use crate::views::AppState;
use crate::views::LibraryState;
use crate::views::SettingsState;
use crate::views::number_input::{on_number_commit, on_number_input};
use leptos::prelude::*;

/// What each destination on a hub is for, under its name, and the icon it shows.
fn about(tab: Tab) -> (&'static str, &'static str) {
    match tab {
        Tab::Puzzles => ("puzzles", "hub.puzzles_sub"),
        Tab::Openings => ("openings", "newtab.openings_sub"),
        Tab::Study => ("train", "hub.study_sub"),
        Tab::Practice => ("play", "hub.practice_sub"),
        Tab::Review => ("review", "newtab.review_sub"),
        Tab::Analysis => ("analysis", "newtab.analysis_sub"),
        Tab::Database => ("database", "newtab.library_sub"),
        Tab::Engines => ("settings", "hub.engines_sub"),
        Tab::Tournaments => ("play", "hub.tournaments_sub"),
        Tab::Assistant => ("assistant", "hub.assistant_sub"),
        Tab::Compare => ("analysis", "hub.compare_sub"),
        Tab::Stats => ("review", "hub.stats_sub"),
        _ => ("home", ""),
    }
}

fn destinations(ctx: AppState, tabs: &'static [Tab]) -> impl IntoView {
    let language = ctx.settings.language;
    view! {
        <div class="destination-grid hub-cards">
            {tabs.iter().map(|&tab| {
                let (ico, sub) = about(tab);
                view! {
                    <button class="newtab-card" data-open-view=tab_name(tab) on:click=move |_| crate::handlers::switch_tab(ctx)(tab)>
                        {crate::views::icons::icon(ico)}
                        <span class="newtab-title">{move || i18n::t(&language.get(), tab.label())}</span>
                        <span class="newtab-sub">{move || i18n::t(&language.get(), sub)}</span>
                    </button>
                }
            }).collect_view()}
        </div>
    }
}

pub fn hub(ctx: AppState, tab: Tab, tabs: &'static [Tab]) -> impl IntoView {
    let language = ctx.settings.language;
    view! {
        <section class="panel destination-hub">
            <h1>{move || i18n::t(&language.get(), tab.label())}</h1>
            {destinations(ctx, tabs)}
        </section>
    }
}

pub fn home(ctx: AppState) -> impl IntoView {
    let AccountsState {
        account_import_max,
        account_msg,
        ..
    } = ctx.accounts;
    let LibraryState {
        home_recent,
        players,
        ..
    } = ctx.library;
    let SettingsState {
        language,
        profile_name,
        profile_player,
        settings_status,
        ..
    } = ctx.settings;
    let tasks = Tasks::new();
    // The chosen player's record, fetched while Home is open. Only the newest
    // choice's answer applies, and a failed fetch is shown, not hidden.
    let profile = RwSignal::new(None::<Result<crate::api::Profile, String>>);
    let profile_load = Latest::new();
    Effect::new(move |_| {
        let player = profile_player.get().trim().to_owned();
        let ticket = profile_load.ticket();
        profile.set(None);
        if player.is_empty() {
            return;
        }
        tasks.spawn(async move {
            let answer = crate::api::profile(&player).await;
            if ticket.current() {
                profile.set(Some(answer));
            }
        });
    });
    let new_workspace = crate::handlers::new_workspace(ctx);
    let open_game = crate::handlers::open_game(ctx);
    let persist_settings = crate::handlers::persist_settings(ctx);
    let switch_tab = crate::handlers::switch_tab(ctx);
    view! {
        <section class="home">
            {crate::views::you::your_chess(ctx)}
                <div class="panel">
                    <div class="panel-head"><h2>{move || i18n::t(&language.get(), "home.recent")}</h2></div>
                    <div class="table">
                        <div class="row head">
                            <span>"ID"</span>
                            <span>{move || i18n::side(&language.get(), true)}</span>
                            <span>{move || i18n::side(&language.get(), false)}</span>
                            <span>{move || i18n::t(&language.get(), "db.result")}</span>
                            <span>{move || i18n::t(&language.get(), "db.event")}</span>
                        </div>
                        {move || {
                            home_recent
                                .get()
                                .into_iter()
                                .map(|g| {
                                    let summary = g.clone();
                                    view! {
                                        <button
                                            class="row game"
                                            data-game-id=g.id.to_string()
                                            on:click=move |_| open_game(summary.clone())
                                        >
                                            <span>{g.id.to_string()}</span>
                                            <span>{g.white}</span>
                                            <span>{g.black}</span>
                                            <span>{g.result}</span>
                                            <span class="muted">{g.event.unwrap_or_default()}</span>
                                        </button>
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                    <div class="muted">
                        {move || {
                            if home_recent.get().is_empty() {
                                i18n::t(&language.get(), "home.no_games")
                            } else {
                                ""
                            }
                        }}
                    </div>
                </div>

            <div class="panel">
                <div class="panel-head"><h2>{move || i18n::t(&language.get(), "home.quick")}</h2></div>
                <div class="row-btns">
                    <button on:click=move |_| switch_tab(Tab::Database)>{move || i18n::t(&language.get(), "home.import")}</button>
                    <button on:click=move |_| new_workspace()>{move || i18n::t(&language.get(), "home.new_analysis")}</button>
                    <button on:click=move |_| switch_tab(Tab::Puzzles)>{move || i18n::t(&language.get(), "home.solve")}</button>
                    <button on:click=move |_| {
                        ctx.openings.opening_mode.set(crate::model::OpeningMode::Repertoire);
                        switch_tab(Tab::Openings);
                    }>{move || i18n::t(&language.get(), "home.train")}</button>
                    <button on:click=move |_| switch_tab(Tab::Settings)>{move || i18n::t(&language.get(), "nav.settings")}</button>
                </div>
            </div>

            <details class="panel">
            <summary>{move || i18n::t(&language.get(), "home.profile_settings")}</summary>
            <div class="home-hero">
                <div>
                    <div class="panel-sub">{move || i18n::t(&language.get(), "home.local_account")}</div>
                    <h2 class="home-greeting">
                        {move || i18n::tf(&language.get(), "home.welcome", &[("name", profile_name.get())])}
                    </h2>
                    <div class="muted">
                        {move || i18n::t(&language.get(), "home.local_hint")}
                    </div>
                </div>
                <div class="home-hero-actions">
                    <input
                        type="text"
                        placeholder=move || i18n::t(&language.get(), "home.display_name")
                        prop:value=move || profile_name.get()
                        on:input=move |ev| profile_name.set(event_target_value(&ev))
                    />
                    <button on:click=move |_| persist_settings()>{move || i18n::t(&language.get(), "home.save_profile")}</button>
                    <span class="status">{move || settings_status.get()}</span>
                </div>
            </div>

            <div class="panel accounts">
                <div class="panel-head"><h2>{move || i18n::t(&language.get(), "home.accounts")}</h2></div>
                <div class="account-grid">
                    {account_card(ctx, LICHESS, ctx.accounts.lichess_user_input, Some(ctx.accounts.lichess_token_input))}
                    {account_card(ctx, CHESSCOM, ctx.accounts.chesscom_user_input, None)}
                </div>
                <div class="account-actions">
                    <label>
                        {move || i18n::t(&language.get(), "home.import_count")}
                        <input
                            type="number"
                            min="1"
                            max="500"
                            prop:value=move || account_import_max.get().to_string()
                            on:input=on_number_input(account_import_max)
                            on:change=on_number_commit(account_import_max, 1, 500)
                        />
                    </label>
                    <span class="muted">{move || account_msg.get()}</span>
                </div>
            </div>

                <div class="panel">
                    <div class="panel-head"><h2>{move || i18n::t(&language.get(), "home.profile")}</h2></div>
                    <select
                        prop:value=move || profile_player.get()
                        on:change=move |ev| profile_player.set(event_target_value(&ev))
                    >
                        <option value="">{move || i18n::t(&language.get(), "home.choose_player")}</option>
                        {move || {
                            players
                                .get()
                                .into_iter()
                                .map(|p| {
                                    let games = move || i18n::tn(&language.get(), p.games, "db.count_1", "db.count", &[]);
                                    view! {
                                        <option value=p.name.clone()>
                                            {format!("{} ({})", p.name, games())}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    {move || match profile.get() {
                        None => ().into_any(),
                        Some(Err(error)) => view! { <div class="muted" role="alert">{error}</div> }.into_any(),
                        Some(Ok(p)) => {
                            let lang = language.get();
                            let decided = p.wins + p.draws + p.losses;
                            let games = i18n::tn(&lang, decided, "db.count_1", "db.count", &[]);
                            view! {
                                <div class="profile-card">
                                    <div class="profile-name">{p.name.clone()}</div>
                                    <div class="profile-record">
                                        {i18n::tf(&lang, "home.record", &[
                                            ("wins", p.wins.to_string()),
                                            ("draws", p.draws.to_string()),
                                            ("losses", p.losses.to_string()),
                                        ])}
                                    </div>
                                    <div class="profile-score">
                                        {i18n::tf(&lang, "home.score", &[
                                            ("pct", format!("{:.1}", p.score_pct)),
                                            ("games", games),
                                        ])}
                                    </div>
                                    <div class="muted">
                                        {i18n::tf(&lang, "home.sides", &[
                                            ("white", p.as_white.to_string()),
                                            ("black", p.as_black.to_string()),
                                            ("unfinished", p.unfinished.to_string()),
                                        ])}
                                    </div>
                                </div>
                            }
                            .into_any()
                        }
                    }}
                    <div class="row-btns">
                        <button on:click=move |_| {
                            persist_settings();
                            // Fetches Your chess and the record above again for this player.
                            profile_player.set(profile_player.get_untracked());
                        }>{move || i18n::t(&language.get(), "home.use_account")}</button>
                        <span class="status">{move || settings_status.get()}</span>
                    </div>
                    <div class="muted">
                        {move || {
                            if profile_player.get().trim().is_empty() {
                                i18n::t(&language.get(), "home.pick_player")
                            } else {
                                ""
                            }
                        }}
                    </div>
                </div>
            </details>
        </section>
    }
}

/// What differs between the account cards on Home.
#[derive(Clone, Copy)]
struct AccountKind {
    provider: &'static str,
    label: &'static str,
    user_key: &'static str,
    import_key: &'static str,
    hint_key: &'static str,
    /// The provider's own line about the player: Lichess counts games,
    /// Chess.com says whether they are online.
    detail: fn(&crate::api::AccountProfile, &str) -> Option<String>,
}

const LICHESS: AccountKind = AccountKind {
    provider: "lichess",
    label: "Lichess",
    user_key: "home.lichess_user",
    import_key: "home.import_games",
    hint_key: "home.lichess_hint",
    detail: |p, lang| {
        p.games
            .map(|games| i18n::tn(lang, games, "db.count_1", "db.count", &[]))
    },
};

const CHESSCOM: AccountKind = AccountKind {
    provider: "chesscom",
    label: "Chess.com",
    user_key: "home.chesscom_user",
    import_key: "home.import_month",
    hint_key: "home.chesscom_hint",
    detail: |p, _| p.status.clone(),
};

/// A linked account with its import, or the form that links one. Only
/// Lichess takes a token.
fn account_card(
    ctx: AppState,
    kind: AccountKind,
    user: RwSignal<String>,
    token: Option<RwSignal<String>>,
) -> impl IntoView {
    let AccountsState {
        account_busy,
        accounts,
        ..
    } = ctx.accounts;
    let SettingsState { language, .. } = ctx.settings;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    move || {
        let account =
            accounts.with(|list| list.iter().find(|a| a.provider == kind.provider).cloned());
        match account.filter(|a| a.linked) {
            Some(account) => {
                let profile = account.profile;
                let username = profile
                    .as_ref()
                    .map(|p| p.username.clone())
                    .unwrap_or_default();
                let about = profile
                    .as_ref()
                    .map(|p| {
                        [
                            p.name.clone(),
                            p.rating.map(|r| {
                                i18n::tf(
                                    &language.get(),
                                    "home.rating",
                                    &[("rating", r.to_string())],
                                )
                            }),
                            (kind.detail)(p, &language.get()),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ")
                    })
                    .unwrap_or_default();
                view! {
                    <div class="account-card">
                        <div class="account-head">
                            <span class="account-name">{kind.label}</span>
                            <span class="best">{username}</span>
                        </div>
                        <div class="muted">{about}</div>
                        <div class="row-btns">
                            <button
                                disabled=move || account_busy.get()
                                on:click=move |_| crate::handlers::import_account(ctx)(kind.provider)
                            >
                                {move || tr(kind.import_key)}
                            </button>
                            <button on:click=move |_| crate::handlers::unlink_account(ctx)(kind.provider)>{move || tr("home.unlink")}</button>
                        </div>
                    </div>
                }
                .into_any()
            }
            None => view! {
                <div class="account-card">
                    <div class="account-head">
                        <span class="account-name">{kind.label}</span>
                    </div>
                    <div class="account-form">
                        <input
                            type="text"
                            placeholder=move || tr(kind.user_key)
                            prop:value=move || user.get()
                            on:input=move |ev| user.set(event_target_value(&ev))
                        />
                        {token.map(|token| view! {
                            <input
                                type="text"
                                autocomplete="off"
                                placeholder=move || tr("home.token")
                                prop:value=move || token.get()
                                on:input=move |ev| token.set(event_target_value(&ev))
                            />
                        })}
                        <button
                            disabled=move || account_busy.get()
                            on:click=move |_| crate::handlers::link_account(ctx)(kind.provider)
                        >
                            {move || tr("home.link")}
                        </button>
                    </div>
                    <div class="muted">{move || tr(kind.hint_key)}</div>
                </div>
            }
            .into_any(),
        }
    }
}
