//! Import a study, under the list: a `.rbcstudy` file, a PGN file, or PGN
//! pasted in, with an optional title. The new study opens, and the panel says
//! what came in.

use crate::latest::spawn_detached;
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::JsCast;

use super::Page;
use crate::api::{self, StudyImported};
use crate::i18n;
use crate::model::{ReadAs, read_file_as};

/// What a file or a paste is sent as.
#[derive(Debug, PartialEq)]
enum Import {
    Bundle(Value),
    Pgn(String),
}

/// A JSON object is a `.rbcstudy` bundle, retitled when a title is given;
/// anything else is PGN. A file named `.rbcstudy` that is not JSON is
/// refused here rather than read as PGN.
fn import_of(name: &str, text: String, title: &str) -> Option<Import> {
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(mut bundle)) => {
            if !title.trim().is_empty() {
                bundle.insert("title".into(), Value::from(title.trim()));
            }
            Some(Import::Bundle(Value::Object(bundle)))
        }
        _ if name.to_lowercase().ends_with(".rbcstudy") => None,
        _ => Some(Import::Pgn(text)),
    }
}

pub(super) fn panel(page: Page) -> impl IntoView {
    let study_id = page.study_id;
    let language = page.ctx.settings.language;
    let t = move |key: &'static str| page.t(key);
    let title = RwSignal::new(String::new());
    let pasted = RwSignal::new(String::new());
    let report = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let file_input = NodeRef::<leptos::html::Input>::new();

    let done = move |answer: Result<StudyImported, String>| {
        busy.set(false);
        let lang = language.get_untracked();
        match answer {
            Ok(made) => {
                let mut text = i18n::tf(
                    &lang,
                    "study.imported",
                    &[
                        ("title", made.title),
                        ("chapters", made.chapters.to_string()),
                        ("boards", made.boards.to_string()),
                    ],
                );
                if !made.unknown_fields.is_empty() {
                    let fields = made.unknown_fields.join(", ");
                    text.push(' ');
                    text.push_str(&i18n::tf(
                        &lang,
                        "study.import_unknown",
                        &[("fields", fields)],
                    ));
                }
                report.set(text);
                title.set(String::new());
                study_id.set(Some(made.study_id));
                page.reload_studies();
            }
            Err(error) => report.set(error),
        }
    };
    let send = move |name: String, text: String| {
        let named = title.get_untracked();
        let Some(import) = import_of(&name, text, &named) else {
            report.set(i18n::tf(
                &language.get_untracked(),
                "study.import_unreadable",
                &[("name", name)],
            ));
            return;
        };
        busy.set(true);
        report.set(String::new());
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let named = named.trim();
            let title = (!named.is_empty()).then_some(named);
            done(match import {
                Import::Bundle(bundle) => api::import_study_bundle(&bundle).await,
                Import::Pgn(pgn) => api::import_study_pgn(&pgn, title).await,
            });
        });
    };
    let on_file = move |event: leptos::ev::Event| {
        let Some(input) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        // The same file picked again is a new import.
        input.set_value("");
        let name = file.name();
        read_file_as(&file, ReadAs::Text, move |text| match text {
            Some(text) => send(name, text),
            None => report.set(i18n::tf(
                &language.get_untracked(),
                "status.file_unreadable",
                &[("name", name)],
            )),
        });
    };

    view! {
        <details class="study-import lib-tools">
            <summary>{move || t("study.import")}</summary>
            <label class="study-import-field">
                {move || t("study.import_title")}
                <input
                    class="study-import-title"
                    prop:value=move || title.get()
                    on:input=move |event| title.set(event_target_value(&event))
                />
            </label>
            <button
                type="button"
                class="study-import-file"
                disabled=move || busy.get()
                on:click=move |_| {
                    if let Some(input) = file_input.get_untracked() {
                        input.click();
                    }
                }
            >{move || t("study.import_file")}</button>
            <input
                class="study-import-input"
                type="file"
                accept=".rbcstudy,.pgn,.json,.txt,application/json,application/x-chess-pgn,text/plain"
                hidden=true
                node_ref=file_input
                on:change=on_file
            />
            <label class="study-import-field">
                {move || t("study.import_paste")}
                <textarea
                    class="study-import-pgn"
                    rows="4"
                    prop:value=move || pasted.get()
                    on:input=move |event| pasted.set(event_target_value(&event))
                ></textarea>
            </label>
            <button
                type="button"
                class="study-import-paste"
                disabled=move || busy.get() || pasted.with(|text| text.trim().is_empty())
                on:click=move |_| {
                    let text = pasted.get_untracked();
                    pasted.set(String::new());
                    send(String::new(), text);
                }
            >{move || t("study.import_pasted")}</button>
            <p class="study-import-result muted" aria-live="polite">{move || report.get()}</p>
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_json_object_is_a_bundle_and_anything_else_pgn() {
        let bundle = r#"{"schema":"rbc-study/1","title":"Old","chapters":[]}"#;
        assert_eq!(
            import_of("x.rbcstudy", bundle.into(), " New "),
            Some(Import::Bundle(
                json!({"schema":"rbc-study/1","title":"New","chapters":[]})
            ))
        );
        assert_eq!(
            import_of("x.json", bundle.into(), ""),
            Some(Import::Bundle(serde_json::from_str(bundle).unwrap()))
        );
        let pgn = "[Event \"A\"]\n\n1. e4 e5 *";
        assert_eq!(
            import_of("lichess.pgn", pgn.into(), "T"),
            Some(Import::Pgn(pgn.into()))
        );
        assert_eq!(
            import_of("", "1. e4".into(), ""),
            Some(Import::Pgn("1. e4".into()))
        );
        assert_eq!(import_of("broken.RBCSTUDY", "{not json".into(), ""), None);
    }
}
