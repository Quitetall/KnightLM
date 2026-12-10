//! The command bar (`/` or Ctrl+K): go to a page, run an action, or type a move
//! (`Nf3`, `e2e4`) on the Analysis board. And the `?` sheet of keyboard shortcuts.

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::i18n;
use crate::model::Tab;
use crate::views::AppCtx;
use crate::views::AppState;

/// One thing the command bar can do.
#[derive(Clone)]
enum Action {
    Go(Tab),
    NewTab,
    CloseTab,
    Shortcuts,
    Look(&'static str),
    TextMode(bool),
    Move(String),
}

#[derive(Clone)]
struct Item {
    label: String,
    hint: String,
    action: Action,
}

/// How well `query` matches `label`: prefix, then word start, then substring,
/// then letters in order. `None` when it does not match at all.
pub fn score(label: &str, query: &str) -> Option<u32> {
    let label = label.to_lowercase();
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    if label.starts_with(&query) {
        return Some(400 - label.len().min(100) as u32);
    }
    if label.split([' ', ':']).any(|w| w.starts_with(&query)) {
        return Some(300 - label.len().min(100) as u32);
    }
    if label.contains(&query) {
        return Some(200 - label.len().min(100) as u32);
    }
    let mut chars = label.chars();
    query
        .chars()
        .all(|q| chars.any(|c| c == q))
        .then(|| 100 - label.len().min(99) as u32)
}

const PAGES: [Tab; 17] = [
    Tab::Home,
    Tab::Play,
    Tab::Train,
    Tab::Workbench,
    Tab::Analysis,
    Tab::Review,
    Tab::Database,
    Tab::Puzzles,
    Tab::Openings,
    Tab::Study,
    Tab::Practice,
    Tab::Engines,
    Tab::Tournaments,
    Tab::Assistant,
    Tab::Compare,
    Tab::Stats,
    Tab::Settings,
];

fn items(ctx: AppCtx, query: &str) -> Vec<Item> {
    let lang = ctx.state.language.get_untracked();
    let t = |k: &str| i18n::t(&lang, k).to_string();
    let go = t("cmd.go");
    let mut all: Vec<Item> = PAGES
        .iter()
        .map(|&tab| Item {
            label: t(tab.label()),
            hint: go.clone(),
            action: Action::Go(tab),
        })
        .collect();
    let act = t("cmd.action");
    all.push(Item {
        label: t("ws.new_tab"),
        hint: "Ctrl T".into(),
        action: Action::NewTab,
    });
    if ctx.state.active_ws.get_untracked() != 0 {
        all.push(Item {
            label: t("cmd.close_tab"),
            hint: "Ctrl W".into(),
            action: Action::CloseTab,
        });
    }
    all.push(Item {
        label: t("cmd.shortcuts"),
        hint: "?".into(),
        action: Action::Shortcuts,
    });
    let text_on = crate::views::text_mode::on().get_untracked();
    all.push(Item {
        label: t(if text_on { "text.off" } else { "text.on" }),
        hint: act.clone(),
        action: Action::TextMode(!text_on),
    });
    for look in crate::look::LOOKS {
        all.push(Item {
            label: format!("{}: {}", t("settings.look"), t(&format!("look.{look}"))),
            hint: act.clone(),
            action: Action::Look(look),
        });
    }
    let mut ranked: Vec<(u32, Item)> = all
        .into_iter()
        .filter_map(|item| score(&item.label, query).map(|s| (s, item)))
        .collect();
    ranked.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    let mut out: Vec<Item> = ranked.into_iter().map(|(_, item)| item).take(8).collect();
    // A move on the Analysis board goes first when the text is one.
    let state = ctx.state;
    if state.tab.get_untracked() == Tab::Analysis && !state.vs_engine.get_untracked() {
        let pos = ctx.analysis_position.get_untracked();
        if brick_chess::move_text::parse_move_text(&pos.fen, &pos.variant, query).is_some() {
            out.insert(
                0,
                Item {
                    label: i18n::tf(&lang, "cmd.play", &[("move", query.trim().to_string())]),
                    hint: t("nav.analysis"),
                    action: Action::Move(query.trim().to_string()),
                },
            );
        }
    }
    out
}

fn run(ctx: AppCtx, action: Action) {
    let state = ctx.state;
    match action {
        Action::Go(tab) => ctx.switch_tab.run(tab),
        Action::NewTab => crate::handlers::new_blank_tab(state)(),
        Action::CloseTab => {
            let key = state.active_ws.get_untracked();
            if key != 0 {
                crate::handlers::request_close(state)(key);
            }
        }
        Action::Shortcuts => state.keys_open.set(true),
        Action::TextMode(enabled) => {
            crate::views::text_mode::set(enabled);
            if enabled {
                ctx.switch_tab.run(Tab::Analysis);
            }
        }
        Action::Look(look) => {
            state.ui_look.set(look.to_string());
            // Outlives the view: a write is finished even if the view closes.
            spawn_local(async move {
                if let Err(error) = crate::api::save_ui_look(look).await {
                    state.status.set(error);
                }
            });
        }
        Action::Move(text) => {
            let pos = ctx.analysis_position.get_untracked();
            if let Some(uci) =
                brick_chess::move_text::parse_move_text(&pos.fen, &pos.variant, &text)
            {
                let seq = state.play_seq.get_untracked() + 1;
                state.play_seq.set(seq);
                state.play_uci.set(Some((seq, uci)));
            }
        }
    }
}

/// The command bar overlay.
pub fn command_bar(ctx: AppCtx) -> impl IntoView {
    let AppState {
        palette_open,
        language,
        ..
    } = ctx.state;
    let query = RwSignal::new(String::new());
    let selected = RwSignal::new(0usize);
    let input_ref = NodeRef::<leptos::html::Input>::new();
    let results = Memo::new(move |_| {
        palette_open.track();
        let q = query.get();
        items(ctx, &q)
            .into_iter()
            .map(|i| (i.label, i.hint))
            .collect::<Vec<_>>()
    });
    Effect::new(move |_| {
        if palette_open.get() {
            query.set(String::new());
            selected.set(0);
            Timeout::new(0, move || {
                if let Some(input) = input_ref.get_untracked() {
                    let _ = input.focus();
                }
            })
            .forget();
        }
    });
    let choose = move |index: usize| {
        let picked = items(ctx, &query.get_untracked()).into_iter().nth(index);
        palette_open.set(false);
        if let Some(item) = picked {
            run(ctx, item.action);
        }
    };
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    move || {
        palette_open.get().then(|| {
            view! {
                <div class="scrim" on:click=move |_| palette_open.set(false)>
                    <div
                        class="palette"
                        role="dialog"
                        aria-modal="true"
                        aria-label=move || tr("cmd.label")
                        on:click=move |ev| ev.stop_propagation()
                    >
                        <input
                            node_ref=input_ref
                            type="text"
                            class="palette-input"
                            role="combobox"
                            aria-expanded="true"
                            aria-controls="palette-results"
                            aria-activedescendant=move || format!("palette-opt-{}", selected.get())
                            autocomplete="off"
                            spellcheck="false"
                            placeholder=move || tr("cmd.placeholder")
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                query.set(event_target_value(&ev));
                                selected.set(0);
                            }
                            on:keydown=move |ev| {
                                let n = results.with_untracked(|r| r.len());
                                match ev.key().as_str() {
                                    "ArrowDown" if n > 0 => {
                                        ev.prevent_default();
                                        selected.update(|s| *s = (*s + 1) % n);
                                    }
                                    "ArrowUp" if n > 0 => {
                                        ev.prevent_default();
                                        selected.update(|s| *s = (*s + n - 1) % n);
                                    }
                                    "Enter" => {
                                        ev.prevent_default();
                                        choose(selected.get_untracked());
                                    }
                                    "Escape" => {
                                        ev.prevent_default();
                                        palette_open.set(false);
                                    }
                                    _ => {}
                                }
                            }
                        />
                        <ul class="palette-results" id="palette-results" role="listbox">
                            {move || {
                                let list = results.get();
                                if list.is_empty() {
                                    return view! { <li class="palette-empty">{move || tr("cmd.none")}</li> }.into_any();
                                }
                                list.into_iter()
                                    .enumerate()
                                    .map(|(i, (label, hint))| {
                                        view! {
                                            <li
                                                id=format!("palette-opt-{i}")
                                                role="option"
                                                class=move || if selected.get() == i { "palette-item on" } else { "palette-item" }
                                                aria-selected=move || (selected.get() == i).to_string()
                                                on:mousemove=move |_| if selected.get_untracked() != i { selected.set(i) }
                                                on:click=move |_| choose(i)
                                            >
                                                <span>{label}</span>
                                                <kbd>{hint}</kbd>
                                            </li>
                                        }
                                    })
                                    .collect_view()
                                    .into_any()
                            }}
                        </ul>
                    </div>
                </div>
            }
        })
    }
}

/// The `?` sheet: every shortcut, the board ones as the user bound them.
pub fn shortcut_sheet(ctx: AppCtx) -> impl IntoView {
    let AppState {
        keys_open,
        keybinds,
        language,
        ..
    } = ctx.state;
    let tr = move |key: &'static str| i18n::t(&language.get(), key);
    let close_ref = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        if keys_open.get() {
            Timeout::new(0, move || {
                if let Some(b) = close_ref.get_untracked() {
                    let _ = b.focus();
                }
            })
            .forget();
        }
    });
    move || {
        keys_open.get().then(|| {
            let kb = keybinds.get();
            let key_name = |k: &str| match k {
                "ArrowLeft" => "←".to_string(),
                "ArrowRight" => "→".to_string(),
                "ArrowUp" => "↑".to_string(),
                "ArrowDown" => "↓".to_string(),
                other => other.to_uppercase(),
            };
            let rows: Vec<(String, &'static str)> = vec![
                ("/  ·  Ctrl K".into(), "keys.command"),
                ("?".into(), "keys.sheet"),
                (format!("{}  {}", key_name(&kb.previous), key_name(&kb.next)), "keys.step"),
                (format!("{}  {}", key_name(&kb.start), key_name(&kb.end)), "keys.ends"),
                (key_name(&kb.flip), "keys.flip"),
                ("Ctrl T  ·  Alt T".into(), "keys.new_tab"),
                ("Ctrl W  ·  Alt W".into(), "keys.close_tab"),
                ("Ctrl Tab  ·  Ctrl Shift Tab".into(), "keys.cycle"),
                ("Ctrl 1–9  ·  Alt 1–9".into(), "keys.position"),
                ("F2".into(), "keys.rename"),
                ("Esc".into(), "keys.escape"),
            ];
            view! {
                <div class="scrim" on:click=move |_| keys_open.set(false)>
                    <div
                        class="dialog keys"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="keys-h"
                        on:click=move |ev| ev.stop_propagation()
                        on:keydown=move |ev| if ev.key() == "Escape" { keys_open.set(false); }
                    >
                        <div class="dialog-head">
                            <h2 id="keys-h">{move || tr("keys.title")}</h2>
                            <button class="btn" node_ref=close_ref on:click=move |_| keys_open.set(false)>
                                {move || tr("common.close")}
                            </button>
                        </div>
                        <dl>
                            {rows
                                .into_iter()
                                .map(|(keys, what)| view! { <dt><kbd>{keys}</kbd></dt><dd>{move || tr(what)}</dd> })
                                .collect_view()}
                        </dl>
                        <p class="muted">{move || tr("keys.mouse")}</p>
                    </div>
                </div>
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn ranks_prefix_over_word_over_substring_over_letters() {
        let prefix = score("Puzzles", "puz").unwrap();
        let word = score("Close tab", "tab").unwrap();
        let sub = score("Openings", "ning").unwrap();
        let letters = score("Settings", "stg").unwrap();
        assert!(prefix > word && word > sub && sub > letters);
        assert_eq!(score("Home", "xyz"), None);
        assert_eq!(score("Home", ""), Some(0));
    }
}
