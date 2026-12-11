//! Settings handlers: persisted settings, engines, piece sets, sounds, vision, the console.

use crate::latest::spawn_detached;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::model::*;
use crate::views::AppState;
use crate::{api, i18n};
use leptos::ev::MouseEvent;

pub(crate) fn persist_settings(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState {
        animate_last_move,
        engines,
        keybinds,
        language,
        pending_settings,
        piece_animation_ms,
        profile_name,
        profile_player,
        puzzle_rating,
        saving_settings,
        settings_loaded,
        settings_coords,
        settings_dark,
        settings_depth,
        settings_engine,
        settings_hash,
        settings_light,
        settings_model,
        settings_pieces,
        settings_status,
        settings_syzygy,
        settings_theme,
        settings_threads,
        settings_variant_engine,
        sound_enabled,
        sound_theme,
        sound_volume,
        ui_look,
        ..
    } = s;
    move || {
        if !settings_loaded.get_untracked() {
            settings_status
                .set(i18n::t(&language.get_untracked(), "status.settings_unloaded").into());
            return;
        }
        let text = |v: String| (!v.trim().is_empty()).then_some(v);
        let settings = api::Settings {
            engine_path: text(settings_engine.get_untracked()),
            model_url: text(settings_model.get_untracked()),
            depth: settings_depth.get_untracked(),
            theme: settings_theme.get_untracked(),
            ui_look: ui_look.get_untracked(),
            pieces: settings_pieces.get_untracked(),
            board_light: settings_light.get_untracked(),
            board_dark: settings_dark.get_untracked(),
            show_coords: settings_coords.get_untracked(),
            language: language.get_untracked(),
            threads: settings_threads.get_untracked(),
            hash_mb: settings_hash.get_untracked(),
            syzygy_path: text(settings_syzygy.get_untracked()),
            variant_engine_path: text(settings_variant_engine.get_untracked()),
            animate_last_move: animate_last_move.get_untracked(),
            sound_enabled: sound_enabled.get_untracked(),
            sound_theme: sound_theme.get_untracked(),
            sound_volume: sound_volume.get_untracked(),
            piece_animation_ms: piece_animation_ms.get_untracked(),
            puzzle_rating: puzzle_rating.get_untracked(),
            profile_name: profile_name.get_untracked(),
            profile_player: text(profile_player.get_untracked()),
            keybinds: serde_json::to_string(&keybinds.get_untracked()).unwrap_or_default(),
            engines: engines.get_untracked(),
        };
        pending_settings.set(Some(settings));
        if saving_settings.get_untracked() {
            return;
        }
        saving_settings.set(true);
        // Settings saves carry a full snapshot. Send them in order so an older
        // request cannot overwrite a more recent change.
        spawn_detached(async move {
            while let Some(settings) = pending_settings.get_untracked() {
                pending_settings.set(None);
                let result = api::save_settings(&settings).await;
                if pending_settings.with_untracked(Option::is_some) {
                    continue;
                }
                match result {
                    Ok(saved) => {
                        settings_status
                            .set(i18n::t(&language.get_untracked(), "status.m23").into());
                        if puzzle_rating.get_untracked() == settings.puzzle_rating {
                            puzzle_rating.set(saved.puzzle_rating);
                        }
                    }
                    Err(error) => settings_status.set(error),
                }
            }
            saving_settings.set(false);
        });
    }
}

/// Console transcript lines kept; older ones drop off the top.
const CONSOLE_LOG_LINES: usize = 2000;

fn keep_last(log: &mut Vec<String>, lines: impl IntoIterator<Item = String>) {
    log.extend(lines);
    let excess = log.len().saturating_sub(CONSOLE_LOG_LINES);
    log.drain(..excess);
}

fn console_push(log: RwSignal<Vec<String>>, lines: impl IntoIterator<Item = String>) {
    log.update(|log| keep_last(log, lines));
}

pub(crate) fn console_start(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        console_busy,
        console_log,
        console_name,
        console_path,
        console_running,
        engines,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        let path = {
            let selected = console_path.get_untracked();
            if selected.trim().is_empty() {
                engines
                    .get_untracked()
                    .first()
                    .map(|engine| engine.path.clone())
                    .unwrap_or_default()
            } else {
                selected
            }
        };
        console_busy.set(true);
        console_push(
            console_log,
            [format!(
                "> starting {}",
                if path.is_empty() { "engine" } else { &path }
            )],
        );
        spawn_detached(async move {
            match api::console_start((!path.is_empty()).then_some(path.as_str())).await {
                Ok(status) => {
                    console_running.set(true);
                    console_push(console_log, [format!("< {}", status.name)]);
                    console_name.set(status.name);
                }
                Err(error) => console_push(console_log, [format!("< {error}")]),
            }
            console_busy.set(false);
        });
    }
}

pub(crate) fn console_stop(s: AppState) -> impl Fn(leptos::ev::MouseEvent) + Copy + 'static {
    let AppState {
        console_busy,
        console_log,
        console_name,
        console_running,
        ..
    } = s;
    move |_: leptos::ev::MouseEvent| {
        console_busy.set(true);
        spawn_detached(async move {
            match api::console_stop().await {
                Ok(()) => {
                    console_running.set(false);
                    console_name.set(String::new());
                    console_push(console_log, ["< stopped".into()]);
                }
                // Still running as far as anyone knows, so Stop stays for a retry.
                Err(error) => console_push(console_log, [format!("< {error}")]),
            }
            console_busy.set(false);
        });
    }
}

pub(crate) fn console_send(s: AppState) -> impl Fn() + Copy + 'static {
    let AppState {
        console_busy,
        console_cmd,
        console_log,
        ..
    } = s;
    move || {
        // Enter reaches here too, not only the button the busy flag disables.
        if console_busy.get_untracked() {
            return;
        }
        let command = console_cmd.get_untracked();
        if command.trim().is_empty() {
            return;
        }
        console_cmd.set(String::new());
        console_push(console_log, [format!("> {}", command.trim())]);
        console_busy.set(true);
        let wait = if command.trim().starts_with("go") {
            8000
        } else {
            800
        };
        spawn_detached(async move {
            match api::console_command(command.trim(), wait).await {
                Ok(lines) => console_push(console_log, lines),
                Err(error) => console_push(console_log, [format!("< {error}")]),
            }
            console_busy.set(false);
        });
    }
}

pub(crate) fn upload_piece_set(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AppState {
        custom_sets,
        language,
        piece_set_msg,
        piece_set_name,
        piece_upload_busy,
        settings_pieces,
        ..
    } = s;
    let persist_settings = crate::handlers::persist_settings(s);
    move |ev: leptos::ev::Event| {
        let Some(input) = ev
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let name = piece_set_name.get_untracked().trim().to_lowercase();
        if name.is_empty() {
            piece_set_msg.set(i18n::t(&language.get(), "status.d36").into());
            return;
        }
        let Some(files) = input.files() else {
            return;
        };
        let total = files.length();
        if total == 0 {
            return;
        }
        let collected = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::<
            String,
            String,
        >::new()));
        let pending = std::rc::Rc::new(std::cell::RefCell::new(total));
        piece_upload_busy.set(true);
        piece_set_msg.set(i18n::tf(
            &language.get(),
            "status.d37",
            &[("total", total.to_string())],
        ));
        // Every file counts as done once, however it ends (read, failed, or
        // never started), so the upload always finishes instead of staying
        // busy because one file could not be read.
        let finish: std::rc::Rc<dyn Fn()> = {
            let collected = collected.clone();
            let pending = pending.clone();
            let name = name.clone();
            std::rc::Rc::new(move || {
                let ready = {
                    let mut left = pending.borrow_mut();
                    *left = left.saturating_sub(1);
                    *left == 0
                };
                if !ready {
                    return;
                }
                let files = collected.borrow().clone();
                let missing: Vec<&str> =
                    ["K", "Q", "R", "B", "N", "P", "k", "q", "r", "b", "n", "p"]
                        .into_iter()
                        .filter(|code| !files.contains_key(*code))
                        .collect();
                if !missing.is_empty() {
                    piece_set_msg.set(i18n::tf(
                        &language.get_untracked(),
                        "status.d38",
                        &[("list", missing.join(", "))],
                    ));
                    piece_upload_busy.set(false);
                    return;
                }
                let upload_name = name.clone();
                spawn_detached(async move {
                    match api::upload_piece_set(&upload_name, &files).await {
                        Ok(list) => {
                            custom_sets.set(list);
                            settings_pieces.set(format!("custom:{upload_name}"));
                            persist_settings();
                            piece_set_msg.set(i18n::tf(
                                &language.get_untracked(),
                                "status.d31",
                                &[("name", upload_name.clone())],
                            ));
                        }
                        Err(error) => piece_set_msg.set(error),
                    }
                    piece_upload_busy.set(false);
                });
            })
        };
        for index in 0..total {
            let Some(file) = files.get(index) else {
                finish();
                continue;
            };
            let filename = file.name();
            let stem = filename
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .unwrap_or(&filename)
                .to_owned();
            let code = match stem.as_str() {
                "wK" => "K",
                "wQ" => "Q",
                "wR" => "R",
                "wB" => "B",
                "wN" => "N",
                "wP" => "P",
                "bK" => "k",
                "bQ" => "q",
                "bR" => "r",
                "bB" => "b",
                "bN" => "n",
                "bP" => "p",
                other => other,
            }
            .to_owned();
            let collected = collected.clone();
            let finish_here = finish.clone();
            read_file_as(&file, ReadAs::Text, move |text| {
                if let Some(text) = text {
                    collected.borrow_mut().insert(code, text);
                }
                finish_here();
            });
        }
        input.set_value("");
    }
}

pub(crate) fn set_engine_option(
    s: AppState,
) -> impl Fn(usize, &'static str, String) + Copy + 'static {
    let AppState { engines, .. } = s;
    move |index: usize, key: &'static str, value: String| {
        engines.update(|list| {
            if let Some(entry) = list.get_mut(index) {
                if value.trim().is_empty() {
                    entry.options.remove(key);
                } else {
                    entry.options.insert(key.to_owned(), value);
                }
            }
        });
    }
}

pub(crate) fn run_engine_test(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        engine_dialog,
        engine_test,
        engine_test_busy,
        engine_test_load,
        engines,
        ..
    } = s;
    move |_| {
        let Some(index) = engine_dialog.get_untracked() else {
            return;
        };
        let path = engines
            .with_untracked(|list| list.get(index).map(|entry| entry.path.clone()))
            .unwrap_or_default();
        let ticket = engine_test_load.ticket();
        engine_test_busy.set(true);
        engine_test.set(None);
        spawn_detached(async move {
            let info = api::test_engine(&path)
                .await
                .unwrap_or_else(|error| api::EngineInfo {
                    ok: false,
                    name: String::new(),
                    author: String::new(),
                    options: Vec::new(),
                    error: Some(error),
                });
            // A newer test, or the dialog's closing, owns the result now.
            if !ticket.current() {
                return;
            }
            engine_test_busy.set(false);
            // Only into the dialog still open on the engine that was tested.
            if engine_dialog.get_untracked() == Some(index)
                && engines.with_untracked(|list| list.get(index).is_some_and(|e| e.path == path))
            {
                engine_test.set(Some(info));
            }
        });
    }
}

pub(crate) fn add_engine(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        engines,
        new_engine_name,
        new_engine_path,
        ..
    } = s;
    let persist_settings = crate::handlers::persist_settings(s);
    move |_| {
        let name = new_engine_name.get();
        let path = new_engine_path.get();
        if name.trim().is_empty() || path.trim().is_empty() {
            return;
        }
        let path = path.trim().to_owned();
        engines.update(|v| {
            if !v.iter().any(|e| e.path == path) {
                v.push(api::EngineEntry {
                    name: name.trim().to_owned(),
                    path: path.clone(),
                    options: Default::default(),
                });
            }
        });
        new_engine_name.set(String::new());
        new_engine_path.set(String::new());
        persist_settings();
    }
}

pub(crate) fn download_vision(s: AppState) -> impl Fn(MouseEvent) + Copy + 'static {
    let AppState {
        language,
        vision,
        vision_busy,
        vision_msg,
        ..
    } = s;
    move |_| {
        vision_busy.set(true);
        vision_msg.set(i18n::t(&language.get(), "status.d32").into());
        spawn_detached(async move {
            match api::download_vision().await {
                Ok(status) => {
                    vision.set(Some(status));
                    vision_msg.set(i18n::t(&language.get(), "status.d33").into());
                }
                Err(e) => vision_msg.set(e),
            }
            vision_busy.set(false);
        });
    }
}

pub(crate) fn scan_image(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AppState {
        board_variant,
        editor_castling,
        editor_ep,
        editor_open,
        editor_pieces,
        editor_turn,
        editor_variant,
        language,
        vision_msg,
        ..
    } = s;
    move |ev: leptos::ev::Event| {
        let Some(input) = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        let name = file.name();
        read_file_as(&file, ReadAs::DataUrl, move |url| {
            let Some(url) = url else {
                vision_msg.set(i18n::tf(
                    &language.get_untracked(),
                    "status.file_unreadable",
                    &[("name", name)],
                ));
                return;
            };
            vision_msg.set(i18n::t(&language.get(), "status.d34").into());
            spawn_detached(async move {
                match api::recognize_image(&url).await {
                    Ok(found) => {
                        let fen = format!("{} {} - - 0 1", found.placement, found.turn);
                        editor_pieces.set(pieces_from_fen(&fen));
                        editor_turn.set(found.turn.clone());
                        editor_castling.set("-".into());
                        editor_ep.set("-".into());
                        editor_variant.set(board_variant.get_untracked());
                        editor_open.set(true);
                        vision_msg.set(i18n::tf(
                            &language.get(),
                            "status.d35",
                            &[
                                ("n", found.detections.to_string()),
                                ("pct", format!("{:.0}", found.confidence * 100.0)),
                            ],
                        ));
                    }
                    Err(e) => vision_msg.set(e),
                }
            });
        });
    }
}

pub(crate) fn upload_sound(s: AppState) -> impl Fn(leptos::ev::Event) + Copy + 'static {
    let AppState {
        language,
        sound_msg,
        sound_theme,
        ..
    } = s;
    move |ev: leptos::ev::Event| {
        let Some(input) = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        let name = file.name();
        let stem = name.split('.').next().unwrap_or("unknown").to_owned();
        read_file_as(&file, ReadAs::DataUrl, move |url| {
            let Some(url) = url else {
                sound_msg.set(i18n::tf(
                    &language.get_untracked(),
                    "status.file_unreadable",
                    &[("name", name)],
                ));
                return;
            };
            spawn_detached(async move {
                match api::upload_sound(&stem, &url).await {
                    Ok(()) => {
                        sound_msg.set(i18n::tf(
                            &language.get(),
                            "status.d31",
                            &[("name", stem.clone())],
                        ));
                        crate::sound::forget("custom");
                        sound_theme.set("custom".into());
                    }
                    Err(e) => sound_msg.set(e),
                }
            });
        });
    }
}

/// Switches the app's look and saves it; a failed save is told in `report`.
pub(crate) fn set_look(s: AppState, look: String, report: RwSignal<String>) {
    s.ui_look.set(look.clone());
    spawn_detached(async move {
        if let Err(error) = api::save_ui_look(&look).await {
            report.set(error);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_keeps_only_its_last_lines() {
        let mut log = Vec::new();
        keep_last(&mut log, (0..CONSOLE_LOG_LINES).map(|n| n.to_string()));
        assert_eq!(log.len(), CONSOLE_LOG_LINES);
        keep_last(&mut log, ["new".to_string()]);
        assert_eq!(log.len(), CONSOLE_LOG_LINES);
        assert_eq!(log.first().map(String::as_str), Some("1"));
        assert_eq!(log.last().map(String::as_str), Some("new"));
    }
}
