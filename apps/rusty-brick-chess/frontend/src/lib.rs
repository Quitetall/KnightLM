//! RustyBrickChess frontend — a Leptos, En-Croissant-shaped app.

// A panic anywhere stops the whole app until a reload.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo
    )
)]

mod ai_api;
mod api;
mod board;
mod handlers;
mod i18n;
mod markdown;
mod sound;
mod views;

use crate::latest::spawn_detached;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

mod colors;
mod focus;
mod latest;
mod look;
mod model;
mod review;
#[cfg(test)]
mod source_rules;
mod store;
use crate::views::AccountsState;
use crate::views::AnalysisState;
use crate::views::ClockState;
use crate::views::LibraryState;
use crate::views::PuzzlesState;
use crate::views::SettingsState;
use crate::views::ShellState;
use model::*;
use views::AppState;

#[component]
pub fn App() -> impl IntoView {
    let state = AppState::new();
    state.assistant.watch_approvals();
    provide_context(board::BoardLook {
        theme: state.settings.settings_theme.into(),
        pieces: state.settings.settings_pieces.into(),
        light: state.settings.settings_light.into(),
        dark: state.settings.settings_dark.into(),
        coords: state.settings.settings_coords.into(),
        lang: state.settings.language.into(),
        keybinds: state.settings.keybinds.into(),
    });
    let AnalysisState {
        analysis_position,
        selected_pgn,
        game_detail,
        tree_current,
        ann_ply,
        shapes,
        cloud,
        tag_event,
        tag_site,
        tag_date,
        tag_round,
        tag_white,
        tag_black,
        tag_result,
        tag_white_elo,
        tag_black_elo,
        tag_time_control,
        tb_result,
        tb_status,
        variant_only,
        board_variant,
        engine_results,
        fen,
        analysis,
        selected_game_id,
        selected_moves,
        selected_title,
        tree_ply,
        goto_sig,
        annotations,
        ann_text,
        ann_nag,
        lines,
        ..
    } = state.analysis;
    let ShellState {
        tab,
        workspaces,
        active_ws,
        ws_seq,
        session_restored,
        status,
        reset_notice,
        session_save,
        ..
    } = state.shell;
    let ClockState {
        clock,
        clock_inc,
        clock_epoch,
        clock_game,
        clock_active,
        clock_base_input,
        clock_inc_input,
        record_moves,
        ..
    } = state.clock;
    let PuzzlesState { puzzle_themes, .. } = state.puzzles;
    let AccountsState { accounts, .. } = state.accounts;
    let LibraryState {
        home_recent,
        home_refresh,
        ..
    } = state.library;
    let SettingsState {
        language,
        custom_sets,
        sound_enabled,
        sound_theme,
        sound_volume,
        vision,
        settings_engine,
        ..
    } = state.settings;

    let reload = handlers::reload(state);
    // The startup load; every filter control reloads by itself.
    reload();

    Effect::new(move |_| {
        spawn_detached(async move {
            let loaded = api::with_retries(api::get_settings).await;
            if let Err(error) = &loaded {
                let lang = language.get_untracked();
                status.set(format!(
                    "{} ({error})",
                    i18n::t(&lang, "status.settings_unloaded")
                ));
            }
            if let Ok(saved) = loaded {
                state.settings.load(saved);
            }
        });
    });

    Effect::new(move |_| {
        spawn_detached(async move {
            if let Ok(status) = api::vision_status().await {
                vision.set(Some(status));
            }
        });
    });

    Effect::new(move |_| look::apply(&state.settings.ui_look.get()));
    // Screen readers pronounce the page in its language, and a crash notice,
    // which can no longer read signals, words itself from it.
    Effect::new(move |_| {
        let lang = language.get();
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("lang", &lang);
        }
    });
    colors::apply_saved();
    // Text mode's signal lives as long as the app: create it here, under the root.
    let _ = views::text_mode::on();

    Effect::new(move |_| {
        sound::configure(sound_enabled.get(), &sound_theme.get(), sound_volume.get());
    });

    Effect::new(move |_| {
        spawn_detached(async move {
            if let Ok(t) = api::puzzle_themes().await {
                puzzle_themes.set(t);
            }
            if let Ok(list) = api::piece_sets().await {
                custom_sets.set(list);
            }
        });
    });

    // Home, the New tab page and Review's game chooser list the recent games.
    Effect::new(move |_| {
        let request = home_refresh.get();
        if matches!(tab.get(), Tab::Home | Tab::Blank | Tab::Review) {
            spawn_detached(async move {
                if let Ok((list, _)) = api::list_games(&api::Filters::default(), 0).await
                    && home_refresh.get_untracked() == request
                {
                    home_recent.set(list.into_iter().take(6).collect());
                }
                if let Ok(list) = api::accounts().await {
                    accounts.set(list);
                }
            });
        }
    });

    let select_board = handlers::select_board(state);
    let activate_workspace = handlers::activate_workspace(state);
    let switch_tab = handlers::switch_tab(state);
    let reopen_workspace = handlers::reopen_workspace(state);

    // A move on a stored board is written to it. The handler decides whether
    // the line on screen is a board's and has moved on from it. The position
    // is followed too, as the board reports it: a position loaded on the board
    // changes where the line starts.
    let save_board_line = handlers::save_board_line(state);
    let position = state.analysis.fen;
    Effect::new(move |seen: Option<String>| {
        selected_moves.track();
        let now = position.get();
        save_board_line(seen.as_ref() != Some(&now));
        now
    });
    // The assistant or an approval wrote a board: every tab's list is read
    // again, and a board on screen that moved on is drawn again.
    let reload_boards = handlers::reload_boards(state);
    let boards_changed = state.assistant.boards_changed;
    Effect::new(move |first: Option<()>| {
        boards_changed.track();
        if first.is_none() {
            return;
        }
        let bound: Vec<(u32, String)> = workspaces.with_untracked(|list| {
            list.iter()
                .filter_map(|ws| Some((ws.key, ws.server_id.clone()?)))
                .collect()
        });
        for (key, server) in bound {
            reload_boards(key, server);
        }
    });
    let pending_approvals = state.assistant.pending_approvals;
    let closed_workspaces = state.shell.closed_workspaces;

    // Tell a person, once, that the v4 reset moved their old tabs aside.
    Effect::new(move |_| {
        spawn_detached(async move {
            const SEEN: &str = "rbc.resetNotice.seen";
            if store::get(SEEN).is_some() {
                return;
            }
            if let Ok((reset, legacy)) = api::session_notice().await {
                if reset {
                    // Holds the count; the banner words it in the current language.
                    reset_notice.set(Some(legacy));
                }
                store::set(SEEN, "1");
            }
        });
    });

    // Persist the workspace session (tabs, active tab, current ply) and restore
    // it on the next load, so reopening the app returns to the same boards.
    let client = client_id();
    let client_for_restore = client.clone();
    let resume_on_load = web_sys::window()
        .and_then(|window| window.performance())
        .and_then(|performance| {
            performance
                .get_entries_by_type("navigation")
                .get(0)
                .dyn_into::<web_sys::PerformanceNavigationTiming>()
                .ok()
        })
        .is_some_and(|navigation| navigation.type_() == web_sys::NavigationType::Reload);
    // A step only marks the session due: it is built, serialised and written
    // once the steps pause, or at once when the page is hidden or left.
    let session_due = StoredValue::new(false);
    let session_now = move || {
        let mut list = workspaces.get_untracked();
        let active = active_ws.get_untracked();
        if let Some(ws) = list.iter_mut().find(|w| w.key == active) {
            ws.ply = tree_ply.get_untracked();
            let pgn = selected_pgn.get_untracked();
            if !pgn.is_empty() {
                ws.pgn = pgn;
            }
        }
        let session = Session {
            workspaces: list,
            active,
            seq: ws_seq.get_untracked(),
            tab: tab_name(tab.get_untracked()).to_owned(),
        };
        serde_json::to_string(&session).unwrap_or_default()
    };
    Effect::new(move |_| {
        if !session_restored.get() {
            return;
        }
        workspaces.track();
        active_ws.track();
        tab.track();
        tree_ply.track();
        selected_pgn.track();
        ws_seq.track();
        session_due.set_value(true);
        let client = client.clone();
        let write = session_save.ticket();
        spawn_detached(async move {
            TimeoutFuture::new(350).await;
            if !write.current() {
                return;
            }
            session_due.set_value(false);
            let raw = session_now();
            write_session(&raw);
            // Kept in this browser either way; say when the server copy
            // (what another window or the desktop app opens) is behind.
            if let Err(error) = api::save_session(&client, &raw).await {
                status.set(format!(
                    "{} ({error})",
                    i18n::t(&language.get_untracked(), "status.session_save_failed")
                ));
            }
        });
    });
    {
        let flush = Closure::<dyn FnMut()>::new(move || {
            if session_due.get_value() {
                write_session(&session_now());
            }
        });
        if let Some(window) = web_sys::window() {
            let _ =
                window.add_event_listener_with_callback("pagehide", flush.as_ref().unchecked_ref());
            if let Some(document) = window.document() {
                let _ = document.add_event_listener_with_callback(
                    "visibilitychange",
                    flush.as_ref().unchecked_ref(),
                );
            }
        }
        flush.forget();
    }

    let apply_session = move |session: Session| {
        if session.workspaces.is_empty() {
            if resume_on_load && let Some(t) = tab_from_name(&session.tab) {
                tab.set(t);
            }
            return;
        }
        let seq = session.seq.max(
            session
                .workspaces
                .iter()
                .map(|w| w.key + 1)
                .max()
                .unwrap_or(1),
        );
        ws_seq.set(seq);
        workspaces.set(session.workspaces.clone());
        let active = session
            .workspaces
            .iter()
            .find(|w| w.key == session.active)
            .map(|w| w.key)
            .unwrap_or_else(|| session.workspaces[0].key);
        let restored_tab = tab_from_name(&session.tab);
        if restored_tab == Some(Tab::Analysis) {
            activate_workspace(active);
        } else {
            if let Some(kind) = restored_tab.and_then(WorkspaceKind::of_page) {
                if let Some(key) = session
                    .workspaces
                    .iter()
                    .find(|w| w.kind == kind)
                    .map(|w| w.key)
                {
                    active_ws.set(key);
                } else {
                    active_ws.set(active);
                }
            } else {
                active_ws.set(active);
            }
            if let Some(ws) = session.workspaces.iter().find(|w| w.key == active) {
                selected_pgn.set(ws.shown_pgn());
                selected_title.set(ws.title.clone());
                selected_game_id.set(ws.game_id());
                selected_moves.set(ws.moves.clone());
                board_variant.set(ws.variant.clone());
                variant_only.set(ws.preview_only);
                tree_ply.set(ws.ply);
                goto_sig.set(Some(ws.ply));
            }
            if let Some(t) = restored_tab {
                tab.set(t);
            }
        }
        if !resume_on_load {
            tab.set(Tab::Home);
        }
    };

    Effect::new(move |_| {
        let client = client_for_restore.clone();
        spawn_detached(async move {
            // Game ids are rows of one database file: a saved tab's game is
            // settled against the file open now before any tab is shown.
            let open = api::with_retries(api::databases)
                .await
                .ok()
                .and_then(|list| open_database(&list));
            let saved = match read_session() {
                Some(session) => Ok(Some(session)),
                None => match api::with_retries(|| api::load_session(&client)).await {
                    Ok(Some(raw)) => serde_json::from_str::<Session>(&raw)
                        .map(Some)
                        .map_err(|error| error.to_string()),
                    Ok(None) => Ok(None),
                    Err(error) => Err(error),
                },
            };
            match saved {
                Ok(session) => {
                    if let Some(mut session) = session {
                        if let Some(open) = &open {
                            session.settle_games(open);
                        }
                        apply_session(session);
                    }
                    session_restored.set(true);
                }
                // Saving stays off: the saved boards are kept, not overwritten
                // by this visit's empty ones.
                Err(error) => status.set(format!(
                    "{} ({error})",
                    i18n::t(&language.get_untracked(), "status.session_unloaded")
                )),
            }
        });
    });

    // The desktop shell (Tauri) dispatches this after a native File > Open…
    {
        let on_import = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            let message = event
                .dyn_ref::<web_sys::CustomEvent>()
                .and_then(|custom| custom.detail().as_string())
                .unwrap_or_default();
            reload();
            if !message.is_empty() {
                status.set(message);
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback(
                "rbc-imported",
                on_import.as_ref().unchecked_ref(),
            );
        }
        on_import.forget();
        // ...and this after choosing an engine in its menu, which the server
        // already saved: the form shows it, the next save keeps it, and a save
        // with the field cleared unsets it.
        let on_engine = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            let path = event
                .dyn_ref::<web_sys::CustomEvent>()
                .and_then(|custom| custom.detail().as_string())
                .unwrap_or_default();
            if !path.is_empty() {
                settings_engine.set(path);
                api::note_engine_held();
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback(
                "rbc-engine-chosen",
                on_engine.as_ref().unchecked_ref(),
            );
        }
        on_engine.forget();
    }

    let read_file = handlers::read_file(state);

    // Drop a PGN anywhere on the window to import it.
    {
        let prevent =
            Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |event: web_sys::DragEvent| {
                event.prevent_default()
            });
        let on_drop =
            Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |event: web_sys::DragEvent| {
                event.prevent_default();
                let Some(data) = event.data_transfer() else {
                    return;
                };
                let Some(files) = data.files() else {
                    return;
                };
                for index in 0..files.length() {
                    if let Some(file) = files.get(index) {
                        read_file(file);
                    }
                }
            });
        if let Some(window) = web_sys::window() {
            let _ = window
                .add_event_listener_with_callback("dragover", prevent.as_ref().unchecked_ref());
            let _ =
                window.add_event_listener_with_callback("drop", on_drop.as_ref().unchecked_ref());
        }
        prevent.forget();
        on_drop.forget();
    }

    // The displayed score and lines belong to the position used in the request.
    Effect::new(move |_| {
        analysis_position.track();
        analysis.set(None);
        lines.set(Vec::new());
        engine_results.set(Vec::new());
        cloud.set(None);
        tb_result.set(None);
        tb_status.set(String::new());
    });

    Effect::new(move |_| {
        let detail = game_detail.get();
        if let Some(d) = detail {
            selected_title.set(crate::model::game_title(
                &d.white,
                &d.black,
                &d.result,
                d.variant.as_deref(),
            ));
            tag_event.set(d.event.unwrap_or_default());
            tag_site.set(d.site.unwrap_or_default());
            tag_date.set(d.date.unwrap_or_default());
            tag_round.set(d.round.unwrap_or_default());
            tag_white.set(d.white.clone());
            tag_black.set(d.black.clone());
            tag_result.set(d.result.clone());
            tag_white_elo.set(d.white_elo.map(|v| v.to_string()).unwrap_or_default());
            tag_black_elo.set(d.black_elo.map(|v| v.to_string()).unwrap_or_default());
            let tc = d.time_control.clone().unwrap_or_default();
            tag_time_control.set(tc.clone());
            if clock_game.get_untracked() != Some(d.id) {
                clock_game.set(Some(d.id));
                if let Some((base, inc)) = parse_time_control(&tc) {
                    clock.set(Some((base, base)));
                    clock_inc.set(inc);
                    clock_base_input.set(base.max(0) as u32);
                    clock_inc_input.set(inc.max(0) as u32);
                    clock_active.set(false);
                    record_moves.set(true);
                } else {
                    clock.set(None);
                    clock_inc.set(0);
                    record_moves.set(false);
                }
            }
        }
    });

    // Keep the annotation editor and the drawing layer in sync with the node.
    Effect::new(move |_| {
        let path = tree_current.get();
        let ply = ann_ply.get();
        let anns = annotations.get();
        let found = find_annotation(&anns, &path, ply).cloned();
        ann_text.set(
            found
                .as_ref()
                .and_then(|a| a.comment.clone())
                .unwrap_or_default(),
        );
        ann_nag.set(found.as_ref().and_then(|a| a.nag).unwrap_or(0));
        shapes.set(annotation_shapes(found.as_ref()));
    });

    Effect::new(move |_| {
        let on = clock_active.get();
        let epoch = clock_epoch.get();
        if !on || clock.get_untracked().is_none() {
            return;
        }
        spawn_detached(async move {
            loop {
                TimeoutFuture::new(1000).await;
                if clock_epoch.get_untracked() != epoch || !clock_active.get_untracked() {
                    break;
                }
                let black = !white_to_move(&fen.get_untracked());
                let mut flagged = false;
                clock.update(|c| {
                    if let Some((white, black_clock)) = c {
                        if black {
                            *black_clock = (*black_clock - 1).max(0);
                            flagged = *black_clock == 0;
                        } else {
                            *white = (*white - 1).max(0);
                            flagged = *white == 0;
                        }
                    }
                });
                if flagged {
                    status.set(if black {
                        i18n::t(&language.get(), "clock.black_flag").to_owned()
                    } else {
                        i18n::t(&language.get(), "clock.white_flag").to_owned()
                    });
                    clock_active.set(false);
                    break;
                }
            }
        });
    });

    global_keys(state);

    let home_view = move || views::home::home(state);

    let database_view = move || views::database::database(state);

    let analysis_view = move || views::analysis::analysis(state);

    let assistant_view = move || views::assistant::assistant(state);
    let play_view = move || views::play::play(state);

    let practice_view = move || views::practice::practice(state);
    let study_view = move || views::study::study(state);
    let compare_view = move || {
        view! { <views::compare::CompareView ctx=state /> }
    };

    let opening_view = move || views::opening::opening(state);

    let puzzle_view = move || views::puzzle::puzzle(state);

    let settings_view = move || views::settings::settings(state);

    view! {
        <a class="skip-link" href="#app-main">{move || i18n::t(&language.get(), "a11y.skip")}</a>
        {move || (views::text_mode::on().get() && tab.get() == Tab::Analysis).then(|| view! {
            <a class="skip-link" href="#text-move">{move || i18n::t(&language.get(), "text.skip")}</a>
        })}
        <div class="app">
            <aside class="sidebar">
                <div class="brand">
                    <span class="brand-mark" aria-hidden="true" inner_html=BRAND_MARK></span>
                    <span>"RustyBrickChess"</span>
                </div>
                <nav aria-label=move || i18n::t(&language.get(), "nav.sections")>
                    {[Tab::Home, Tab::Play, Tab::Train, Tab::Workbench, Tab::Settings]
                        .into_iter()
                        .map(|destination| {
                            view! {
                                <button
                                    class=move || if tab.get().destination() == destination { "nav active" } else { "nav" }
                                    aria-current=move || (tab.get().destination() == destination).then_some("page")
                                    data-destination=tab_name(destination)
                                    on:click=move |_| switch_tab(destination)
                                >
                                    {views::icons::icon(match destination {
                                        Tab::Home => "home",
                                        Tab::Play => "play",
                                        Tab::Train => "train",
                                        Tab::Workbench => "workbench",
                                        _ => "settings",
                                    })}
                                    <span>{move || i18n::t(&language.get(), destination.label())}</span>
                                </button>
                                // The open hub lists its pages under it, as in the mockup.
                                {move || (tab.get().destination() == destination && !hub_pages(destination).is_empty()).then(|| view! {
                                    <ul class="subnav">
                                        {hub_pages(destination).iter().map(|&page| view! {
                                            <li>
                                                <button
                                                    class=move || if tab.get() == page { "subnav-item active" } else { "subnav-item" }
                                                    aria-current=move || (tab.get() == page).then_some("page")
                                                    data-subnav=tab_name(page)
                                                    on:click=move |_| switch_tab(page)
                                                >
                                                    {move || i18n::t(&language.get(), page.label())}
                                                </button>
                                            </li>
                                        }).collect_view()}
                                    </ul>
                                })}
                            }
                        })
                        .collect_view()}
                </nav>
                // The board tree: every workspace and the boards it holds, so a
                // board can be reached without first switching to its tab.
                <details class="side-boards">
                    <summary class="side-boards-title">
                        {move || i18n::t(&language.get(), "boards.label")}
                    </summary>
                    <ul class="board-tree">
                        {move || {
                            let list = workspaces.get();
                            let current_ws = active_ws.get();
                            list.into_iter().map(|ws| {
                                let ws_key = ws.key;
                                let ws_active = ws_key == current_ws;
                                let title = ws.title.clone();
                                let boards = ws.boards.clone();
                                let active_index = ws.active_board;
                                let on_board = ws.board_line;
                                view! {
                                    <li class=if ws_active { "tree-ws active" } else { "tree-ws" }>
                                        <button
                                            class="tree-ws-name"
                                            on:click=move |_| if ws_key != active_ws.get_untracked() {
                                                activate_workspace(ws_key);
                                            }
                                        >
                                            {title}
                                        </button>
                                        <ul class="tree-boards">
                                            {boards.into_iter().enumerate().map(|(index, board)| {
                                                let label = format!("{}  r{}", board.title, board.revision);
                                                let is_active = ws_active && on_board && index == active_index;
                                                let select = select_board;
                                                let id = board.id.clone();
                                                view! {
                                                    <li>
                                                        <button
                                                            class=if is_active { "tree-board active" } else { "tree-board" }
                                                            on:click=move |_| {
                                                                // Through the tab switch, so the old tab's line is saved first.
                                                                if ws_key != active_ws.get_untracked() {
                                                                    activate_workspace(ws_key);
                                                                }
                                                                select(id.clone());
                                                            }
                                                        >
                                                            {label}
                                                        </button>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ul>
                                    </li>
                                }
                            }).collect_view()
                        }}
                    </ul>
                    // Closed tabs whose workspaces hold boards: read when opened.
                    <details
                        class="closed-workspaces"
                        on:toggle=move |ev| {
                            let open = event_target::<web_sys::HtmlDetailsElement>(&ev).open();
                            if open {
                                spawn_detached(async move {
                                    match api::archived_workspaces().await {
                                        Ok(list) => closed_workspaces.set(list),
                                        Err(error) => status.set(error),
                                    }
                                });
                            }
                        }
                    >
                        <summary>{move || i18n::t(&language.get(), "ws.closed")}</summary>
                        <ul>
                            {move || {
                                let list = closed_workspaces.get();
                                if list.is_empty() {
                                    return view! {
                                        <li class="muted">{move || i18n::t(&language.get(), "ws.closed_none")}</li>
                                    }.into_any();
                                }
                                list.into_iter().map(|closed| {
                                    let title = closed.title.clone();
                                    let label = closed.title.clone();
                                    view! {
                                        <li class="closed-ws">
                                            <span>{title}</span>
                                            <button
                                                class="ws-reopen"
                                                aria-label=move || i18n::tf(&language.get(), "ws.reopen_named", &[("title", label.clone())])
                                                on:click=move |_| reopen_workspace(closed.clone())
                                            >
                                                {move || i18n::t(&language.get(), "ws.reopen")}
                                            </button>
                                        </li>
                                    }
                                }).collect_view().into_any()
                            }}
                        </ul>
                    </details>
                </details>
                <button
                    class="cmd-hint"
                    aria-label=move || i18n::t(&language.get(), "cmd.label")
                    on:click=move |_| state.shell.palette_open.set(true)
                >
                    {views::icons::icon("search")}
                    <span>{move || i18n::t(&language.get(), "cmd.hint")}</span>
                    <kbd>"/"</kbd>
                </button>
                <div class="side-foot">"AGPL-3.0 · BrickChess"</div>
            </aside>
            <main class="main" id="app-main" tabindex="-1" data-view=move || tab_name(tab.get())>
                <header class="topbar">
                    <span class="status" aria-live="polite">{move || status.get()}</span>
                    // Writes waiting for a person, from the Assistant or an MCP client.
                    {move || {
                        let count = pending_approvals.with(Vec::len);
                        (count > 0).then(|| view! {
                            <button
                                class="approvals-badge"
                                on:click=move |_| switch_tab(Tab::Assistant)
                            >
                                {move || i18n::tn(&language.get(), count, "shell.approvals_waiting_1", "shell.approvals_waiting", &[])}
                            </button>
                        })
                    }}
                </header>
                {move || {
                    reset_notice.get().map(|count| {
                        let lang = language.get();
                        let body = i18n::tn(&lang, count, "notice.upgraded_body_1", "notice.upgraded_body", &[]);
                        view! {
                            <div class="session-notice app-notice" role="status">
                                <span class="app-notice-icon" aria-hidden="true">
                                    {views::icons::icon("info")}
                                </span>
                                <p class="app-notice-text">
                                    <strong>{i18n::t(&lang, "notice.upgraded")}</strong>
                                    " "
                                    <span>{body}</span>
                                </p>
                                <button
                                    class="app-notice-close"
                                    aria-label=i18n::t(&lang, "common.dismiss")
                                    title=i18n::t(&lang, "common.dismiss")
                                    on:click=move |_| reset_notice.set(None)
                                >
                                    {views::icons::icon("close")}
                                </button>
                            </div>
                        }
                    })
                }}
                {views::workspaces::workspaces_bar(state)}
                // Stored boards belong to the analysis workspace, so the strip
                // appears where a board is on screen: Analysis, and the
                // Assistant, which writes to them.
                {move || {
                    if matches!(tab.get(), Tab::Analysis | Tab::Assistant) {
                        views::boards::boards_bar(state).into_any()
                    } else {
                        ().into_any()
                    }
                }}
                {move || match tab.get() {
                    Tab::Home => home_view().into_any(),
                    Tab::Train => views::home::hub(
                        state, Tab::Train, &[Tab::Puzzles, Tab::Openings, Tab::Study, Tab::Practice],
                    ).into_any(),
                    Tab::Workbench => views::home::hub(
                        state, Tab::Workbench, &[Tab::Review, Tab::Analysis, Tab::Database, Tab::Engines, Tab::Tournaments, Tab::Assistant, Tab::Compare, Tab::Stats],
                    ).into_any(),
                    Tab::Engines => view! {
                        <section class="panel">
                            <div class="panel-head">
                                <h2>{move || i18n::t(&language.get(), "settings.engines")}</h2>
                            </div>
                            <div class="settings-form">{views::settings::engine_card(state)}</div>
                        </section>
                    }.into_any(),
                    Tab::Tournaments => views::tournaments::tournaments(state).into_any(),
                    Tab::Database => database_view().into_any(),
                    Tab::Analysis => view! {
                        {move || views::text_mode::on().get().then(|| views::text_mode::panel(state))}
                        {analysis_view()}
                    }.into_any(),
                    Tab::Review => views::review::review(state).into_any(),
                    Tab::Assistant => assistant_view().into_any(),
                    Tab::Play => play_view().into_any(),
                    Tab::Study => study_view().into_any(),
                    Tab::Compare => compare_view().into_any(),
                    Tab::Practice => practice_view().into_any(),
                    Tab::Openings => opening_view().into_any(),
                    Tab::Puzzles => puzzle_view().into_any(),
                    Tab::Stats => views::stats::stats_view(state).into_any(),
                    Tab::Settings => settings_view().into_any(),
                    Tab::Blank => views::newtab::new_tab(state).into_any(),
                }}
            </main>
        </div>
        {views::command::command_bar(state)}
        {views::command::shortcut_sheet(state)}
    }
}

/// The rail's mark: a rook on a brick.
const BRAND_MARK: &str = r#"<svg viewBox="0 0 32 32" width="26" height="26"><rect x="2" y="2" width="28" height="28" rx="6" fill="currentColor" opacity=".16"/><path d="M10 25h12v-3h-2l-1-8 2-1V8h-2.5v2h-2V8h-1v2h-2V8H11v5l2 1-1 8h-2z" fill="currentColor"/></svg>"#;

/// The keys that work everywhere: the command bar, the shortcut sheet and the
/// workspace tabs. Ctrl is the desktop app's key; a browser keeps Ctrl+T/W/1-9
/// for itself, so Alt does the same there.
fn global_keys(state: AppState) {
    let new_blank_tab = handlers::new_blank_tab(state);
    let request_close = handlers::request_close(state);
    let cycle = handlers::cycle_workspace(state);
    let position = handlers::activate_position(state);
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.default_prevented() {
            return;
        }
        let key = ev.key();
        let ctrl = ev.ctrl_key() || ev.meta_key();
        let alt = ev.alt_key();
        let typing = focus::typing(&ev);
        if state.shell.palette_open.get_untracked() || state.shell.keys_open.get_untracked() {
            if key == "Escape" {
                ev.prevent_default();
                state.shell.palette_open.set(false);
                state.shell.keys_open.set(false);
            }
            return;
        }
        if key == "Escape" && state.shell.tab_menu.get_untracked().is_some() {
            state.shell.tab_menu.set(None);
            return;
        }
        let plain = !ctrl && !alt;
        if (ctrl && !alt && key.eq_ignore_ascii_case("k")) || (plain && !typing && key == "/") {
            ev.prevent_default();
            state.shell.palette_open.set(true);
            return;
        }
        if plain && !typing && key == "?" {
            ev.prevent_default();
            state.shell.keys_open.set(true);
            return;
        }
        if ctrl && key == "Tab" {
            ev.prevent_default();
            cycle(if ev.shift_key() { -1 } else { 1 });
            return;
        }
        if ctrl != alt {
            match key.to_ascii_lowercase().as_str() {
                "t" => {
                    ev.prevent_default();
                    new_blank_tab();
                }
                "w" => {
                    let active = state.shell.active_ws.get_untracked();
                    if active != 0 {
                        ev.prevent_default();
                        request_close(active);
                    }
                }
                digit if digit.len() == 1 && matches!(digit.as_bytes()[0], b'1'..=b'9') => {
                    ev.prevent_default();
                    position(usize::from(digit.as_bytes()[0] - b'0'));
                }
                _ => {}
            }
        }
    });
    on_cleanup(move || handle.remove());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        crash_notice();
    }));
    mount_to_body(|| view! { <App/> });
}

/// After a panic the app no longer answers clicks: say so, once, on top of
/// the page. Signals cannot be read any more, so the language comes from the
/// page, which the app keeps in step with the setting.
#[cfg(target_arch = "wasm32")]
fn crash_notice() {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if document.get_element_by_id("crash-notice").is_some() {
        return;
    }
    let lang = document
        .document_element()
        .and_then(|root| root.get_attribute("lang"))
        .unwrap_or_default();
    let (Some(body), Ok(notice), Ok(text)) = (
        document.body(),
        document.create_element("div"),
        document.create_element("p"),
    ) else {
        return;
    };
    notice.set_id("crash-notice");
    notice.set_class_name("app-notice crash-notice");
    let _ = notice.set_attribute("role", "alert");
    text.set_class_name("app-notice-text");
    text.set_text_content(Some(i18n::t(&lang, "notice.crashed")));
    let _ = notice.append_child(&text);
    let _ = body.append_child(&notice);
}

/// The pages a hub lists under it in the sidebar while it is open.
fn hub_pages(hub: Tab) -> &'static [Tab] {
    match hub {
        Tab::Train => &[Tab::Puzzles, Tab::Study, Tab::Openings, Tab::Practice],
        Tab::Workbench => &[Tab::Review, Tab::Analysis, Tab::Database],
        _ => &[],
    }
}
