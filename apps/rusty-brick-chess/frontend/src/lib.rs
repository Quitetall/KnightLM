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

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use board::Keybinds;

mod colors;
mod focus;
mod latest;
mod look;
mod model;
mod review;
#[cfg(test)]
mod source_rules;
mod store;
use model::*;
use views::AppState;

#[component]
pub fn App() -> impl IntoView {
    let state = AppState::new();
    provide_context(board::BoardLook {
        theme: state.settings_theme.into(),
        pieces: state.settings_pieces.into(),
        light: state.settings_light.into(),
        dark: state.settings_dark.into(),
        coords: state.settings_coords.into(),
        lang: state.language.into(),
    });
    let AppState {
        tab,
        workspaces,
        active_ws,
        ws_seq,
        session_restored,
        profile_name,
        profile_player,
        profile,
        keybinds,
        home_recent,
        accounts,
        status,
        selected_pgn,
        game_detail,
        tree_current,
        ann_ply,
        shapes,
        settings_theme,
        settings_pieces,
        settings_light,
        settings_dark,
        settings_coords,
        language,
        custom_sets,
        cloud,
        settings_threads,
        settings_hash,
        settings_syzygy,
        settings_variant_engine,
        animate_last_move,
        sound_enabled,
        sound_theme,
        sound_volume,
        piece_animation_ms,
        puzzle_themes,
        engines,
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
        clock,
        clock_inc,
        clock_epoch,
        clock_game,
        clock_active,
        clock_base_input,
        clock_inc_input,
        variant_only,
        board_variant,
        vision,
        record_moves,
        engine_results,
        practice_mode,
        fen,
        analysis,
        selected_game_id,
        puzzle_rating,
        settings_engine,
        settings_model,
        settings_depth,
        selected_moves,
        selected_title,
        tree_ply,
        goto_sig,
        annotations,
        ann_text,
        ann_nag,
        lines,
        home_refresh,
        profile_load,
        reset_notice,
        session_save,
        ..
    } = state;
    let opening_fen = RwSignal::new(START_FEN.to_string());

    let reload = handlers::reload(state);
    // The startup load; every filter control reloads by itself.
    reload();

    let add_collection_clicked = handlers::add_collection_clicked(state);

    let switch_db = handlers::switch_db(state);

    let create_db = handlers::create_db(state);

    let rename_collection = handlers::rename_collection(state);

    let delete_collection = handlers::delete_collection(state);

    let search_position = handlers::search_position(state);

    let add_game_to_collection = handlers::add_game_to_collection(state);

    Effect::new(move |_| {
        spawn_local(async move {
            let loaded = api::with_retries(api::get_settings).await;
            if let Err(error) = &loaded {
                let lang = language.get_untracked();
                status.set(format!(
                    "{} ({error})",
                    i18n::t(&lang, "status.settings_unloaded")
                ));
            }
            if let Ok(s) = loaded {
                settings_engine.set(s.engine_path.unwrap_or_default());
                settings_model.set(s.model_url.unwrap_or_default());
                settings_depth.set(s.depth);
                settings_theme.set(s.theme);
                state.ui_look.set(s.ui_look);
                settings_pieces.set(s.pieces);
                settings_light.set(s.board_light);
                settings_dark.set(s.board_dark);
                settings_coords.set(s.show_coords);
                language.set(s.language);
                settings_threads.set(s.threads);
                settings_hash.set(s.hash_mb);
                settings_syzygy.set(s.syzygy_path.unwrap_or_default());
                settings_variant_engine.set(s.variant_engine_path.unwrap_or_default());
                animate_last_move.set(s.animate_last_move);
                sound_enabled.set(s.sound_enabled);
                sound_theme.set(s.sound_theme);
                sound_volume.set(s.sound_volume);
                piece_animation_ms.set(s.piece_animation_ms);
                puzzle_rating.set(s.puzzle_rating);
                profile_name.set(s.profile_name);
                profile_player.set(s.profile_player.unwrap_or_default());
                if let Ok(binds) = serde_json::from_str::<Keybinds>(&s.keybinds) {
                    keybinds.set(binds);
                }
                engines.set(s.engines);
                state.settings_loaded.set(true);
            }
        });
    });

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(status) = api::vision_status().await {
                vision.set(Some(status));
            }
        });
    });

    Effect::new(move |_| look::apply(&state.ui_look.get()));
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
        spawn_local(async move {
            if let Ok(t) = api::puzzle_themes().await {
                puzzle_themes.set(t);
            }
            if let Ok(list) = api::piece_sets().await {
                custom_sets.set(list);
            }
        });
    });

    Effect::new(move |_| {
        let request = home_refresh.get();
        if matches!(tab.get(), Tab::Home | Tab::Blank) {
            spawn_local(async move {
                if let Ok((list, _)) = api::list_games(&api::Filters::default()).await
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

    // Only Home shows the profile: switching between other tabs asks nothing.
    let on_home = Memo::new(move |_| tab.get() == Tab::Home);
    Effect::new(move |_| {
        let home = on_home.get();
        // Tracked directly: choosing the same player again refreshes the card.
        let player = profile_player.get();
        let ticket = profile_load.ticket();
        profile.set(None);
        if !home || player.trim().is_empty() {
            return;
        }
        spawn_local(async move {
            let result = api::profile(player.trim()).await;
            if ticket.current() {
                profile.set(result.ok());
            }
        });
    });

    let select_board = handlers::select_board(state);

    let new_board = handlers::new_board(state);

    let copy_active_board = handlers::copy_active_board(state);

    let move_active_board = handlers::move_active_board(state);

    let toggle_active_board_lock = handlers::toggle_active_board_lock(state);

    let activate_workspace = handlers::activate_workspace(state);

    let new_workspace = handlers::new_workspace(state);
    let open_study_board = handlers::open_study_board(state);

    let pin_session = handlers::pin_session(state);

    let open_page_tab = handlers::open_page_tab(state);

    let move_workspace = handlers::move_workspace(state);

    let commit_rename = handlers::commit_rename(state);

    let switch_tab = handlers::switch_tab(state);

    // Tell a person, once, that the v4 reset moved their old tabs aside.
    Effect::new(move |_| {
        spawn_local(async move {
            const SEEN: &str = "rbc.resetNotice.seen";
            if store::get(SEEN).is_some() {
                return;
            }
            if let Ok((reset, legacy)) = api::session_notice().await {
                if reset {
                    // Holds the count; the banner words it in the current language.
                    reset_notice.set(legacy.to_string());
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
    Effect::new(move |_| {
        if !session_restored.get() {
            return;
        }
        let mut list = workspaces.get();
        let active = active_ws.get();
        let tab_now = tab.get();
        let ply = tree_ply.get();
        if let Some(ws) = list.iter_mut().find(|w| w.key == active) {
            ws.ply = ply;
            let pgn = selected_pgn.get();
            if !pgn.is_empty() {
                ws.pgn = pgn;
            }
        }
        let session = Session {
            workspaces: list,
            active,
            seq: ws_seq.get(),
            tab: tab_name(tab_now).to_owned(),
        };
        let raw = serde_json::to_string(&session).unwrap_or_default();
        let client = client.clone();
        let write = session_save.ticket();
        write_session(&session);
        spawn_local(async move {
            TimeoutFuture::new(350).await;
            if write.current() {
                // Kept in this browser either way; say when the server copy
                // (what another window or the desktop app opens) is behind.
                if let Err(error) = api::save_session(&client, &raw).await {
                    status.set(format!(
                        "{} ({error})",
                        i18n::t(&language.get_untracked(), "status.session_save_failed")
                    ));
                }
            }
        });
    });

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
                selected_pgn.set(ws.pgn.clone());
                selected_title.set(ws.title.clone());
                selected_game_id.set(ws.game_id);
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
        if let Some(session) = read_session() {
            apply_session(session);
            session_restored.set(true);
            return;
        }
        let client = client_for_restore.clone();
        spawn_local(async move {
            let loaded = api::with_retries(|| api::load_session(&client)).await;
            match loaded {
                Ok(Some(raw)) => match serde_json::from_str::<Session>(&raw) {
                    Ok(session) => {
                        apply_session(session);
                        session_restored.set(true);
                    }
                    Err(error) => status.set(format!(
                        "{} ({error})",
                        i18n::t(&language.get_untracked(), "status.session_unloaded")
                    )),
                },
                Ok(None) => session_restored.set(true),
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

    let open_game_at = handlers::open_game_at(state);
    let open_game = handlers::open_game(state);

    let import = handlers::import(state);

    let read_file = handlers::read_file(state);

    let on_file_pick = handlers::on_file_pick(state);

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

    let import_online = handlers::import_online(state);

    let analysis_position = Memo::new(move |_| {
        let workspace = active_ws.get();
        AnalysisPosition {
            workspace,
            board: workspaces.with(|items| {
                items
                    .iter()
                    .find(|item| item.key == workspace)
                    .and_then(Workspace::active_board_ref)
                    .map(|board| board.id.clone())
            }),
            fen: fen.get(),
            variant: board_variant.get(),
            ply: tree_ply.get(),
            node: tree_current.get(),
        }
    });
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

    let run_analysis = handlers::run_analysis(state, analysis_position);

    let classify = handlers::classify(state);

    let save_tags = handlers::save_tags(state);

    let add_line_to_repertoire = handlers::add_line_to_repertoire(state);

    let apply_moves = handlers::apply_moves(state);

    let delete_tree_from_here = handlers::delete_tree_from_here(state);

    let promote_selected = handlers::promote_selected(state);

    let truncate_moves = handlers::truncate_moves(state);

    let add_game_to_repertoire = handlers::add_game_to_repertoire(state);

    let delete_current = handlers::delete_current(state);

    let fetch_lines = handlers::fetch_lines(state, analysis_position);

    let fetch_engine_lines = handlers::fetch_engine_lines(state, analysis_position);

    let save_annotation = handlers::save_annotation(state);

    Effect::new(move |_| {
        let detail = game_detail.get();
        if let Some(d) = detail {
            selected_title.set(d.title());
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

    let select_node = handlers::select_node(state);

    let tree_nodes = handlers::tree_nodes(state);

    let persist_settings = handlers::persist_settings(state);

    let send_chat = handlers::send_chat(state, analysis_position);

    let console_start = handlers::console_start(state);

    let console_stop = handlers::console_stop(state);

    let console_send = handlers::console_send(state);

    let upload_piece_set = handlers::upload_piece_set(state);

    let set_engine_option = handlers::set_engine_option(state);

    let run_engine_test = handlers::run_engine_test(state);

    let add_engine = handlers::add_engine(state);

    let download_vision = handlers::download_vision(state);

    let scan_image = handlers::scan_image(state);

    let upload_sound = handlers::upload_sound(state);

    let on_board_move = handlers::on_board_move(state);

    let on_engine_play = handlers::on_engine_play(state);

    Effect::new(move |_| {
        let on = clock_active.get();
        let epoch = clock_epoch.get();
        if !on || clock.get_untracked().is_none() {
            return;
        }
        spawn_local(async move {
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

    let toggle_vs_engine = handlers::toggle_vs_engine(state);

    let choose_side = handlers::choose_side(state);

    let open_editor = handlers::open_editor(state);

    let apply_editor = handlers::apply_editor(state);

    let probe_tablebase = handlers::probe_tablebase(state, analysis_position);

    let link_account = handlers::link_account(state);

    let unlink_account = handlers::unlink_account(state);

    let import_account = handlers::import_account(state);

    let fetch_cloud = handlers::fetch_cloud(state, analysis_position);

    let export_report = handlers::export_report(state);

    let annotate_game = handlers::annotate_game(state);

    let start_guess = handlers::start_guess(state);

    let on_practice_move = handlers::on_practice_move(state);

    let start_spar = handlers::start_spar(state);

    let on_spar_move = handlers::on_spar_move(state);

    let on_match_play = handlers::on_match_play(state);

    let start_match = handlers::start_match(state);

    let pause_match = handlers::pause_match(state);

    let reset_match = handlers::reset_match(state);

    // Which board the assistant is working on, shared with the board strip so a
    // target that is not on screen is still visible.
    global_keys(state);

    let app_ctx = views::AppCtx {
        state,
        analysis_position,
        opening_fen,
        activate_workspace: views::app_ctx::view_callback(activate_workspace),
        pin_session: views::app_ctx::view_callback(pin_session),
        select_board: views::app_ctx::view_callback(select_board),
        new_board: views::app_ctx::view_callback(move |_: ()| new_board()),
        copy_active_board: views::app_ctx::view_callback(move |_: ()| copy_active_board()),
        toggle_active_board_lock: views::app_ctx::view_callback(move |_: ()| {
            toggle_active_board_lock()
        }),
        move_active_board: views::app_ctx::view_callback(move |_: ()| move_active_board()),
        commit_rename: views::app_ctx::view_callback(move |_: ()| commit_rename()),
        move_workspace: views::app_ctx::view_callback(move |(a, b): (u32, i32)| {
            move_workspace(a, b)
        }),
        open_page_tab: views::app_ctx::view_callback(open_page_tab),
        add_collection_clicked: views::app_ctx::view_callback(add_collection_clicked),
        add_engine: views::app_ctx::view_callback(add_engine),
        add_game_to_collection: views::app_ctx::view_callback(add_game_to_collection),
        add_game_to_repertoire: views::app_ctx::view_callback(add_game_to_repertoire),
        add_line_to_repertoire: views::app_ctx::view_callback(add_line_to_repertoire),
        annotate_game: views::app_ctx::view_callback(annotate_game),
        apply_editor: views::app_ctx::view_callback(apply_editor),
        apply_moves: views::app_ctx::view_callback(apply_moves),
        choose_side: views::app_ctx::view_callback(choose_side),
        classify: views::app_ctx::view_callback(classify),
        console_send: views::app_ctx::view_callback(move |_: ()| console_send()),
        console_start: views::app_ctx::view_callback(console_start),
        console_stop: views::app_ctx::view_callback(console_stop),
        create_db: views::app_ctx::view_callback(create_db),
        delete_collection: views::app_ctx::view_callback(delete_collection),
        delete_current: views::app_ctx::view_callback(delete_current),
        delete_tree_from_here: views::app_ctx::view_callback(delete_tree_from_here),
        download_vision: views::app_ctx::view_callback(download_vision),
        export_report: views::app_ctx::view_callback(export_report),
        fetch_cloud: views::app_ctx::view_callback(fetch_cloud),
        fetch_engine_lines: views::app_ctx::view_callback(fetch_engine_lines),
        fetch_lines: views::app_ctx::view_callback(fetch_lines),
        import: views::app_ctx::view_callback(import),
        import_account: views::app_ctx::view_callback(import_account),
        import_online: views::app_ctx::view_callback(import_online),
        link_account: views::app_ctx::view_callback(link_account),
        new_workspace: views::app_ctx::view_callback(move |_: ()| new_workspace()),
        on_board_move: views::app_ctx::view_callback(move |args: (String, String, String)| {
            on_board_move(args)
        }),
        on_engine_play: views::app_ctx::view_callback(move |args: (String, String, String)| {
            on_engine_play(args)
        }),
        on_file_pick: views::app_ctx::view_callback(on_file_pick),
        on_match_play: views::app_ctx::view_callback(move |args: (String, String, String)| {
            on_match_play(args)
        }),
        on_practice_move: views::app_ctx::view_callback(move |args: (String, String, String)| {
            on_practice_move(args)
        }),
        on_spar_move: views::app_ctx::view_callback(move |args: (String, String, String)| {
            on_spar_move(args)
        }),
        open_editor: views::app_ctx::view_callback(open_editor),
        open_game: views::app_ctx::view_callback(open_game),
        open_game_at: views::app_ctx::view_callback(open_game_at),
        open_review: views::app_ctx::view_callback(handlers::open_review(state)),
        detailed_workspaces: RwSignal::new(std::collections::BTreeSet::new()),
        pause_match: views::app_ctx::view_callback(pause_match),
        persist_settings: views::app_ctx::view_callback(move |_: ()| persist_settings()),
        probe_tablebase: views::app_ctx::view_callback(probe_tablebase),
        promote_selected: views::app_ctx::view_callback(promote_selected),
        reload: views::app_ctx::view_callback(move |_: ()| reload()),
        rename_collection: views::app_ctx::view_callback(rename_collection),
        reset_match: views::app_ctx::view_callback(reset_match),
        run_analysis: views::app_ctx::view_callback(run_analysis),
        run_engine_test: views::app_ctx::view_callback(run_engine_test),
        save_annotation: views::app_ctx::view_callback(save_annotation),
        save_tags: views::app_ctx::view_callback(save_tags),
        scan_image: views::app_ctx::view_callback(scan_image),
        search_position: views::app_ctx::view_callback(search_position),
        select_node: views::app_ctx::view_callback(select_node),
        send_chat: views::app_ctx::view_callback(move |_: ()| send_chat()),
        set_engine_option: views::app_ctx::view_callback(
            move |(a, b, c): (usize, &'static str, String)| set_engine_option(a, b, c),
        ),
        start_guess: views::app_ctx::view_callback(start_guess),
        start_match: views::app_ctx::view_callback(start_match),
        start_spar: views::app_ctx::view_callback(start_spar),
        switch_db: views::app_ctx::view_callback(switch_db),
        switch_tab: views::app_ctx::view_callback(switch_tab),
        toggle_vs_engine: views::app_ctx::view_callback(toggle_vs_engine),
        tree_nodes: views::app_ctx::view_callback(move |_: ()| tree_nodes()),
        truncate_moves: views::app_ctx::view_callback(truncate_moves),
        unlink_account: views::app_ctx::view_callback(unlink_account),
        upload_piece_set: views::app_ctx::view_callback(upload_piece_set),
        upload_sound: views::app_ctx::view_callback(upload_sound),
    };
    let home_view = move || views::home::home(app_ctx);

    let database_view = move || views::database::database(app_ctx);

    let analysis_view = move || views::analysis::analysis(app_ctx);

    let assistant_view = move || views::assistant::assistant(app_ctx);
    let play_view = move || views::play::play(app_ctx);

    let practice_view = move || views::practice::practice(app_ctx);
    let study_view = move || {
        view! { <views::study::StudyView language=language message=status open_in_analysis=views::app_ctx::view_callback(open_study_board) /> }
    };
    let compare_view = move || {
        view! { <views::compare::CompareView language=language message=status ctx=app_ctx /> }
    };

    let opening_view = move || views::opening::opening(app_ctx);

    let puzzle_view = move || views::puzzle::puzzle(app_ctx);

    let settings_view = move || views::settings::settings(app_ctx);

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
                                                let is_active = ws_active && index == active_index;
                                                let select = select_board;
                                                view! {
                                                    <li>
                                                        <button
                                                            class=if is_active { "tree-board active" } else { "tree-board" }
                                                            on:click=move |_| {
                                                                // Through the tab switch, so the old tab's line is saved first.
                                                                if ws_key != active_ws.get_untracked() {
                                                                    activate_workspace(ws_key);
                                                                }
                                                                select(index);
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
                </details>
                <button
                    class="cmd-hint"
                    aria-label=move || i18n::t(&language.get(), "cmd.label")
                    on:click=move |_| state.palette_open.set(true)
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
                </header>
                {move || {
                    let count = reset_notice.get();
                    (!count.is_empty()).then(|| {
                        let lang = language.get();
                        let body = if count == "1" {
                            i18n::t(&lang, "notice.upgraded_body_1").to_owned()
                        } else {
                            i18n::tf(&lang, "notice.upgraded_body", &[("count", count)])
                        };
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
                                    on:click=move |_| reset_notice.set(String::new())
                                >
                                    {views::icons::icon("close")}
                                </button>
                            </div>
                        }
                    })
                }}
                {views::workspaces::workspaces_bar(app_ctx)}
                // Stored boards belong to the analysis workspace, so the strip
                // only appears where a board is on screen.
                {move || {
                    if tab.get() == Tab::Analysis {
                        views::boards::boards_bar(app_ctx).into_any()
                    } else {
                        ().into_any()
                    }
                }}
                {move || match tab.get() {
                    Tab::Home => home_view().into_any(),
                    Tab::Train => views::home::hub(
                        app_ctx, Tab::Train, &[Tab::Puzzles, Tab::Openings, Tab::Study, Tab::Practice],
                    ).into_any(),
                    Tab::Workbench => views::home::hub(
                        app_ctx, Tab::Workbench, &[Tab::Review, Tab::Analysis, Tab::Database, Tab::Engines, Tab::Tournaments, Tab::Assistant, Tab::Compare, Tab::Stats],
                    ).into_any(),
                    Tab::Engines => view! {
                        <section class="panel destination-hub">
                            <h1>{move || i18n::t(&language.get(), "settings.engines")}</h1>
                            <div class="destination-grid">
                                <button on:click=move |_| switch_tab(Tab::Settings)>
                                    {move || i18n::t(&language.get(), "settings.configure")}
                                </button>
                                <button on:click=move |_| {
                                    practice_mode.set(PracticeMode::Engine);
                                    switch_tab(Tab::Practice);
                                }>{move || i18n::t(&language.get(), "practice.match")}</button>
                                <button on:click=move |_| switch_tab(Tab::Play)>
                                    {move || i18n::t(&language.get(), "nav.play")}
                                </button>
                            </div>
                        </section>
                    }.into_any(),
                    Tab::Tournaments => views::tournaments::tournaments(app_ctx).into_any(),
                    Tab::Database => database_view().into_any(),
                    Tab::Analysis => view! {
                        {move || views::text_mode::on().get().then(|| views::text_mode::panel(app_ctx))}
                        {analysis_view()}
                    }.into_any(),
                    Tab::Review => views::review::review(app_ctx).into_any(),
                    Tab::Assistant => assistant_view().into_any(),
                    Tab::Play => play_view().into_any(),
                    Tab::Study => study_view().into_any(),
                    Tab::Compare => compare_view().into_any(),
                    Tab::Practice => practice_view().into_any(),
                    Tab::Openings => opening_view().into_any(),
                    Tab::Puzzles => puzzle_view().into_any(),
                    Tab::Stats => views::stats::stats_view(app_ctx).into_any(),
                    Tab::Settings => settings_view().into_any(),
                    Tab::Blank => views::newtab::new_tab(app_ctx).into_any(),
                }}
            </main>
        </div>
        {views::command::command_bar(app_ctx)}
        {views::command::shortcut_sheet(app_ctx)}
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
        if state.palette_open.get_untracked() || state.keys_open.get_untracked() {
            if key == "Escape" {
                ev.prevent_default();
                state.palette_open.set(false);
                state.keys_open.set(false);
            }
            return;
        }
        if key == "Escape" && state.tab_menu.get_untracked().is_some() {
            state.tab_menu.set(None);
            return;
        }
        let plain = !ctrl && !alt;
        if (ctrl && !alt && key.eq_ignore_ascii_case("k")) || (plain && !typing && key == "/") {
            ev.prevent_default();
            state.palette_open.set(true);
            return;
        }
        if plain && !typing && key == "?" {
            ev.prevent_default();
            state.keys_open.set(true);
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
                    let active = state.active_ws.get_untracked();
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
