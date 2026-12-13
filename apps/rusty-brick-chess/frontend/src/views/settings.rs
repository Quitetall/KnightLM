use std::future::Future;

use crate::api;
use crate::board::Keybinds;
use crate::focus::focus_soon;
use crate::i18n;
use crate::latest::{Latest, Tasks, spawn_detached};
use crate::views::AppState;
use crate::views::SettingsState;
use crate::views::number_input::{on_number_commit, on_number_input};
use leptos::prelude::*;

/// Where one rebindable key is kept.
type KeyField = fn(&mut Keybinds) -> &mut String;

/// The keys you can rebind, in the order Settings lists them.
const KEYBINDS: [(&str, KeyField); 5] = [
    ("settings.previous", |k| &mut k.previous),
    ("settings.next", |k| &mut k.next),
    ("settings.start", |k| &mut k.start),
    ("settings.end", |k| &mut k.end),
    ("settings.flip", |k| &mut k.flip),
];

pub fn settings(ctx: AppState) -> impl IntoView {
    let SettingsState {
        animate_last_move,
        custom_sets,
        engine_dialog,
        engine_test,
        engine_test_busy,
        engine_test_load,
        engines,
        keybinds,
        language,
        new_engine_name,
        new_engine_path,
        piece_animation_ms,
        piece_set_msg,
        piece_set_name,
        piece_upload_busy,
        puzzle_rating,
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
        sound_msg,
        sound_theme,
        sound_volume,
        ui_look,
        vision,
        vision_busy,
        vision_msg,
        ..
    } = ctx.settings;
    let tasks = Tasks::new();
    let engine_dialog_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if engine_dialog.get().is_some() {
            focus_soon(move || {
                engine_dialog_ref
                    .try_get_untracked()
                    .flatten()?
                    .query_selector("input")
                    .ok()
                    .flatten()
            });
        }
    });
    // The dialog closed, moved to another engine or changed its path: a test in
    // flight answers for nothing now, and must not keep the next test waiting
    // behind a busy button.
    let end_engine_test = move || {
        engine_test_load.cancel();
        engine_test.set(None);
        engine_test_busy.set(false);
    };
    let close_engine_dialog = move || {
        let index = engine_dialog.get_untracked();
        engine_dialog.set(None);
        end_engine_test();
        if let Some(index) = index {
            focus_soon(move || {
                document()
                    .query_selector(&format!("[data-engine-index='{index}'] button"))
                    .ok()
                    .flatten()
            });
        }
    };
    let add_engine = crate::handlers::add_engine(ctx);
    let download_vision = crate::handlers::download_vision(ctx);
    let persist_settings = crate::handlers::persist_settings(ctx);
    let run_engine_test = crate::handlers::run_engine_test(ctx);
    let set_engine_option = crate::handlers::set_engine_option(ctx);
    let upload_piece_set = crate::handlers::upload_piece_set(ctx);
    let upload_sound = crate::handlers::upload_sound(ctx);
    // --- providers ------------------------------------------------------
    // A provider row names where an endpoint is and which secret it needs. The
    // secret is never typed here: `key_ref` is the *name* of an environment
    // variable or a keyring entry, and the page reports whether that name
    // resolves without ever showing its value.
    let providers = RwSignal::new(Vec::<api::Provider>::new());
    let provider_status = RwSignal::new(String::new());
    // Provider tests running; a second test must not clear the first's "testing…".
    let provider_busy = RwSignal::new(0_u32);
    let new_provider_label = RwSignal::new(String::new());
    let new_provider_url = RwSignal::new(String::new());
    let new_provider_key = RwSignal::new(String::new());
    let local_endpoints = RwSignal::new(Vec::<api::LocalEndpoint>::new());
    // The one row being edited, its fields, and the server's answer to a save.
    let editing = RwSignal::new(None::<String>);
    let edit_label = RwSignal::new(String::new());
    let edit_url = RwSignal::new(String::new());
    let edit_key = RwSignal::new(String::new());
    let edit_clear_key = RwSignal::new(false);
    let edit_status = RwSignal::new(String::new());

    // Asked again after every write, so two lists can be on their way at once.
    let providers_load = Latest::new();
    let load_providers = move || {
        let ticket = providers_load.ticket();
        tasks.spawn(async move {
            let result = api::list_providers().await;
            if !ticket.current() {
                return;
            }
            match result {
                Ok(list) => providers.set(list),
                Err(error) => provider_status.set(error),
            }
        });
    };
    load_providers();

    let scan_local = move || {
        provider_status.set(i18n::t(&language.get_untracked(), "settings.scanning").to_string());
        tasks.spawn(async move {
            match api::scan_local_providers().await {
                Ok(found) => {
                    let responding = found.iter().filter(|endpoint| endpoint.responding).count();
                    local_endpoints.set(found);
                    provider_status.set(i18n::tn(
                        &language.get_untracked(),
                        responding,
                        "settings.endpoints_answered_one",
                        "settings.endpoints_answered_many",
                        &[],
                    ));
                }
                Err(error) => provider_status.set(error),
            }
        });
    };

    let start_edit = move |provider: &api::Provider| {
        edit_label.set(provider.label.clone());
        edit_url.set(provider.base_url.clone());
        edit_key.set(provider.key_ref.clone().unwrap_or_default());
        edit_clear_key.set(false);
        edit_status.set(String::new());
        editing.set(Some(provider.id.clone()));
        let id = provider.id.clone();
        focus_soon(move || {
            document()
                .query_selector(&format!("[data-provider='{id}'] .provider-edit-label"))
                .ok()
                .flatten()
        });
    };
    let save_edit = move |id: String| {
        let edit = api::EditProvider {
            label: Some(edit_label.get_untracked()),
            base_url: Some(edit_url.get_untracked()),
            // An emptied field clears the reference, as the checkbox does.
            key_ref: Some(
                (!edit_clear_key.get_untracked())
                    .then(|| edit_key.get_untracked())
                    .filter(|key| !key.trim().is_empty()),
            ),
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::edit_provider(&id, &edit).await {
                Ok(_) => {
                    editing.set(None);
                    provider_status.set(String::new());
                    load_providers();
                    focus_soon(move || {
                        document()
                            .query_selector(&format!("[data-provider='{id}'] .provider-edit"))
                            .ok()
                            .flatten()
                    });
                }
                Err(error) => edit_status.set(error),
            }
        });
    };

    view! {
        <section class="panel">
            <div class="panel-head">
                <h2>{move || i18n::t(&language.get(), "settings.title")}</h2>
                <span class="muted">{move || i18n::tf(&language.get(), "settings.puzzle_rating", &[("rating", puzzle_rating.get().to_string())])}</span>
            </div>
            <div class="settings-form">
                <section class="settings-card general">
                    <h3>{move || i18n::t(&language.get(), "settings.group_general")}</h3>
                    <label>
                        {move || i18n::t(&language.get(), "settings.language")}
                        <select
                            prop:value=move || language.get()
                            on:change=move |ev| {
                                language.set(event_target_value(&ev));
                                persist_settings();
                            }
                        >
                            {i18n::LANGS
                                .into_iter()
                                .map(|(code, name)| {
                                    view! { <option value=code>{name}</option> }
                                })
                                .collect_view()}
                        </select>
                    </label>
                </section>
                <section class="settings-card look">
                    <h3>{move || i18n::t(&language.get(), "settings.group_look")}</h3>
                    <div class="settings-row">
                        <label>
                            {move || i18n::t(&language.get(), "settings.look")}
                            <select
                                class="look-picker"
                                prop:value=move || ui_look.get()
                                on:change=move |ev| {
                                    crate::handlers::set_look(ctx, event_target_value(&ev), settings_status)
                                }
                            >
                                {crate::look::LOOKS
                                    .into_iter()
                                    .map(|(look, key)| view! {
                                        <option value=look>{move || i18n::t(&language.get(), key)}</option>
                                    })
                                    .collect_view()}
                            </select>
                        </label>
                    </div>
                    <div class="settings-row">
                        <label>
                            {move || i18n::t(&language.get(), "settings.board_theme")}
                            <select
                                prop:value=move || settings_theme.get()
                                on:change=move |ev| settings_theme.set(event_target_value(&ev))
                            >
                                {crate::look::BOARD_THEMES
                                    .into_iter()
                                    .map(|(theme, key)| view! {
                                        <option value=theme>{move || i18n::t(&language.get(), key)}</option>
                                    })
                                    .collect_view()}
                                <option value="custom">{move || i18n::t(&language.get(), "settings.custom")}</option>
                            </select>
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.piece_set")}
                            <select
                                prop:value=move || settings_pieces.get()
                                on:change=move |ev| settings_pieces.set(event_target_value(&ev))
                            >
                                {brick_chess::pieces::PieceSet::ALL
                                    .into_iter()
                                    .map(|s| view! { <option value=s.slug()>{s.label()}</option> })
                                    .collect_view()}
                                {move || {
                                    custom_sets
                                        .get()
                                        .into_iter()
                                        .map(|set| {
                                            view! {
                                                <option value=format!("custom:{}", set.name)>
                                                    {format!("{} (custom)", set.name)}
                                                </option>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </select>
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.light")}
                            <input
                                type="color"
                                prop:value=move || settings_light.get()
                                on:input=move |ev| {
                                    settings_light.set(event_target_value(&ev));
                                    settings_theme.set("custom".into());
                                }
                            />
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.dark")}
                            <input
                                type="color"
                                prop:value=move || settings_dark.get()
                                on:input=move |ev| {
                                    settings_dark.set(event_target_value(&ev));
                                    settings_theme.set("custom".into());
                                }
                            />
                        </label>
                        <label class="checkline">
                            <input
                                type="checkbox"
                                prop:checked=move || settings_coords.get()
                                on:change=move |ev| settings_coords.set(event_target_checked(&ev))
                            />
                            {move || i18n::t(&language.get(), "settings.coordinates")}
                        </label>
                    </div>
                    <div class="panel-sub">{move || i18n::t(&language.get(), "colors.title")}</div>
                    {board_colors(language)}
                    <div class="panel-sub">{move || i18n::t(&language.get(), "settings.custom_pieces")}</div>
                    <div class="piece-upload">
                        <input
                            type="text"
                            placeholder=move || i18n::t(&language.get(), "settings.piece_set_name")
                            prop:value=move || piece_set_name.get()
                            on:input=move |ev| piece_set_name.set(event_target_value(&ev))
                        />
                        <label class="file-button">
                            {move || i18n::t(&language.get(), "settings.upload_pieces")}
                            <input
                                type="file"
                                multiple
                                accept=".svg,image/svg+xml"
                                on:change=upload_piece_set
                            />
                        </label>
                        <span class="muted">{move || piece_set_msg.get()}</span>
                        <span class="status">
                            {move || if piece_upload_busy.get() { i18n::t(&language.get(), "settings.uploading") } else { "" }}
                        </span>
                    </div>
                    <div class="muted">
                        {move || i18n::t(&language.get(), "settings.piece_files_hint")}
                    </div>
                    {move || {
                        let sets = custom_sets.get();
                        (!sets.is_empty()).then(|| {
                            view! {
                                <div class="custom-sets">
                                    {sets
                                        .into_iter()
                                        .map(|set| {
                                            let name_for_delete = set.name.clone();
                                            view! {
                                                <div class="custom-set">
                                                    <span>{format!("{} · {} pieces", set.name, set.pieces)}</span>
                                                    <button
                                                        class="link"
                                                        on:click=move |_| {
                                                            let name = name_for_delete.clone();
                                                            // Outlives the view: a write is finished even if the view closes.
                                                            spawn_detached(async move {
                                                                match api::delete_piece_set(&name).await {
                                                                    Ok(list) => {
                                                                        custom_sets.set(list);
                                                                        if settings_pieces.get_untracked() == format!("custom:{name}") {
                                                                            settings_pieces.set("cburnett".into());
                                                                            persist_settings();
                                                                        }
                                                                        piece_set_msg.set(i18n::tf(&language.get(), "status.d39", &[("name", name.clone())]));
                                                                    }
                                                                    Err(error) => piece_set_msg.set(error),
                                                                }
                                                            });
                                                        }
                                                    >
                                                        {move || i18n::t(&language.get(), "common.delete")}
                                                    </button>
                                                </div>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            }
                        })
                    }}
                </section>
                <section class="settings-card feel">
                    <h3>{move || i18n::t(&language.get(), "settings.group_feel")}</h3>
                    <label class="checkline">
                        <input
                            type="checkbox"
                            prop:checked=move || animate_last_move.get()
                            on:change=move |ev| animate_last_move.set(event_target_checked(&ev))
                        />
                        {move || i18n::t(&language.get(), "settings.animate_last")}
                    </label>
                    <div class="settings-row">
                        <label class="checkline">
                            <input
                                type="checkbox"
                                prop:checked=move || sound_enabled.get()
                                on:change=move |ev| sound_enabled.set(event_target_checked(&ev))
                            />
                            {move || i18n::t(&language.get(), "settings.sounds")}
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.sound_theme")}
                            <select
                                prop:value=move || sound_theme.get()
                                on:change=move |ev| sound_theme.set(event_target_value(&ev))
                            >
                                <option value="sfx">"SFX"</option>
                                <option value="piano">"Piano"</option>
                                <option value="nes">"NES"</option>
                                <option value="futuristic">{move || i18n::t(&language.get(), "settings.sound_futuristic")}</option>
                                <option value="custom">{move || i18n::t(&language.get(), "settings.custom")}</option>
                            </select>
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.volume")}
                            <input
                                type="range"
                                min="0"
                                max="100"
                                prop:value=move || sound_volume.get().to_string()
                                on:input=move |ev| sound_volume.set(event_target_value(&ev).parse().unwrap_or(70))
                            />
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.animation")}
                            <select
                                class="animation-speed"
                                prop:value=move || crate::look::animation_preset(piece_animation_ms.get()).to_string()
                                on:change=move |ev| piece_animation_ms.set(event_target_value(&ev).parse().unwrap_or(0))
                            >
                                {crate::look::ANIMATION_SPEEDS.iter().map(|(ms, key)| view! {
                                    <option value=ms.to_string()>{move || i18n::t(&language.get(), key)}</option>
                                }).collect_view()}
                            </select>
                        </label>
                    </div>
                    <label class="checkline">
                        {move || i18n::t(&language.get(), "settings.custom_sound_hint")}
                        <input
                            type="file"
                            accept=".ogg,.mp3,.wav,audio/*"
                            on:change=upload_sound
                        />
                    </label>
                    <div class="muted">{move || sound_msg.get()}</div>
                </section>
                <section class="settings-card access">
                    <h3>{move || i18n::t(&language.get(), "settings.group_access")}</h3>
                    <label class="checkline text-mode-toggle">
                        <input
                            type="checkbox"
                            prop:checked=move || crate::views::text_mode::on().get()
                            on:change=move |ev| crate::views::text_mode::set(event_target_checked(&ev))
                        />
                        {move || i18n::t(&language.get(), "text.setting")}
                    </label>
                    <div class="panel-sub">{move || i18n::t(&language.get(), "settings.keybinds")}</div>
                    <div class="keybinds">
                        {KEYBINDS
                            .into_iter()
                            .map(|(label, field)| view! {
                                <label>
                                    {move || i18n::t(&language.get(), label)}
                                    <input
                                        type="text"
                                        prop:value=move || field(&mut keybinds.get()).clone()
                                        on:change=move |ev| {
                                            let v = event_target_value(&ev);
                                            keybinds.update(|k| *field(k) = v);
                                        }
                                    />
                                </label>
                            })
                            .collect_view()}
                    </div>
                    <div class="muted">
                        {move || i18n::t(&language.get(), "settings.keybind_hint")}
                    </div>
                    <div class="row-btns">
                        <button on:click=move |_| persist_settings()>{move || i18n::t(&language.get(), "common.save")}</button>
                        <button on:click=move |_| {
                            keybinds.set(Keybinds::default());
                        }>{move || i18n::t(&language.get(), "settings.reset_keybinds")}</button>
                        <span class="status">{move || settings_status.get()}</span>
                    </div>
                </section>
                <section class="settings-card engine">
                    <h3>{move || i18n::t(&language.get(), "settings.group_engine")}</h3>
                    <label>
                        {move || i18n::t(&language.get(), "settings.engine_binary")}
                        <input
                            type="text"
                            placeholder="/path/to/stockfish"
                            prop:value=move || settings_engine.get()
                            on:input=move |ev| settings_engine.set(event_target_value(&ev))
                        />
                    </label>
                    {move || settings_engine.get().trim().is_empty().then(|| view! {
                        <p class="muted engine-missing" role="status">
                            {i18n::t(&language.get(), "settings.no_engine")}
                        </p>
                    })}
                    <label>
                        {move || i18n::t(&language.get(), "settings.model_url")}
                        <input
                            type="text"
                            placeholder="http://127.0.0.1:8000/v1/chat"
                            prop:value=move || settings_model.get()
                            on:input=move |ev| settings_model.set(event_target_value(&ev))
                        />
                    </label>
                    <label>
                        {move || i18n::t(&language.get(), "settings.depth")}
                        <input
                            type="number"
                            min="1"
                            max="30"
                            prop:value=move || settings_depth.get().to_string()
                            on:input=on_number_input(settings_depth)
                            on:change=on_number_commit(settings_depth, 1, 30)
                        />
                    </label>
                    <div class="settings-row">
                        <label>
                            {move || i18n::t(&language.get(), "settings.threads")}
                            <input
                                type="number"
                                min="0"
                                max="256"
                                prop:value=move || settings_threads.get().to_string()
                                on:input=on_number_input(settings_threads)
                                on:change=on_number_commit(settings_threads, 0, 256)
                            />
                        </label>
                        <label>
                            {move || i18n::t(&language.get(), "settings.hash")}
                            <input
                                type="number"
                                min="0"
                                max="65536"
                                prop:value=move || settings_hash.get().to_string()
                                on:input=on_number_input(settings_hash)
                                on:change=on_number_commit(settings_hash, 0, 65536)
                            />
                        </label>
                    </div>
                    <label>
                        {move || i18n::t(&language.get(), "settings.syzygy")}
                        <input
                            type="text"
                            placeholder="/path/to/syzygy"
                            prop:value=move || settings_syzygy.get()
                            on:input=move |ev| settings_syzygy.set(event_target_value(&ev))
                        />
                    </label>
                    {move || {
                        let index = engine_dialog.get()?;
                        let entry = engines.get().get(index).cloned()?;
                        let option = |key: &'static str, label: &'static str, numeric: bool| {
                            let stored = entry.options.get(key).cloned().unwrap_or_default();
                            let value = if stored.is_empty() {
                                match key {
                                    "MultiPV" => "1".to_owned(),
                                    "Hash" | "Threads" => "0".to_owned(),
                                    _ => String::new(),
                                }
                            } else {
                                stored
                            };
                            view! {
                                <label>
                                    {label}
                                    <input
                                        type=if numeric { "number" } else { "text" }
                                        prop:value=value
                                        on:change=move |ev| {
                                            set_engine_option(index, key, event_target_value(&ev))
                                        }
                                    />
                                </label>
                            }
                        };
                        let test = engine_test.get();
                        Some(view! {
                            <div class="engine-dialog" role="dialog" aria-label=i18n::tf(&language.get_untracked(), "settings.engine_named", &[("name", entry.name.clone())])
                                node_ref=engine_dialog_ref
                                on:keydown=move |event| {
                                    if event.key() == "Escape" {
                                        event.prevent_default();
                                        close_engine_dialog();
                                    }
                                }>
                                <div class="panel-head">
                                    <h2>{i18n::tf(&language.get_untracked(), "settings.engine_named", &[("name", entry.name.clone())])}</h2>
                                    <button on:click=move |_| close_engine_dialog()>{move || i18n::t(&language.get(), "common.close")}</button>
                                </div>
                                <div class="engine-fields">
                                    <label>
                                        {move || i18n::t(&language.get(), "settings.name")}
                                        <input
                                            type="text"
                                            prop:value=entry.name.clone()
                                            on:change=move |ev| {
                                                let value = event_target_value(&ev);
                                                engines.update(|list| {
                                                    if let Some(item) = list.get_mut(index) {
                                                        item.name = value;
                                                    }
                                                });
                                            }
                                        />
                                    </label>
                                    <label>
                                        {move || i18n::t(&language.get(), "settings.path")}
                                        <input
                                            type="text"
                                            prop:value=entry.path.clone()
                                            on:change=move |ev| {
                                                let value = event_target_value(&ev);
                                                engines.update(|list| {
                                                    if let Some(item) = list.get_mut(index) {
                                                        item.path = value;
                                                    }
                                                });
                                                // A test of the old path says nothing about the new one.
                                                end_engine_test();
                                            }
                                        />
                                    </label>
                                </div>
                                <div class="engine-fields">
                                    {option("Hash", i18n::t(&language.get(), "settings.hash_mb"), true)}
                                    {option("Threads", i18n::t(&language.get(), "settings.threads_label"), true)}
                                    {option("MultiPV", i18n::t(&language.get(), "settings.multipv"), true)}
                                    {option("Skill Level", i18n::t(&language.get(), "settings.skill_level"), true)}
                                    {option("UCI_Elo", "UCI Elo", true)}
                                    {option("SyzygyPath", i18n::t(&language.get(), "settings.syzygy_path"), false)}
                                </div>
                                <div class="muted">
                                    {move || i18n::t(&language.get(), "settings.engine_options_hint")}
                                </div>
                                <div class="row-btns">
                                    <button on:click=run_engine_test disabled=move || engine_test_busy.get()>
                                        {move || if engine_test_busy.get() {
                                        i18n::t(&language.get(), "settings.testing")
                                    } else {
                                        i18n::t(&language.get(), "settings.test_engine")
                                    }}
                                    </button>
                                    <button on:click=move |_| persist_settings()>{move || i18n::t(&language.get(), "common.save")}</button>
                                    <span class="status">{move || settings_status.get()}</span>
                                </div>
                                {test.map(|info| view! {
                                    <div class="engine-test">
                                        <div class=if info.ok { "best" } else { "error" }>
                                            {if info.ok {
                                                format!("{} — {}", info.name, info.author)
                                            } else {
                                                i18n::tf(&language.get_untracked(), "settings.engine_failed", &[("error", info.error.unwrap_or_default())])
                                            }}
                                        </div>
                                        <div class="muted">
                                            {i18n::tn(&language.get_untracked(), info.options.len(), "settings.uci_options_one", "settings.uci_options_many", &[])}
                                        </div>
                                    </div>
                                })}
                            </div>
                        })
                    }}
                    <label>
                        {move || i18n::t(&language.get(), "settings.variant_engine")}
                        <input
                            type="text"
                            placeholder="/path/to/fairy-stockfish"
                            prop:value=move || settings_variant_engine.get()
                            on:input=move |ev| settings_variant_engine.set(event_target_value(&ev))
                        />
                    </label>
                    <div class="panel-sub">{move || i18n::t(&language.get(), "settings.vision_model")}</div>
                    {move || {
                        vision
                            .get()
                            .map(|v| {
                                let size = v.size as f64 / 1_048_576.0;
                                view! {
                                    <div class="engine-body">
                                        <div class="muted">
                                            {format!("{} · {} · {:.0} MB", v.name, v.license, size)}
                                        </div>
                                        <div class="muted">{v.sha256.clone()}</div>
                                        <div class="row-btns">
                                            <button
                                                on:click=download_vision
                                                disabled=move || vision_busy.get()
                                            >
                                                {move || {
                                                    if vision.get().map(|v| v.installed).unwrap_or(false) {
                                                        i18n::t(&language.get(), "settings.redownload_model")
                                                    } else {
                                                        i18n::t(&language.get(), "settings.download_model")
                                                    }
                                                }}
                                            </button>
                                            <span class="status">
                                                {move || {
                                                    if vision.get().map(|v| v.installed).unwrap_or(false) {
                                                        i18n::t(&language.get(), "settings.installed")
                                                    } else {
                                                        i18n::t(&language.get(), "settings.not_installed")
                                                    }
                                                }}
                                            </span>
                                        </div>
                                        <div class="muted">{move || vision_msg.get()}</div>
                                    </div>
                                }
                            })
                    }}
                    <div class="panel-sub">{move || i18n::t(&language.get(), "settings.engines")}</div>
                    <div class="engine-list">
                        {move || {
                            engines
                                .get()
                                .into_iter()
                                .enumerate()
                                .map(|(i, e)| {
                                    let active = settings_engine.get() == e.path;
                                    let path = e.path.clone();
                                    view! {
                                        <div class="engine-row" data-engine-index=i>
                                            <span class=if active { "engine-name active" } else { "engine-name" }>
                                                {format!("{} — {}", e.name, e.path)}
                                            </span>
                                            <button
                                                on:click=move |_| {
                                                    end_engine_test();
                                                    engine_dialog.set(Some(i));
                                                }
                                            >
                                                {move || i18n::t(&language.get(), "settings.configure")}
                                            </button>
                                            <button
                                                on:click=move |_| {
                                                    settings_engine.set(path.clone());
                                                    persist_settings();
                                                }
                                            >
                                                {if active {
                                                    i18n::t(&language.get(), "common.active")
                                                } else {
                                                    i18n::t(&language.get(), "common.use")
                                                }}
                                            </button>
                                            <button
                                                on:click=move |_| {
                                                    let removed = engines
                                                        .try_update(|v| (i < v.len()).then(|| v.remove(i)).is_some())
                                                        .unwrap_or(false);
                                                    // The dialog is keyed by row: follow its engine, or
                                                    // close it with the engine it was open on.
                                                    if removed {
                                                        let open = engine_dialog.get_untracked();
                                                        let after = dialog_after_removal(open, i);
                                                        if after != open {
                                                            engine_dialog.set(after);
                                                        }
                                                        if after.is_none() {
                                                            end_engine_test();
                                                        }
                                                    }
                                                    persist_settings();
                                                }
                                            >
                                                {move || i18n::t(&language.get(), "settings.remove")}
                                            </button>
                                        </div>
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                    <div class="row-btns">
                        <input
                            type="text"
                            placeholder={move || i18n::t(&language.get(), "settings.engine_name")}
                            style="max-width:9rem"
                            prop:value=move || new_engine_name.get()
                            on:input=move |ev| new_engine_name.set(event_target_value(&ev))
                        />
                        <input
                            type="text"
                            placeholder="/path/to/engine"
                            prop:value=move || new_engine_path.get()
                            on:input=move |ev| new_engine_path.set(event_target_value(&ev))
                        />
                        <button on:click=add_engine>{move || i18n::t(&language.get(), "settings.add_engine")}</button>
                    </div>
                    <div class="row-btns">
                        <button on:click=move |_| persist_settings()>{move || i18n::t(&language.get(), "common.save")}</button>
                        <span class="status">{move || settings_status.get()}</span>
                    </div>
                </section>
            </div>

                <div class="settings-providers">
                    <h3>{move || i18n::t(&language.get(), "settings.providers")}</h3>
                    <div class="muted">
                        {move || i18n::t(&language.get(), "settings.providers_hint")}
                    </div>
                    <div class="muted">
                        {move || i18n::t(&language.get(), "settings.knightlm_hint")}
                    </div>
                    <ul class="provider-list">
                        {move || providers.get().into_iter().map(|provider| {
                            let language_now = language.get_untracked();
                            let id_remove = provider.id.clone();
                            let id_test = provider.id.clone();
                            let id_models = provider.id.clone();
                            let id_save = provider.id.clone();
                            let editing_this = editing.get().as_deref() == Some(provider.id.as_str());
                            let for_edit = provider.clone();
                            let key_state = key_state(&language_now, &provider);
                            let model_count = provider.models.len();
                            view! {
                                <li class="provider-row" data-provider=provider.id.clone()>
                                    <div class="provider-head">
                                        <strong>{provider.label.clone()}</strong>
                                        <span class="muted">{provider.base_url.clone()}</span>
                                    </div>
                                    <div class="provider-meta">
                                        <span class="provider-key muted">{key_state}</span>
                                        <span class="provider-models muted">{i18n::tn(&language_now, model_count, "settings.models_one", "settings.models_many", &[])}</span>
                                    </div>
                                    <div class="row-btns">
                                        <button class="provider-test" on:click=move |_| {
                                            let id = id_test.clone();
                                            provider_busy.update(|n| *n += 1);
                                            // Outlives the view: a write is finished even if the view closes.
                                            spawn_detached(async move {
                                                match api::test_provider(&id).await {
                                                    Ok(test) => provider_status.set(match test.error {
                                                        None => i18n::tf(&language.get_untracked(), "settings.provider_ok", &[
                                                            ("models", test.models.to_string()),
                                                            ("ms", test.latency_ms.to_string()),
                                                        ]),
                                                        // A typed error: a stable code and a sentence.
                                                        Some(error) => i18n::tf(&language.get_untracked(), "settings.provider_failed", &[
                                                            ("code", error.code),
                                                            ("message", error.message),
                                                        ]),
                                                    }),
                                                    Err(error) => provider_status.set(error),
                                                }
                                                provider_busy.update(|n| *n = n.saturating_sub(1));
                                            });
                                        }>{move || i18n::t(&language.get(), "settings.test")}</button>
                                        <button class="provider-refresh" on:click=move |_| {
                                            let id = id_models.clone();
                                            provider_write(async move { api::refresh_provider_models(&id).await }, provider_status, load_providers);
                                        }>{move || i18n::t(&language.get(), "settings.fetch_models")}</button>
                                        <button class="provider-delete" on:click=move |_| {
                                            let id = id_remove.clone();
                                            provider_write(async move { api::delete_provider(&id).await }, provider_status, load_providers);
                                        }>{move || i18n::t(&language.get(), "common.delete")}</button>
                                        <button class="provider-edit" aria-expanded=editing_this.to_string() on:click=move |_| {
                                            if editing.get_untracked().as_deref() == Some(for_edit.id.as_str()) {
                                                editing.set(None);
                                            } else {
                                                start_edit(&for_edit);
                                            }
                                        }>{move || i18n::t(&language.get(), "settings.edit_provider")}</button>
                                    </div>
                                    {editing_this.then(|| {
                                        let id_save = id_save.clone();
                                        view! {
                                            <div class="provider-edit-form">
                                                <label>
                                                    {move || i18n::t(&language.get(), "settings.provider_label")}
                                                    <input class="provider-edit-label" type="text"
                                                        prop:value=move || edit_label.get()
                                                        on:input=move |ev| edit_label.set(event_target_value(&ev)) />
                                                </label>
                                                <label>
                                                    {move || i18n::t(&language.get(), "settings.base_url")}
                                                    <input class="provider-edit-url" type="text"
                                                        prop:value=move || edit_url.get()
                                                        on:input=move |ev| edit_url.set(event_target_value(&ev)) />
                                                </label>
                                                <label>
                                                    {move || i18n::t(&language.get(), "settings.key_ref")}
                                                    <input class="provider-edit-key" type="text"
                                                        prop:value=move || edit_key.get()
                                                        prop:disabled=move || edit_clear_key.get()
                                                        on:input=move |ev| edit_key.set(event_target_value(&ev)) />
                                                </label>
                                                <label class="checkline">
                                                    <input class="provider-edit-clear" type="checkbox"
                                                        prop:checked=move || edit_clear_key.get()
                                                        on:change=move |ev| edit_clear_key.set(event_target_checked(&ev)) />
                                                    {move || i18n::t(&language.get(), "settings.clear_key")}
                                                </label>
                                                <div class="row-btns">
                                                    <button class="provider-edit-save" on:click=move |_| save_edit(id_save.clone())>
                                                        {move || i18n::t(&language.get(), "common.save")}
                                                    </button>
                                                    <button class="provider-edit-cancel" on:click=move |_| editing.set(None)>
                                                        {move || i18n::t(&language.get(), "common.cancel")}
                                                    </button>
                                                </div>
                                                <div class="status provider-edit-status" role="status">{move || edit_status.get()}</div>
                                            </div>
                                        }
                                    })}
                                    <div class="provider-model-list muted">
                                        {provider.models.iter().map(|model| {
                                            let caps = format!(
                                                "{}{}",
                                                if model.vision { " vision" } else { "" },
                                                model.context.map(|c| format!(" {c} ctx")).unwrap_or_default(),
                                            );
                                            view! { <span class="model-chip">{format!("{}{}", model.id, caps)}</span> }
                                        }).collect_view()}
                                    </div>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    <div class="provider-add">
                        <input
                            class="provider-label"
                            placeholder=move || i18n::t(&language.get(), "settings.provider_label")
                            prop:value=move || new_provider_label.get()
                            on:input=move |ev| new_provider_label.set(event_target_value(&ev))
                        />
                        <input
                            class="provider-url"
                            placeholder="http://127.0.0.1:11434/v1"
                            prop:value=move || new_provider_url.get()
                            on:input=move |ev| new_provider_url.set(event_target_value(&ev))
                        />
                        <input
                            class="provider-key-ref"
                            placeholder=move || i18n::t(&language.get(), "settings.key_ref")
                            prop:value=move || new_provider_key.get()
                            on:input=move |ev| new_provider_key.set(event_target_value(&ev))
                        />
                        <button class="provider-add-btn" on:click=move |_| {
                            let label = new_provider_label.get_untracked();
                            let url = new_provider_url.get_untracked();
                            let key = new_provider_key.get_untracked();
                            let key = if key.trim().is_empty() { None } else { Some(key) };
                            let add = async move {
                                api::add_provider(&label, &url, key.as_deref()).await?;
                                new_provider_label.set(String::new());
                                new_provider_url.set(String::new());
                                new_provider_key.set(String::new());
                                Ok(())
                            };
                            provider_write(add, provider_status, load_providers);
                        }>{move || i18n::t(&language.get(), "settings.add_provider")}</button>
                        <button class="provider-preset-knightlm" on:click=move |_| {
                            provider_write(api::add_provider_preset("knightlm"), provider_status, load_providers);
                        }>{move || i18n::t(&language.get(), "settings.add_knightlm")}</button>
                        <button class="provider-scan" on:click=move |_| scan_local()>
                            {move || i18n::t(&language.get(), "settings.scan_local")}
                        </button>
                    </div>
                    <ul class="local-endpoints">
                        {move || local_endpoints.get().into_iter().map(|endpoint| {
                            let class = if endpoint.responding { "local-endpoint found" } else { "local-endpoint" };
                            let label = endpoint.label.clone();
                            let url = endpoint.base_url.clone();
                            let add_label = endpoint.label.clone();
                            let add_url = endpoint.base_url.clone();
                            view! {
                                <li class=class>
                                    <span>{format!("{label} · {url}")}</span>
                                    {endpoint.responding.then(|| view! {
                                        <button class="local-add" on:click=move |_| {
                                            let label = add_label.clone();
                                            let url = add_url.clone();
                                            provider_write(async move { api::add_provider(&label, &url, None).await }, provider_status, load_providers);
                                        }>{move || i18n::t(&language.get(), "settings.add_provider")}</button>
                                    })}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    <div class="status">{move || provider_status.get()}</div>
                    <div class="status">{move || if provider_busy.get() > 0 { i18n::t(&language.get(), "settings.testing") } else { "" }}</div>
                </div>
                {mcp_settings(language, tasks)}
        </section>
    }
    .into_any()
}

/// The scopes MCP may be allowed to take without asking, in the order Settings
/// lists them, with the label of each.
const MCP_SCOPES: [(&str, &str); 3] = [
    ("board-write", "settings.mcp_scope_board"),
    ("study-content", "settings.mcp_scope_study"),
    ("destructive", "settings.mcp_scope_destructive"),
];

/// What a provider row says about its key. The server names the key's source
/// in English words; they are translated here.
fn key_state(language: &str, provider: &api::Provider) -> String {
    if provider.key_ref.is_none() {
        return i18n::t(language, "settings.no_key").to_string();
    }
    if !provider.key_resolves {
        let key = match provider.key_source.as_str() {
            "unusable" => "settings.key_unusable",
            _ => "settings.key_unresolved",
        };
        return i18n::t(language, key).to_string();
    }
    let source = match provider.key_source.as_str() {
        "Env" => "settings.key_from_env",
        "Keyring" => "settings.key_from_keyring",
        _ => return i18n::t(language, "settings.key_ok_plain").to_string(),
    };
    i18n::tf(
        language,
        "settings.key_ok",
        &[("source", i18n::t(language, source).to_string())],
    )
}

/// How an agent connects over MCP, the token it needs, and what it may do
/// without asking. Takes the page's `tasks`: it is drawn inside the page.
fn mcp_settings(language: RwSignal<String>, tasks: Tasks) -> impl IntoView {
    let config = RwSignal::new(None::<api::McpConfig>);
    let status = RwSignal::new(String::new());
    let show_token = RwSignal::new(false);
    // A scope write in flight, and a change it has not sent yet.
    let saving = StoredValue::new(false);
    let pending = StoredValue::new(false);
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    let load = move || {
        tasks.spawn(async move {
            match api::mcp_config().await {
                // A reply older than a scope write would undo the boxes; the
                // write reloads when it is done.
                Ok(_) if saving.get_value() => {}
                Ok(loaded) => config.set(Some(loaded)),
                Err(error) => status.set(error),
            }
        });
    };
    load();
    let rotate = move |_| {
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::rotate_mcp_token().await {
                Ok(token) => {
                    config.update(|config| {
                        if let Some(config) = config {
                            config.token = token;
                        }
                    });
                    status.set(
                        i18n::t(&language.get_untracked(), "settings.mcp_rotated").to_string(),
                    );
                }
                Err(error) => status.set(error),
            }
        });
    };
    // The boxes change at once and one write is in flight at a time, always
    // sending the boxes as they stand: a second tick before the first write
    // returns must not undo the first, and replies cannot land out of order.
    let set_scope = move |scope: &'static str, on: bool| {
        let Some(scope) = api::PermissionScope::parse(scope) else {
            return;
        };
        let mut loaded = false;
        config.update(|config| {
            if let Some(config) = config {
                config.auto_approve.retain(|granted| *granted != scope);
                if on {
                    config.auto_approve.push(scope);
                }
                loaded = true;
            }
        });
        // Not loaded yet: there is no stored list to change.
        if !loaded {
            return;
        }
        pending.set_value(true);
        if saving.get_value() {
            return;
        }
        saving.set_value(true);
        spawn_detached(async move {
            while pending.get_value() {
                pending.set_value(false);
                let scopes = config.with_untracked(|config| {
                    config.as_ref().map_or_else(Vec::new, |config| {
                        config
                            .auto_approve
                            .iter()
                            .map(|s| s.as_str().to_owned())
                            .collect()
                    })
                });
                match api::set_mcp_scopes(scopes).await {
                    Ok(_) => status
                        .set(i18n::t(&language.get_untracked(), "settings.mcp_saved").to_string()),
                    // The server names what it refused; the reload shows what is stored.
                    Err(error) => status.set(error),
                }
            }
            saving.set_value(false);
            load();
        });
    };
    let granted = move |scope: &str| {
        config.with(|config| {
            config
                .as_ref()
                .is_some_and(|config| config.auto_approve.iter().any(|s| s.as_str() == scope))
        })
    };
    view! {
        <div class="settings-mcp">
            <h3>{move || tr("settings.mcp")}</h3>
            <div class="muted">{move || tr("settings.mcp_hint")}</div>
            <label>
                {move || tr("settings.mcp_http")}
                <input class="mcp-http" type="text" readonly
                    prop:value=move || config.with(|c| c.as_ref().map(|c| c.http.clone()).unwrap_or_default()) />
            </label>
            {move || match config.with(|c| c.as_ref().map(|c| c.stdio.clone())) {
                None => ().into_any(),
                Some(Some(command)) => view! {
                    <label>
                        {move || tr("settings.mcp_stdio")}
                        <input class="mcp-stdio" type="text" readonly prop:value=command />
                    </label>
                }.into_any(),
                Some(None) => view! {
                    <div class="muted mcp-desktop">{move || tr("settings.mcp_desktop")}</div>
                }.into_any(),
            }}
            <label>
                {move || tr("settings.mcp_token")}
                <span class="row-btns">
                    <input class="mcp-token" readonly
                        type=move || if show_token.get() { "text" } else { "password" }
                        prop:value=move || config.with(|c| c.as_ref().map(|c| c.token.clone()).unwrap_or_default()) />
                    <button class="mcp-token-show" aria-pressed=move || show_token.get().to_string()
                        on:click=move |_| show_token.update(|shown| *shown = !*shown)>
                        {move || if show_token.get() { tr("settings.mcp_hide") } else { tr("settings.mcp_show") }}
                    </button>
                    <button class="mcp-rotate" on:click=rotate>{move || tr("settings.mcp_rotate")}</button>
                </span>
            </label>
            <fieldset class="mcp-scopes">
                <legend>{move || tr("settings.mcp_scopes")}</legend>
                {MCP_SCOPES
                    .into_iter()
                    .map(|(scope, label)| view! {
                        <label class="checkline">
                            <input class="mcp-scope" type="checkbox" data-scope=scope
                                prop:checked=move || granted(scope)
                                on:change=move |ev| set_scope(scope, event_target_checked(&ev)) />
                            {move || tr(label)}
                        </label>
                    })
                    .collect_view()}
            </fieldset>
            <div class="status mcp-status" role="status">{move || status.get()}</div>
        </div>
    }
}

/// The engine row the dialog shows after row `removed` goes: the same engine,
/// one row up if it was below, or none if it was the one removed.
fn dialog_after_removal(open: Option<usize>, removed: usize) -> Option<usize> {
    match open {
        Some(row) if row == removed => None,
        Some(row) if row > removed => Some(row - 1),
        other => other,
    }
}

/// A change to the provider list: afterwards the list is fetched again and the
/// status cleared, or the status says why it failed.
fn provider_write<T: 'static>(
    write: impl Future<Output = Result<T, String>> + 'static,
    provider_status: RwSignal<String>,
    load_providers: impl Fn() + 'static,
) {
    // Outlives the view: a write is finished even if the view closes.
    spawn_detached(async move {
        match write.await {
            Ok(_) => {
                provider_status.set(String::new());
                load_providers();
            }
            Err(error) => provider_status.set(error),
        }
    });
}

/// Highlight and arrow colours, each over the look's own until you change it.
fn board_colors(language: RwSignal<String>) -> impl IntoView {
    let chosen = RwSignal::new(crate::colors::saved());
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    view! {
        <p class="muted">{move || tr("colors.hint")}</p>
        <div class="color-grid">
            {crate::colors::CHOICES.iter().map(|choice| {
                let var = choice.var;
                let default = choice.default;
                let value = move || chosen.with(|c| c.get(var).cloned()).unwrap_or_else(|| default.to_owned());
                let changed = move || chosen.with(|c| c.contains_key(var));
                view! {
                    <label class="color-choice" data-color=var>
                        <input type="color" prop:value=value
                            on:input=move |ev| {
                                let hex = event_target_value(&ev);
                                crate::colors::set(var, Some(&hex));
                                chosen.set(crate::colors::saved());
                            } />
                        <span>{move || tr(choice.label)}</span>
                        <button type="button" class="link" hidden=move || !changed()
                            on:click=move |ev| {
                                ev.prevent_default();
                                crate::colors::set(var, None);
                                chosen.set(crate::colors::saved());
                            }>{move || tr("colors.reset")}</button>
                    </label>
                }
            }).collect_view()}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{dialog_after_removal, key_state};
    use crate::api::Provider;

    fn provider(key_ref: Option<&str>, key_resolves: bool, key_source: &str) -> Provider {
        Provider {
            id: "p".into(),
            label: "P".into(),
            kind: "openai".into(),
            base_url: "http://127.0.0.1:1".into(),
            key_ref: key_ref.map(str::to_owned),
            key_resolves,
            key_source: key_source.into(),
            models: Vec::new(),
            created: 0,
            updated: 0,
        }
    }

    #[test]
    fn a_key_state_is_told_in_the_chosen_language() {
        let cases = [
            (provider(None, false, "no reference"), "sin clave"),
            (
                provider(Some("K"), false, "unresolved"),
                "clave no encontrada",
            ),
            (
                provider(Some("K"), false, "unusable"),
                "referencia de clave no utilizable",
            ),
            (provider(Some("K"), true, "Env"), "clave correcta (entorno)"),
            (
                provider(Some("K"), true, "Keyring"),
                "clave correcta (llavero)",
            ),
        ];
        for (provider, spanish) in cases {
            assert_eq!(key_state("es", &provider), spanish);
        }
        assert_eq!(
            key_state("en", &provider(Some("K"), true, "Env")),
            "key ok (environment)"
        );
    }

    #[test]
    fn the_engine_dialog_stays_on_its_engine_when_a_row_goes() {
        assert_eq!(
            dialog_after_removal(Some(2), 0),
            Some(1),
            "a row above: follow it up"
        );
        assert_eq!(
            dialog_after_removal(Some(2), 3),
            Some(2),
            "a row below: unchanged"
        );
        assert_eq!(
            dialog_after_removal(Some(2), 2),
            None,
            "its own engine: closed"
        );
        assert_eq!(dialog_after_removal(None, 0), None);
    }
}
