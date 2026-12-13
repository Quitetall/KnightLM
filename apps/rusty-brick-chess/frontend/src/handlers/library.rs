//! Library handlers: the game database, collections, imports, tags, reports, online accounts.

use crate::latest::spawn_detached;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::model::*;
use crate::views::AccountsState;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::LibraryState;
use crate::views::OpeningState;
use crate::views::PuzzlesState;
use crate::views::SettingsState;
use crate::views::ShellState;
use crate::{api, i18n};
use leptos::ev::MouseEvent;

/// Reloads the Library list and its catalogs. Reads the filters untracked:
/// every control that changes one calls reload itself.
pub(crate) fn reload(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let OpeningState { reps, .. } = s.openings;
    let PuzzlesState { attempts, .. } = s.puzzles;
    let LibraryState {
        active_collection,
        collections,
        db_list,
        event_filter,
        events,
        filter_date_from,
        filter_date_to,
        filter_elo_max,
        filter_elo_min,
        filter_result,
        filter_variant,
        games,
        home_refresh,
        library_load,
        library_page,
        listed,
        players,
        query,
        sort_by,
        stats,
        total,
        ..
    } = s.library;
    move || {
        home_refresh.update(|epoch| *epoch += 1);
        let ticket = library_load.ticket();
        library_page.ticket();
        let filters = api::Filters {
            player: query.get_untracked(),
            event: event_filter.get_untracked(),
            collection: active_collection.get_untracked(),
            date_from: filter_date_from.get_untracked(),
            date_to: filter_date_to.get_untracked(),
            result: filter_result.get_untracked(),
            elo_min: filter_elo_min.get_untracked(),
            elo_max: filter_elo_max.get_untracked(),
            variant: filter_variant.get_untracked(),
            sort: sort_by.get_untracked(),
        };
        spawn_detached(async move {
            let result = api::list_games(&filters, 0).await;
            if !ticket.current() {
                return;
            }
            match result {
                Ok((g, t)) => {
                    listed.set_value(filters);
                    games.set(g);
                    total.set(t);
                }
                Err(e) => status.set(e),
            }
        });
        spawn_detached(async move {
            if let Ok(list) = api::databases().await {
                let open = open_database(&list);
                db_list.set(list);
                if let Some(open) = open {
                    keep_games_of(s, &open);
                }
            }
            if let Ok(s) = api::stats().await {
                stats.set(s);
            }
            if let Ok(a) = api::puzzle_attempts(8).await {
                attempts.set(a);
            }
            if let Ok(r) = api::repertoires().await {
                reps.set(r);
            }
            if let Ok(c) = api::collections().await {
                collections.set(c);
            }
            if let Ok(p) = api::players().await {
                players.set(p);
            }
            if let Ok(e) = api::events().await {
                events.set(e);
            }
        });
    }
}

/// Adds the next page of games to the Library list, with the filters the list
/// was loaded with. A reload asked for meanwhile, or a newer page, makes this
/// one stale even with the same filters: the list it would extend is gone.
pub(crate) fn load_more_games(s: AppState) -> impl Fn() + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        games,
        library_page,
        listed,
        total,
        ..
    } = s.library;
    move || {
        let ticket = library_page.ticket();
        let filters = listed.get_value();
        let offset = games.with_untracked(Vec::len);
        spawn_detached(async move {
            let result = api::list_games(&filters, offset).await;
            let unchanged = ticket.current()
                && listed
                    .try_with_value(|now| *now == filters)
                    .unwrap_or(false)
                && games.try_with_untracked(Vec::len) == Some(offset);
            if !unchanged {
                return;
            }
            match result {
                Ok((more, t)) => {
                    games.update(|list| list.extend(more));
                    total.set(t);
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn add_collection_clicked(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState { new_collection, .. } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_| {
        let name = new_collection.get();
        if name.trim().is_empty() {
            return;
        }
        spawn_detached(async move {
            match api::create_collection(name.trim()).await {
                Ok(c) => {
                    new_collection.set(String::new());
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d01",
                        &[("name", c.name.clone())],
                    ));
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

/// After the server opened the database file `name`, an existing one or a new
/// one. Game ids are SQLite rowids, so the same number names a different game
/// in the new file: no tab, list or selection may keep one, or an edit or
/// Delete would hit that other game, and a row clicked before the reload
/// answers would open it. Tabs keep their moves, the active one too, so a
/// game tab becomes an unsaved analysis line.
fn forget_old_database(s: AppState, name: &str) {
    s.shell
        .workspaces
        .update(|list| list.iter_mut().for_each(Workspace::forget_game));
    s.library.games.set(Vec::new());
    s.library.total.set(0);
    s.library.home_recent.set(Vec::new());
    s.practice.practice_games.set(Vec::new());
    s.practice.practice_pick.set(0);
    // Until the list comes back, a game opened is recorded in the file named,
    // or in no file when the file is new, never in the old one.
    s.library
        .db_list
        .update(|list| list.iter_mut().for_each(|db| db.current = db.name == name));
    s.library.query.set(String::new());
    s.library.active_collection.set(None);
    s.library.event_filter.set(None);
    forget_open_game(s);
}

/// Clears the game the analysis view shows, and drops its extras in flight.
fn forget_open_game(s: AppState) {
    s.analysis.game_load.cancel();
    s.analysis.selected_game_id.set(None);
    s.analysis.game_detail.set(None);
    s.clock.clock_game.set(None);
    s.analysis.edit_moves_for.set(None);
    s.analysis.moves_text.set(String::new());
}

/// Now that `open` is known to be the open file, settles which file each tab's
/// game is in (`Workspace::settle_game`). A game of another file means the
/// file was switched from another window: it goes as a switch here would take
/// it, and the analysis view lets it go too when it was the active tab's.
fn keep_games_of(s: AppState, open: &str) {
    api::games_are_in(open);
    let active = s.shell.active_ws.get_untracked();
    let mut active_forgot = false;
    s.shell.workspaces.maybe_update(|list| {
        let mut changed = false;
        for ws in list.iter_mut() {
            let had = ws.game_id().is_some();
            changed |= ws.settle_game(open);
            active_forgot |= ws.key == active && had && ws.game_id().is_none();
        }
        changed
    });
    if active_forgot {
        forget_open_game(s);
    }
}

pub(crate) fn switch_db(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |ev: leptos::ev::Event| {
        let name = event_target_value(&ev);
        if name.is_empty() {
            return;
        }
        spawn_detached(async move {
            match api::switch_database(&name).await {
                Ok(()) => {
                    forget_old_database(s, &name);
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d02",
                        &[("name", name.clone())],
                    ));
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn create_db(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState { new_database, .. } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let name = new_database.get();
        if name.trim().is_empty() {
            return;
        }
        spawn_detached(async move {
            match api::create_database(name.trim()).await {
                Ok(()) => {
                    new_database.set(String::new());
                    forget_old_database(s, name.trim());
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d03",
                        &[("name", name.trim().to_string())],
                    ));
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn rename_collection(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        collection_name,
        manage_collection,
        ..
    } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let id = manage_collection.get();
        let name = collection_name.get();
        if id <= 0 || name.trim().is_empty() {
            return;
        }
        spawn_detached(async move {
            match api::rename_collection(id, name.trim()).await {
                Ok(()) => {
                    collection_name.set(String::new());
                    status.set(i18n::t(&language.get(), "status.m07").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn delete_collection(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        active_collection,
        manage_collection,
        ..
    } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let id = manage_collection.get();
        if id <= 0 {
            return;
        }
        let confirmed = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(i18n::t(&language.get(), "db.delete_collection"))
                    .ok()
            })
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        spawn_detached(async move {
            match api::delete_collection(id).await {
                Ok(()) => {
                    if active_collection.get_untracked() == Some(id) {
                        active_collection.set(None);
                    }
                    manage_collection.set(0);
                    status.set(i18n::t(&language.get(), "status.m06").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn search_position(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        games,
        library_load,
        partial_search,
        position_fen,
        position_variant,
        total,
        ..
    } = s.library;
    let SettingsState { language, .. } = s.settings;
    move |_: leptos::ev::MouseEvent| {
        let f = position_fen.get();
        if f.trim().is_empty() {
            return;
        }
        let ticket = library_load.ticket();
        let partial = partial_search.get_untracked();
        let variant = position_variant.get_untracked();
        spawn_detached(async move {
            let result = api::search_position(&f, partial, &variant).await;
            if !ticket.current() {
                return;
            }
            match result {
                Ok(found) => {
                    total.set(found.len() as i64);
                    games.set(found);
                    status.set(i18n::t(&language.get(), "status.m19").into());
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn add_game_to_collection(
    s: AppState,
) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState {
        selected_game_id, ..
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let LibraryState { add_collection, .. } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(gid) = selected_game_id.get() else {
            return;
        };
        let cid = add_collection.get();
        if cid <= 0 {
            return;
        }
        spawn_detached(async move {
            match api::add_to_collection(cid, gid).await {
                Ok(()) => {
                    status.set(i18n::t(&language.get(), "status.m00").into());
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn import(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        import_busy,
        import_text,
        ..
    } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_| {
        let text = import_text.get_untracked();
        // A second click while the first import runs would store the games twice.
        if text.trim().is_empty() || import_busy.get_untracked() {
            return;
        }
        import_busy.set(true);
        spawn_detached(async move {
            match api::import_pgn(&text).await {
                Ok(done) => {
                    status.set(imported_status(&language.get(), &done, None));
                    import_text.set(String::new());
                    reload();
                }
                Err(e) => status.set(e),
            }
            import_busy.set(false);
        });
    }
}

/// An annotated game pasted on the Analysis board: stored in the Library and
/// opened from there, so its variations, comments and NAGs stay with it.
pub(crate) fn open_pasted_game(s: AppState) -> impl Fn(String) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState { import_busy, .. } = s.library;
    let SettingsState { language, .. } = s.settings;
    let open_game = crate::handlers::open_game(s);
    let reload = crate::handlers::reload(s);
    move |pgn: String| {
        if import_busy.get_untracked() {
            return;
        }
        import_busy.set(true);
        spawn_detached(async move {
            let opened = async {
                let done = api::import_pgn(&pgn).await?;
                let first = *done.imported.first().ok_or_else(|| {
                    i18n::t(&language.get_untracked(), "analysis.paste_no_game").to_owned()
                })?;
                Ok::<_, String>((api::get_game(first).await?, done))
            };
            match opened.await {
                Ok((game, done)) => {
                    open_game(game);
                    let lang = language.get_untracked();
                    status.set(if done.skipped == 0 {
                        i18n::t(&lang, "analysis.paste_saved").into()
                    } else {
                        imported_status(&lang, &done, None)
                    });
                    reload();
                }
                Err(e) => status.set(e),
            }
            import_busy.set(false);
        });
    }
}

pub(crate) fn import_file(s: AppState) -> impl Fn(String, String) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState { recent_files, .. } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |name: String, text: String| {
        if text.trim().is_empty() {
            status.set(i18n::tf(
                &language.get(),
                "status.d06",
                &[("name", name.clone())],
            ));
            return;
        }
        spawn_detached(async move {
            match api::import_pgn(&text).await {
                Ok(done) => {
                    status.set(imported_status(&language.get(), &done, Some(&name)));
                    let n = done.imported.len();
                    recent_files.update(|list| {
                        list.retain(|(existing, _)| existing != &name);
                        list.insert(0, (name.clone(), n));
                        list.truncate(8);
                    });
                    write_recent_files(&recent_files.get_untracked());
                    reload();
                }
                Err(error) => status.set(i18n::tf(
                    &language.get(),
                    "status.d08",
                    &[("name", name.clone()), ("error", error.to_string())],
                )),
            }
        });
    }
}

/// What an import stored, from `source` when it was a file, and which games
/// it skipped and why.
fn imported_status(lang: &str, done: &api::GamesImported, source: Option<&str>) -> String {
    let mut values = vec![
        ("n", done.imported.len().to_string()),
        ("skipped", done.skipped.to_string()),
        ("problems", done.problems.join("; ")),
    ];
    let key = match (source, done.skipped) {
        (None, 0) => "status.d05",
        (None, _) => "status.d05_skipped",
        (Some(_), 0) => "status.d10",
        (Some(_), _) => "status.d10_skipped",
    };
    if let Some(source) = source {
        values.push(("source", source.to_owned()));
    }
    i18n::tf(lang, key, &values)
}

pub(crate) fn read_file(s: AppState) -> impl Fn(web_sys::File) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let import_file = crate::handlers::import_file(s);
    move |file: web_sys::File| {
        let name = file.name();
        read_file_as(&file, ReadAs::Text, move |text| match text {
            Some(text) => import_file(name, text),
            None => status.set(i18n::tf(
                &language.get_untracked(),
                "status.file_unreadable",
                &[("name", name)],
            )),
        });
    }
}

pub(crate) fn on_file_pick(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let read_file = crate::handlers::read_file(s);
    move |ev: leptos::ev::Event| {
        let Some(input) = ev
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        if let Some(files) = input.files() {
            for index in 0..files.length() {
                if let Some(file) = files.get(index) {
                    read_file(file);
                }
            }
        }
        input.set_value("");
    }
}

pub(crate) fn import_online(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let ShellState { status, .. } = s.shell;
    let LibraryState {
        import_busy,
        online_max,
        online_provider,
        online_user,
        ..
    } = s.library;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let user = online_user.get_untracked();
        if user.trim().is_empty() || import_busy.get_untracked() {
            return;
        }
        import_busy.set(true);
        let provider = online_provider.get_untracked();
        let max = online_max.get_untracked();
        status.set(i18n::t(&language.get(), "status.m11").into());
        spawn_detached(async move {
            match api::import_online(&provider, user.trim(), max).await {
                Ok((n, skipped)) => {
                    status.set(if skipped > 0 {
                        i18n::tf(
                            &language.get(),
                            "status.d09",
                            &[
                                ("n", n.to_string()),
                                ("provider", provider.clone()),
                                ("skipped", skipped.to_string()),
                            ],
                        )
                    } else {
                        i18n::tf(
                            &language.get(),
                            "status.d10",
                            &[("n", n.to_string()), ("source", provider.clone())],
                        )
                    });
                    reload();
                }
                Err(e) => status.set(e),
            }
            import_busy.set(false);
        });
    }
}

pub(crate) fn classify(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AnalysisState {
        evals,
        report,
        reporting,
        selected_game_id,
        ..
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let SettingsState { settings_depth, .. } = s.settings;
    move |_| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        reporting.set(true);
        spawn_detached(async move {
            let depth = settings_depth.get_untracked();
            let answer = api::game_report(id, depth).await;
            // A report for a game you have since left belongs to that game:
            // shown here, "Annotate game" would write it into this one.
            if selected_game_id.get_untracked() != Some(id) {
                reporting.set(false);
                return;
            }
            match answer {
                Ok(r) => {
                    report.set(Some(r));
                    reporting.set(false);
                    if let Ok(e) = api::evals(id, None).await
                        && selected_game_id.get_untracked() == Some(id)
                    {
                        evals.set(e);
                    }
                }
                Err(e) => {
                    status.set(e);
                    reporting.set(false);
                }
            }
        });
    }
}

pub(crate) fn save_tags(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState {
        game_detail,
        selected_game_id,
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
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let text = |value: String| {
            let value = value.trim().to_owned();
            (!value.is_empty()).then_some(value)
        };
        let number = |value: String| value.trim().parse::<i32>().ok();
        let tags = api::GameTags {
            event: text(tag_event.get_untracked()),
            site: text(tag_site.get_untracked()),
            date: text(tag_date.get_untracked()),
            round: text(tag_round.get_untracked()),
            white: text(tag_white.get_untracked()),
            black: text(tag_black.get_untracked()),
            result: text(tag_result.get_untracked()),
            white_elo: number(tag_white_elo.get_untracked()),
            black_elo: number(tag_black_elo.get_untracked()),
            time_control: text(tag_time_control.get_untracked()),
        };
        spawn_detached(async move {
            match api::save_tags(id, &tags).await {
                Ok(d) => {
                    status.set(i18n::t(&language.get(), "status.m28").into());
                    if selected_game_id.get_untracked() == Some(id) {
                        game_detail.set(Some(d));
                        show_tags.set(false);
                    }
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn delete_current(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState {
        game_detail,
        selected_game_id,
        selected_pgn,
        ..
    } = s.analysis;
    let ShellState { status, tab, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |_: leptos::ev::MouseEvent| {
        let Some(id) = selected_game_id.get() else {
            return;
        };
        let confirmed = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(i18n::t(&language.get(), "db.delete_game"))
                    .ok()
            })
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        spawn_detached(async move {
            match api::delete_game(id).await {
                Ok(()) => {
                    status.set(i18n::t(&language.get(), "status.m10").into());
                    if selected_game_id.get_untracked() == Some(id) {
                        game_detail.set(None);
                        selected_pgn.set(String::new());
                        selected_game_id.set(None);
                        tab.set(Tab::Database);
                    }
                    reload();
                }
                Err(e) => status.set(e),
            }
        });
    }
}

pub(crate) fn link_account(s: AppState) -> impl Fn(&'static str) + Copy + 'static {
    let AccountsState {
        account_busy,
        account_msg,
        accounts,
        chesscom_user_input,
        lichess_token_input,
        lichess_user_input,
        ..
    } = s.accounts;
    let SettingsState { language, .. } = s.settings;
    move |provider: &'static str| {
        let (username, token) = match provider {
            "lichess" => (
                lichess_user_input.get_untracked(),
                Some(lichess_token_input.get_untracked()),
            ),
            _ => (chesscom_user_input.get_untracked(), None),
        };
        if username.trim().is_empty() {
            account_msg.set(i18n::t(&language.get(), "account.enter_user").into());
            return;
        }
        account_busy.set(true);
        account_msg.set(i18n::tf(
            &language.get(),
            "status.d19",
            &[("provider", provider.to_string())],
        ));
        spawn_detached(async move {
            match api::link_account(provider, username.trim(), token.as_deref()).await {
                Ok(list) => {
                    accounts.set(list);
                    account_msg.set(i18n::tf(
                        &language.get(),
                        "status.d20",
                        &[("provider", provider.to_string())],
                    ));
                    lichess_user_input.set(String::new());
                    lichess_token_input.set(String::new());
                    chesscom_user_input.set(String::new());
                }
                Err(error) => account_msg.set(error),
            }
            account_busy.set(false);
        });
    }
}

pub(crate) fn unlink_account(s: AppState) -> impl Fn(&'static str) + Copy + 'static {
    let AccountsState {
        account_busy,
        account_msg,
        accounts,
        ..
    } = s.accounts;
    let SettingsState { language, .. } = s.settings;
    move |provider: &'static str| {
        account_busy.set(true);
        spawn_detached(async move {
            match api::unlink_account(provider).await {
                Ok(list) => {
                    accounts.set(list);
                    account_msg.set(i18n::tf(
                        &language.get(),
                        "status.d21",
                        &[("provider", provider.to_string())],
                    ));
                }
                Err(error) => account_msg.set(error),
            }
            account_busy.set(false);
        });
    }
}

pub(crate) fn import_account(s: AppState) -> impl Fn(&'static str) + Copy + 'static {
    let AccountsState {
        account_busy,
        account_import_max,
        account_msg,
        ..
    } = s.accounts;
    let SettingsState { language, .. } = s.settings;
    let reload = crate::handlers::reload(s);
    move |provider: &'static str| {
        let max = account_import_max.get_untracked().clamp(1, 500);
        account_busy.set(true);
        account_msg.set(i18n::tf(
            &language.get(),
            "status.d22",
            &[("provider", provider.to_string())],
        ));
        spawn_detached(async move {
            match api::import_account(provider, max).await {
                Ok(count) => {
                    account_msg.set(i18n::tf(
                        &language.get(),
                        "status.d10",
                        &[("n", count.to_string()), ("source", provider.to_string())],
                    ));
                    reload();
                }
                Err(error) => account_msg.set(error),
            }
            account_busy.set(false);
        });
    }
}

pub(crate) fn export_report(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState {
        report,
        selected_title,
        ..
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    move |_: leptos::ev::MouseEvent| {
        let Some(report) = report.get_untracked() else {
            status.set(i18n::t(&language.get(), "status.m05").into());
            return;
        };
        let title = selected_title.get_untracked();
        let mut text = format!(
            "# {title}

"
        );
        if let (Some(white), Some(black)) = (report.white_accuracy, report.black_accuracy) {
            text.push_str(&format!(
                "Accuracy: White {:.1}% · Black {:.1}%

",
                white, black
            ));
        }
        text.push_str("| Ply | Move | Label | Accuracy |\n|---|---|---|---|\n");
        for m in &report.moves {
            text.push_str(&format!(
                "| {} | {} | {} | {:.0}% |\n",
                m.ply, m.san, m.lichess, m.accuracy
            ));
        }
        let name: String = title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        download(&format!("{name}-report.md"), &text);
        status.set(i18n::t(&language.get(), "status.m22").into());
    }
}

pub(crate) fn annotate_game(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AnalysisState {
        annotating,
        annotations,
        report,
        selected_game_id,
        ..
    } = s.analysis;
    let ShellState { status, .. } = s.shell;
    let SettingsState { language, .. } = s.settings;
    move |_: leptos::ev::MouseEvent| {
        let Some(game_id) = selected_game_id.get_untracked() else {
            status.set(i18n::t(&language.get(), "status.m16").into());
            return;
        };
        let Some(report) = report.get_untracked() else {
            status.set(i18n::t(&language.get(), "status.m05").into());
            return;
        };
        annotating.set(true);
        status.set(i18n::t(&language.get(), "status.m32").into());
        spawn_detached(async move {
            let mut written = 0usize;
            let mut failed = None;
            for m in &report.moves {
                let Some(nag) = crate::review::nag(m.lichess) else {
                    continue;
                };
                let comment = format!("{} · {:.0}% accuracy", m.lichess, m.accuracy);
                match api::add_annotation(
                    game_id,
                    m.ply as i64,
                    Some(m.ply.to_string()),
                    Some(comment),
                    Some(nag),
                    None,
                )
                .await
                {
                    Ok(()) => written += 1,
                    Err(error) => {
                        failed.get_or_insert(error);
                    }
                }
            }
            if let Ok(list) = api::annotations(game_id).await
                && selected_game_id.get_untracked() == Some(game_id)
            {
                annotations.set(list);
            }
            let done = i18n::tf(
                &language.get_untracked(),
                "status.d15",
                &[("written", written.to_string())],
            );
            status.set(match failed {
                Some(error) => format!("{done} ({error})"),
                None => done,
            });
            annotating.set(false);
        });
    }
}
