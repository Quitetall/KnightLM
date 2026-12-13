//! The composer: the draft and what is attached to it, the `/` and `@`
//! palette, the model and temperature a turn is sent with, Send and Stop.

use leptos::prelude::*;
use rbc_wire::SendAiTurn;

use super::Chat;
use super::turn::Turn;
use crate::ai_api;
use crate::api;
use crate::i18n;
use crate::latest::spawn_detached;
use crate::views::{AnalysisState, AppState, SettingsState};
use std::cell::RefCell;
use std::rc::Rc;

/// A reference the model should see in the turn: a board, a study, a game, a
/// player. Nothing is uploaded; each is a label and a value the message
/// carries.
#[derive(Clone)]
struct Attachment {
    kind: String,
    label: String,
    value: String,
}

impl Attachment {
    fn new(kind: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            kind: kind.to_owned(),
            label: label.into(),
            value: value.into(),
        }
    }
}

/// What the palette under the composer offers; its name is the list's class.
#[derive(Clone, Copy)]
enum Palette {
    Slash,
    Mention,
}

impl Palette {
    fn class(self) -> &'static str {
        match self {
            Self::Slash => "slash",
            Self::Mention => "mention",
        }
    }
}

/// Slash commands are prompts the app ships, not model features: picking one
/// inserts text a person could have typed. Each is the command and the keys of
/// its description and its prompt.
const COMMANDS: [(&str, &str, &str); 5] = [
    (
        "/analyse",
        "assistant.cmd_analyse",
        "assistant.prompt_analyse",
    ),
    ("/plan", "assistant.cmd_plan", "assistant.prompt_plan"),
    (
        "/blunder",
        "assistant.cmd_blunder",
        "assistant.prompt_blunder",
    ),
    (
        "/explain",
        "assistant.cmd_explain",
        "assistant.prompt_explain",
    ),
    ("/drills", "assistant.cmd_drills", "assistant.prompt_drills"),
];

pub(super) fn composer(chat: Chat, turn: Turn, ctx: AppState) -> impl IntoView {
    let Chat {
        tasks,
        language,
        selected,
        turns,
        in_flight,
        error,
        ..
    } = chat;
    let AnalysisState { fen, .. } = ctx.analysis;
    let SettingsState {
        settings_loaded, ..
    } = ctx.settings;
    let draft = ctx.assistant.assistant_draft;
    let attachments = RwSignal::new(Vec::<Attachment>::new());
    let palette = RwSignal::new(None::<Palette>);
    let palette_index = RwSignal::new(0usize);
    let palette_items = RwSignal::new(Vec::<(String, String)>::new());
    let temperature = RwSignal::new(0.2f32);
    // Empty means "whatever the session is configured with".
    let model_override = RwSignal::new(String::new());
    // `provider:<id>` of a provider registered in Settings; empty is the Model URL.
    let provider = RwSignal::new(String::new());
    // Each registered provider: its reference, its label and its models.
    let registered = RwSignal::new(Vec::<(String, String, Vec<String>)>::new());
    let reference_source = RwSignal::new(Vec::<(String, String)>::new());
    // A turn is answered by LAMU when KnightLM is picked, by a registered
    // provider when one is picked, otherwise only through the Model URL.
    // Without any of them every send fails, so say so before it does.
    let no_model = move || {
        settings_loaded.get()
            && provider.with(String::is_empty)
            && !ctx.settings.chat_model_configured()
            && model_override.get() != rbc_wire::LAMU_KNIGHTLM_MODEL
    };

    tasks.spawn(async move {
        if let Ok(list) = api::list_providers().await {
            registered.set(
                list.into_iter()
                    .map(|row| {
                        let models = row.models.into_iter().map(|card| card.id).collect();
                        (format!("provider:{}", row.id), row.label, models)
                    })
                    .collect(),
            );
        }
    });
    // Picking a provider offers its first model unless one of its own is set.
    let pick_provider = move |reference: String| {
        let models = registered.with_untracked(|list| {
            list.iter()
                .find(|(key, ..)| *key == reference)
                .map(|(.., models)| models.clone())
                .unwrap_or_default()
        });
        let current = model_override.get_untracked();
        if reference.is_empty() {
            if current != rbc_wire::LAMU_KNIGHTLM_MODEL {
                model_override.set(String::new());
            }
        } else if !models.contains(&current) {
            model_override.set(models.first().cloned().unwrap_or_default());
        }
        provider.set(reference);
    };

    // The reference list behind `@`: studies and boards, read the first time a
    // draft mentions something, every workspace's boards at once. Each answer
    // updates the list as it lands, studies first, boards in workspace order.
    let references_asked = StoredValue::new(false);
    let load_references = move || {
        if references_asked.get_value() {
            return;
        }
        references_asked.set_value(true);
        type Refs = Vec<(String, String)>;
        let parts: Rc<RefCell<(Refs, Vec<Refs>)>> = Rc::default();
        let publish = move |parts: &Rc<RefCell<(Refs, Vec<Refs>)>>| {
            let (studies, boards) = &*parts.borrow();
            reference_source.set(
                studies
                    .iter()
                    .chain(boards.iter().flatten())
                    .cloned()
                    .collect(),
            );
        };
        let studies = parts.clone();
        tasks.spawn(async move {
            if let Ok(list) = api::list_studies().await {
                studies.borrow_mut().0 = list
                    .into_iter()
                    .map(|study| (format!("study:{}", study.id), study.title))
                    .collect();
                publish(&studies);
            }
        });
        tasks.spawn(async move {
            let Ok(workspaces) = api::list_workspaces().await else {
                return;
            };
            parts.borrow_mut().1 = vec![Vec::new(); workspaces.len()];
            for (slot, workspace) in workspaces.into_iter().enumerate() {
                let parts = parts.clone();
                tasks.spawn(async move {
                    if let Ok(boards) = api::list_boards(&workspace.id).await {
                        parts.borrow_mut().1[slot] = boards
                            .into_iter()
                            .map(|board| (format!("board:{}", board.id), board.title))
                            .collect();
                        publish(&parts);
                    }
                });
            }
        });
    };

    // Recompute the palette from what has just been typed.
    let refresh_palette = move |text: &str| {
        let trimmed = text.trim_start();
        if let Some(rest) = trimmed.strip_prefix('/').filter(|rest| !rest.contains(' ')) {
            let needle = rest.to_lowercase();
            let items: Vec<(String, String)> = COMMANDS
                .iter()
                .filter(|(command, ..)| command.trim_start_matches('/').starts_with(&needle))
                .map(|(command, description, _)| {
                    (
                        command.to_string(),
                        format!(
                            "{command} — {}",
                            i18n::t(&language.get_untracked(), description)
                        ),
                    )
                })
                .collect();
            if items.is_empty() {
                palette.set(None);
            } else {
                palette_items.set(items);
                palette_index.set(0);
                palette.set(Some(Palette::Slash));
            }
            return;
        }
        if let Some(at) = trimmed.rfind('@') {
            load_references();
            let needle = trimmed[at + 1..].to_lowercase();
            if !needle.contains(' ') {
                let items: Vec<(String, String)> = reference_source
                    .get_untracked()
                    .into_iter()
                    .filter(|(_, label)| label.to_lowercase().contains(&needle))
                    .take(8)
                    .collect();
                if !items.is_empty() {
                    palette_items.set(items);
                    palette_index.set(0);
                    palette.set(Some(Palette::Mention));
                    return;
                }
            }
        }
        palette.set(None);
    };

    // A person can type a mention before the reference requests finish. The
    // lists land one by one, so the entry a person has moved to stays
    // highlighted: otherwise Enter would attach whatever landed first.
    Effect::new(move |_| {
        reference_source.track();
        let text = draft.get_untracked();
        if text.contains('@') {
            let before = matches!(palette.get_untracked(), Some(Palette::Mention))
                .then(|| palette_items.get_untracked());
            let index = palette_index.get_untracked();
            refresh_palette(&text);
            if let Some(before) = before
                && matches!(palette.get_untracked(), Some(Palette::Mention))
            {
                palette_index.set(
                    palette_items.with_untracked(|after| still_highlighted(&before, index, after)),
                );
            }
        }
    });

    // Apply the highlighted entry: a command replaces the draft, a mention
    // becomes a chip and is removed from the text.
    let pick_palette = move |key: &str| {
        match palette.get_untracked() {
            Some(Palette::Slash) => {
                let addition = COMMANDS
                    .iter()
                    .find(|(command, ..)| *command == key)
                    .map_or("", |(.., prompt)| {
                        i18n::t(&language.get_untracked(), prompt)
                    });
                draft.set(addition.to_string());
            }
            Some(Palette::Mention) => {
                let label = palette_items
                    .get_untracked()
                    .into_iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, label)| label)
                    .unwrap_or_else(|| key.to_string());
                let (kind, id) = key.split_once(':').unwrap_or(("ref", key));
                attachments.update(|list| list.push(Attachment::new(kind, label, id)));
                // Drop the half-typed `@query` from the draft.
                let text = draft.get_untracked();
                if let Some(at) = text.rfind('@') {
                    draft.set(text[..at].trim_end().to_string());
                }
            }
            None => {}
        }
        palette.set(None);
    };

    // Sends the composer's draft, or `resend`: a stored message sent again as
    // it is, which already carries its attachments and leaves the draft alone.
    let send = move |resend: Option<String>| {
        let Some(id) = selected.get_untracked() else {
            error.set(i18n::t(&language.get_untracked(), "assistant.no_session").to_string());
            return;
        };
        let from_composer = resend.is_none();
        let mut message = resend
            .unwrap_or_else(|| draft.get_untracked())
            .trim()
            .to_owned();
        // Typed while this conversation's turn runs, a message goes to that
        // turn; a turn running elsewhere holds it until it ends.
        let steering = untrack(|| chat.sending_here());
        if message.is_empty() || (in_flight.with_untracked(Option::is_some) && !steering) {
            return;
        }
        if !steering
            && let Some(session) = untrack(|| chat.open_session())
            && let Some(ceiling) = session.token_budget.filter(|_| !session.has_budget())
        {
            error.set(i18n::tf(
                &language.get_untracked(),
                "assistant.ceiling_reached",
                &[
                    ("used", session.tokens_used.to_string()),
                    ("ceiling", ceiling.to_string()),
                ],
            ));
            return;
        }
        // Attachments travel in the message text, in a block the model can read
        // and a person can see in the transcript afterwards.
        let attached = attachments.get_untracked();
        if from_composer && !attached.is_empty() {
            let refs = attached
                .iter()
                .map(|Attachment { kind, label, value }| format!("- {kind}: {label} ({value})"))
                .collect::<Vec<_>>()
                .join("\n");
            message = format!("{message}\n\nContext:\n{refs}");
        }
        if steering {
            tasks.spawn(async move {
                match ai_api::steer_ai_turn(&id, &message).await {
                    Ok(()) => {
                        draft.set(String::new());
                        attachments.set(Vec::new());
                        turn.queue(message);
                    }
                    // The text stays in the box, to be sent on its own.
                    Err(_) => error.set(
                        i18n::t(&language.get_untracked(), "assistant.steer_failed").to_string(),
                    ),
                }
            });
            return;
        }
        let fen = fen.get_untracked();
        if from_composer {
            draft.set(String::new());
        }
        let model = model_override.get_untracked();
        let provider = provider.get_untracked();
        turn.send(
            id,
            SendAiTurn {
                message,
                fen: (!fen.trim().is_empty()).then_some(fen),
                depth: None,
                temperature: Some(temperature.get_untracked()),
                model: (!model.is_empty()).then_some(model),
                provider: (!provider.is_empty()).then_some(provider),
            },
        );
    };

    view! {
        // Attachments ride in the turn as references, so the model sees
        // what "this board" means without an upload step.
        <div class="composer-attach">
            <button
                class="attach-fen"
                on:click=move |_| {
                    // A FEN typed or pasted into the composer is the one the
                    // person means; the position on screen is the fallback.
                    let typed = draft.get_untracked();
                    let from_draft = typed
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .windows(4)
                        .find(|window| {
                            window[0].contains('/')
                                && matches!(window[1], "w" | "b")
                                && window[2].chars().all(|c| "KQkq-".contains(c))
                        })
                        .map(|window| window.join(" "));
                    let position = from_draft.filter(|fen| !fen.trim().is_empty()).or_else(|| {
                        let current = fen.get_untracked();
                        (!current.trim().is_empty()).then_some(current)
                    });
                    match position {
                        Some(position) => {
                            attachments.update(|list| {
                                list.push(Attachment::new("fen", "position", position));
                            });
                            draft.set(String::new());
                        }
                        None => error.set(
                            i18n::t(&language.get_untracked(), "assistant.no_position")
                                .to_string(),
                        ),
                    }
                }
            >
                {move || i18n::t(&language.get(), "assistant.attach_fen")}
            </button>
            <button
                class="attach-pgn"
                on:click=move |_| {
                    // The whole draft is taken as the game and removed from
                    // the question, so a pasted PGN does not become prose.
                    let text = draft.get_untracked();
                    if text.contains("[Event") || text.contains("1.") {
                        attachments.update(|list| {
                            let label = i18n::t(&language.get_untracked(), "assistant.pasted_game");
                            list.push(Attachment::new("pgn", label, text.clone()));
                        });
                        draft.set(String::new());
                    }
                }
            >
                {move || i18n::t(&language.get(), "assistant.attach_pgn")}
            </button>
            <input
                class="attach-image"
                type="file"
                accept="image/*"
                on:change=move |ev| {
                    let Some(files) = ev.target().and_then(|t| {
                        wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlInputElement>(t).ok()
                    }).and_then(|input| input.files()) else {
                        return;
                    };
                    let Some(file) = files.get(0) else {
                        return;
                    };
                    let name = file.name();
                    crate::model::read_file_as(&file, crate::model::ReadAs::DataUrl, move |data| {
                        let Some(data) = data else {
                            let _ = error.try_set(i18n::tf(
                                &language.get_untracked(),
                                "assistant.image_unreadable",
                                &[("name", name)],
                            ));
                            return;
                        };
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            match api::recognize_image(&data).await {
                                Ok(vision) => {
                                    attachments.update(|list| {
                                        list.push(Attachment::new(
                                            "position",
                                            i18n::tf(
                                                &language.get_untracked(),
                                                "assistant.from_image",
                                                &[("percent", format!("{:.0}", vision.confidence * 100.0))],
                                            ),
                                            vision.placement,
                                        ));
                                    });
                                }
                                Err(failure) => error.set(failure),
                            }
                        });
                    });
                }
            />
        </div>
        <div class="composer-chips">
            {move || attachments.get().into_iter().enumerate().map(|(index, Attachment { kind, label, .. })| {
                view! {
                    <span class="context-chip" data-kind=kind.clone()>
                        {format!("{kind}: {label}")}
                        <button
                            class="chip-remove"
                            aria-label=move || i18n::t(&language.get(), "assistant.remove_attachment")
                            on:click=move |_| attachments.update(|list| {
                                if index < list.len() { list.remove(index); }
                            })
                        >"×"</button>
                    </span>
                }
            }).collect_view()}
        </div>
        <div class="composer-palette-anchor">
            {move || palette.get().map(|kind| {
                let items = palette_items.get();
                let index = palette_index.get();
                view! {
                    <ul class=format!("composer-palette {}", kind.class()) role="listbox" id="composer-palette">
                        {items.into_iter().enumerate().map(|(i, (key, label))| {
                            let selected_class = if i == index { "item selected" } else { "item" };
                            view! {
                                <li class=selected_class role="option" aria-selected=if i == index { "true" } else { "false" }
                                    data-key=key.clone()
                                    on:click={
                                        let key = key.clone();
                                        move |_| pick_palette(&key)
                                    }
                                >{label}</li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any()
            })}
        </div>
        {move || no_model().then(|| view! {
            <div class="provider-missing" role="status">
                {move || i18n::t(&language.get(), "assistant.no_provider")}
            </div>
        })}
        <div class="chat-input">
            <textarea
                class="composer"
                role="combobox"
                aria-expanded=move || palette.get().is_some().to_string()
                aria-controls="composer-palette"
                aria-autocomplete="list"
                aria-label=move || i18n::t(&language.get(), "assistant.composer")
                placeholder=move || i18n::t(&language.get(), "assistant.placeholder")
                prop:value=move || draft.get()
                on:input=move |ev| {
                    let text = event_target_value(&ev);
                    draft.set(text.clone());
                    refresh_palette(&text);
                }
                on:keydown=move |ev| {
                    match ev.key().as_str() {
                        "Enter" if !ev.shift_key() => {
                            if palette.get_untracked().is_some() {
                                // Enter accepts the highlighted command
                                // rather than sending a half-typed one.
                                ev.prevent_default();
                                if let Some((key, _)) = palette_items
                                    .get_untracked()
                                    .get(palette_index.get_untracked())
                                    .cloned()
                                {
                                    pick_palette(&key);
                                }
                            } else {
                                ev.prevent_default();
                                send(None);
                            }
                        }
                        "Escape" => {
                            if palette.get_untracked().is_some() {
                                ev.prevent_default();
                                palette.set(None);
                            }
                        }
                        "ArrowDown" if palette.get_untracked().is_some() => {
                            ev.prevent_default();
                            let len = palette_items.get_untracked().len();
                            if len > 0 {
                                palette_index.update(|i| *i = (*i + 1) % len);
                            }
                        }
                        "ArrowUp" if palette.get_untracked().is_some() => {
                            ev.prevent_default();
                            let len = palette_items.get_untracked().len();
                            if len > 0 {
                                palette_index.update(|i| *i = (*i + len - 1) % len);
                            }
                        }
                        _ => {}
                    }
                }
            ></textarea>
            <button
                class="composer-send"
                disabled=move || selected.get().is_none()
                on:click=move |_| {
                    // Stop always stops the running turn, whichever
                    // session is on screen.
                    if let Some(id) = in_flight.get_untracked() {
                        // Ask the server to stop the turn; the
                        // stream closes when the turn reports done.
                        // Outlives the view: a write is finished even if the view closes.
                        spawn_detached(async move {
                            if let Err(error_text) = ai_api::cancel_ai_turn(&id).await {
                                let _ = error.try_set(error_text);
                            }
                        });
                    } else {
                        send(None);
                    }
                }
            >
                {move || if in_flight.with(Option::is_some) {
                    i18n::t(&language.get(), "assistant.stop")
                } else {
                    i18n::t(&language.get(), "assistant.send")
                }}
            </button>
            {move || chat.sending_here().then(|| view! {
                <button
                    type="button"
                    class="composer-steer"
                    disabled=move || draft.with(|text| text.trim().is_empty())
                    on:click=move |_| send(None)
                >
                    {move || i18n::t(&language.get(), "assistant.steer")}
                </button>
            })}
        </div>
        <div class="composer-controls">
            <label class="composer-provider">
                {move || i18n::t(&language.get(), "assistant.provider")}
                <select
                    class="model-provider"
                    disabled=move || in_flight.with(Option::is_some)
                    on:change=move |ev| pick_provider(event_target_value(&ev))
                >
                    <option value="" prop:selected=move || provider.with(String::is_empty)>
                        {move || i18n::t(&language.get(), "assistant.provider_default")}
                    </option>
                    {move || registered.get().into_iter().map(|(reference, label, _)| {
                        let chosen = reference.clone();
                        view! {
                            <option value=reference prop:selected=move || provider.get() == chosen>{label}</option>
                        }
                    }).collect_view()}
                </select>
            </label>
            <label class="composer-model">
                {move || i18n::t(&language.get(), "assistant.model")}
                <input
                    class="model-override"
                    list="assistant-models"
                    placeholder=move || i18n::t(&language.get(), "assistant.model_auto")
                    prop:value=move || model_override.get()
                    on:input=move |ev| model_override.set(event_target_value(&ev))
                />
                <datalist id="assistant-models">
                    {move || {
                        let chosen = provider.get();
                        registered.with(|list| {
                            list.iter()
                                .find(|(reference, ..)| *reference == chosen)
                                .map(|(.., models)| models.clone())
                                .unwrap_or_default()
                        })
                        .into_iter()
                        .map(|model| view! { <option value=model></option> })
                        .collect_view()
                    }}
                </datalist>
            </label>
            <button type="button" class="composer-knightlm"
                aria-pressed=move || if model_override.get() == rbc_wire::LAMU_KNIGHTLM_MODEL { "true" } else { "false" }
                disabled=move || in_flight.with(Option::is_some)
                on:click=move |_| {
                    provider.set(String::new());
                    model_override.set(rbc_wire::LAMU_KNIGHTLM_MODEL.into());
                }>
                "KnightLM (LAMU)"
            </button>
            <button type="button" class="composer-play"
                on:click=move |_| crate::handlers::switch_tab(ctx)(crate::model::Tab::Play)>
                {move || i18n::t(&language.get(), "play.from_assistant")}
            </button>
            <label class="composer-temperature">
                {move || i18n::t(&language.get(), "assistant.temperature")}
                <input
                    class="temperature"
                    type="range"
                    min="0" max="2" step="0.1"
                    prop:value=move || temperature.get().to_string()
                    on:input=move |ev| {
                        if let Ok(value) = event_target_value(&ev).parse::<f32>() {
                            temperature.set(value);
                        }
                    }
                />
                <output class="temperature-value">{move || format!("{:.1}", temperature.get())}</output>
            </label>
            <button
                class="composer-regenerate"
                disabled=move || in_flight.with(Option::is_some) || selected.get().is_none()
                on:click=move |_| {
                    // Regenerate asks the last question again; the previous
                    // answer stays in the transcript.
                    let question = turns.with_untracked(|list| last_question(list));
                    if let Some(content) = question {
                        send(Some(content));
                    }
                }
            >
                {move || i18n::t(&language.get(), "assistant.regenerate")}
            </button>
        </div>
        {budget(chat)}
        <div class="muted">
            {move || i18n::t(&language.get(), "assistant.composer_hint")}
        </div>
    }
}

/// What the conversation has spent, and the ceiling a person can set on it.
fn budget(chat: Chat) -> impl IntoView {
    let Chat {
        language, error, ..
    } = chat;
    let ceiling_text = RwSignal::new(String::new());
    // The field follows the conversation on screen and its stored ceiling, not
    // every refresh of what it spent, which would wipe a ceiling being typed.
    let stored = Memo::new(move |_| {
        (
            chat.selected.get(),
            chat.open_session().and_then(|session| session.token_budget),
        )
    });
    Effect::new(move |_| {
        let (_, ceiling) = stored.get();
        ceiling_text.set(ceiling.map(|tokens| tokens.to_string()).unwrap_or_default());
    });
    let save = move |tokens: Option<i64>| {
        let Some(id) = chat.selected.get_untracked() else {
            return;
        };
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match ai_api::set_ai_budget(&id, tokens).await {
                Ok(session) => {
                    let _ = error.try_set(String::new());
                    chat.update_session(session);
                }
                Err(failure) => {
                    let _ = error.try_set(failure);
                }
            }
        });
    };
    let set_ceiling = move || match ceiling_text.get_untracked().trim().parse::<i64>() {
        Ok(tokens) if tokens > 0 => save(Some(tokens)),
        _ => error.set(i18n::t(&language.get_untracked(), "assistant.ceiling_invalid").to_owned()),
    };
    view! {
        {move || chat.open_session().map(|session| {
            let used = session.tokens_used.to_string();
            let shown = match session.token_budget {
                Some(ceiling) => i18n::tf(
                    &language.get(),
                    "assistant.tokens_of",
                    &[("used", used), ("ceiling", ceiling.to_string())],
                ),
                None => i18n::tf(&language.get(), "assistant.tokens_used", &[("used", used)]),
            };
            let capped = session.token_budget.is_some();
            view! {
                <div class="composer-budget" style="display:flex;gap:.4rem;align-items:center;flex-wrap:wrap;">
                    <span class="muted token-used">{shown}</span>
                    <label class="token-ceiling">
                        {move || i18n::t(&language.get(), "assistant.ceiling")}
                        <input
                            class="ceiling-input"
                            type="number"
                            min="1"
                            step="1"
                            prop:value=move || ceiling_text.get()
                            on:input=move |ev| ceiling_text.set(event_target_value(&ev))
                        />
                    </label>
                    <button
                        class="ceiling-set"
                        on:click=move |_| set_ceiling()
                    >
                        {move || i18n::t(&language.get(), "assistant.ceiling_set")}
                    </button>
                    <button class="ceiling-clear" disabled=!capped on:click=move |_| save(None)>
                        {move || i18n::t(&language.get(), "assistant.ceiling_clear")}
                    </button>
                </div>
            }
        })}
    }
}

/// The last question asked. A message steered into a running turn is stored
/// as a user turn right after the question it qualified; asking it alone
/// would drop that question.
/// Where the entry highlighted at `index` of `before` sits in `after`, or the
/// first entry when it is gone.
fn still_highlighted(
    before: &[(String, String)],
    index: usize,
    after: &[(String, String)],
) -> usize {
    before
        .get(index)
        .and_then(|(key, _)| after.iter().position(|(k, _)| k == key))
        .unwrap_or(0)
}

fn last_question(turns: &[rbc_wire::AiTurn]) -> Option<String> {
    let last = turns.iter().rposition(|turn| turn.role == "user")?;
    let first = turns[..last]
        .iter()
        .rposition(|turn| turn.role != "user")
        .map_or(0, |before| before + 1);
    Some(turns[first].content.clone())
}

#[cfg(test)]
mod tests {
    use super::{last_question, still_highlighted};

    #[test]
    fn a_reference_list_landing_keeps_the_highlighted_entry() {
        let entry = |key: &str| (key.to_owned(), key.to_owned());
        let before = [entry("study:1"), entry("board:a"), entry("board:b")];
        // Another workspace's boards land ahead of the highlighted one.
        let after = [
            entry("study:1"),
            entry("board:z"),
            entry("board:a"),
            entry("board:b"),
        ];
        assert_eq!(still_highlighted(&before, 2, &after), 3);
        assert_eq!(still_highlighted(&before, 0, &after), 0);
        // Filtered away, or nothing was highlighted: back to the first.
        assert_eq!(still_highlighted(&before, 1, &[entry("board:b")]), 0);
        assert_eq!(still_highlighted(&[], 0, &after), 0);
    }

    fn turn(role: &str, content: &str) -> rbc_wire::AiTurn {
        rbc_wire::AiTurn {
            role: role.into(),
            content: content.into(),
            ..Default::default()
        }
    }

    #[test]
    fn regenerate_asks_the_question_not_the_steer_that_followed_it() {
        let steered = [
            turn("user", "hello"),
            turn("assistant", "hi"),
            turn("user", "steer the board list"),
            turn("user", "only the Najdorf"),
            turn("assistant", "the Najdorf it is"),
        ];
        assert_eq!(
            last_question(&steered).as_deref(),
            Some("steer the board list")
        );
        let plain = [
            turn("user", "hello"),
            turn("assistant", "hi"),
            turn("user", "again"),
        ];
        assert_eq!(last_question(&plain).as_deref(), Some("again"));
        assert_eq!(last_question(&[turn("assistant", "hi")]), None);
    }
}
