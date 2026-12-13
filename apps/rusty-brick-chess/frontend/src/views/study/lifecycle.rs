//! The open study's lifecycle, under its title: lock it, copy it, reopen it,
//! save it to a file, delete it, see where a draft came from, and start a
//! draft from any version it has published.

use crate::latest::{Latest, spawn_detached};
use leptos::prelude::*;
use serde_json::Value;

use super::{Page, open_in};
use crate::api::{self, StudyVersionSummary};
use crate::i18n;

/// Where a draft came from, as its metadata records it.
#[derive(Debug, PartialEq)]
enum Origin {
    Branched { study: String, version: i64 },
    Copied { study: String },
}

/// A copy keeps its source's metadata and adds `copied_from` on top, so a copy
/// of a branched draft carries both keys: the copy is the nearer parent.
fn origin(metadata_json: &str) -> Option<Origin> {
    let metadata: Value = serde_json::from_str(metadata_json).ok()?;
    if let Some(study) = metadata.get("copied_from") {
        return Some(Origin::Copied {
            study: study.as_str()?.to_owned(),
        });
    }
    let from = metadata.get("branched_from")?;
    Some(Origin::Branched {
        study: from.get("study_id")?.as_str()?.to_owned(),
        version: from.get("version")?.as_i64()?,
    })
}

/// A file name for the study's title: letters, digits, spaces, dashes and
/// underscores kept, anything else (a slash, a colon) made an underscore.
fn file_name(title: &str, extension: &str) -> String {
    let stem: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if stem.trim().is_empty() {
        "study"
    } else {
        stem.trim()
    };
    format!("{stem}.{extension}")
}

pub(super) fn bar(page: Page, study_id: String, published: bool) -> impl IntoView {
    let Page {
        tasks,
        studies,
        study_id: open_id,
        locked,
        ..
    } = page;
    let message = page.ctx.shell.status;
    let language = page.ctx.settings.language;
    let t = move |key: &'static str| page.t(key);
    let title = page.field(|study| study.title.clone());
    let metadata = page.field(|study| study.metadata_json.clone());
    let current_version = page.field(|study| study.current_version);

    // The versions are read again whenever the study publishes one.
    let versions = RwSignal::new(Vec::<StudyVersionSummary>::new());
    let versions_load = Latest::new();
    let id_for_versions = study_id.clone();
    Effect::new(move |_| {
        current_version.track();
        let ticket = versions_load.ticket();
        let id = id_for_versions.clone();
        tasks.spawn(async move {
            let answer = api::study_versions(&id).await;
            if !ticket.current() {
                return;
            }
            match answer {
                Ok(list) => versions.set(list),
                Err(error) => message.set(error),
            }
        });
    });

    let named = move |key: &'static str, title: String| {
        i18n::tf(&language.get_untracked(), key, &[("title", title)])
    };

    let lock_id = study_id.clone();
    let toggle_lock = move |_| {
        let id = lock_id.clone();
        let lock = !locked.get_untracked();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::lock_study(&id, lock).await {
                Ok(updated) => page.adopt(updated),
                Err(error) => message.set(error),
            }
        });
    };
    let reopen_id = study_id.clone();
    let reopen = move |_| {
        let id = reopen_id.clone();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::reopen_study(&id).await {
                Ok(updated) => page.adopt(updated),
                Err(error) => message.set(error),
            }
        });
    };
    let export_id = study_id.clone();
    let export = move |pgn: bool| {
        let id = export_id.clone();
        let name = file_name(&title.get_untracked(), if pgn { "pgn" } else { "rbcstudy" });
        tasks.spawn(async move {
            let answer = if pgn {
                api::study_pgn(&id).await
            } else {
                api::study_bundle(&id).await
            };
            match answer {
                Ok(text) => crate::model::download(&name, &text),
                Err(error) => message.set(error),
            }
        });
    };
    let export_pgn = export.clone();
    let delete_id = study_id.clone();
    let delete = move |_| {
        let id = delete_id.clone();
        let name = title.get_untracked();
        let confirmed = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(&named("study.delete_confirm", name.clone()))
                    .ok()
            })
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::delete_study(&id).await {
                Ok(()) => {
                    let mut next = None;
                    studies.update(|list| {
                        list.retain(|study| study.id != id);
                        next = list.first().map(|study| study.id.clone());
                    });
                    if open_id.get_untracked().as_deref() == Some(id.as_str()) {
                        open_id.set(next);
                    }
                    page.reload_studies();
                    message.set(named("study.deleted", name));
                }
                Err(error) => message.set(error),
            }
        });
    };

    let origin_text = move || {
        let origin = origin(&metadata.get())?;
        let lang = language.get();
        let parent = |id: &str| {
            studies.with(|list| open_in(list, Some(id)).map(|study| study.title.clone()))
        };
        Some(match origin {
            Origin::Branched { study, version } => match parent(&study) {
                Some(title) => i18n::tf(
                    &lang,
                    "study.branched_from",
                    &[("title", title), ("version", version.to_string())],
                ),
                None => i18n::tf(
                    &lang,
                    "study.branched_from_gone",
                    &[("version", version.to_string())],
                ),
            },
            Origin::Copied { study } => match parent(&study) {
                Some(title) => i18n::tf(&lang, "study.copied_from", &[("title", title)]),
                None => i18n::t(&lang, "study.copied_from_gone").to_owned(),
            },
        })
    };

    view! {
        <div class="study-lifecycle-bar">
            <p class="study-locked-note muted" id="study-locked-note" hidden=move || !locked.get()>
                {move || t("study.locked_note")}
            </p>
            {move || origin_text().map(|text| view! { <p class="study-origin muted">{text}</p> })}
            <div class="study-lifecycle-actions" role="group" aria-label=move || t("study.lifecycle")>
                <button
                    type="button"
                    class="study-lock"
                    aria-pressed=move || locked.get().to_string()
                    on:click=toggle_lock
                >
                    {move || t(if locked.get() { "study.unlock" } else { "study.lock" })}
                </button>
                <button type="button" class="study-copy" on:click=move |_| page.copy_open_study()>{move || t("study.copy")}</button>
                {published.then(|| view! {
                    <button
                        type="button"
                        class="study-reopen"
                        prop:disabled=move || locked.get()
                        aria-describedby=move || locked.get().then_some("study-locked-note")
                        on:click=reopen
                    >{move || t("study.reopen")}</button>
                })}
                <button type="button" class="study-export" on:click=move |_| export(false)>
                    {move || t("study.export")}
                </button>
                <button type="button" class="study-export-pgn" on:click=move |_| export_pgn(true)>
                    {move || t("study.export_pgn")}
                </button>
                <button
                    type="button"
                    class="study-delete"
                    prop:disabled=move || locked.get()
                    title=move || if locked.get() { t("study.locked_note") } else { "" }
                    aria-describedby=move || locked.get().then_some("study-locked-note")
                    on:click=delete
                >{move || t("study.delete")}</button>
            </div>
            {move || {
                let list = versions.get();
                (!list.is_empty()).then(|| {
                    let lang = language.get();
                    view! {
                        <div class="study-versions">
                            <h4>{t("study.versions")}</h4>
                            <ul>
                                {list.into_iter().map(|version| {
                                    let number = version.version;
                                    let id = study_id.clone();
                                    let when = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(version.created as f64 * 1000.0))
                                        .to_locale_date_string(&lang, &wasm_bindgen::JsValue::UNDEFINED)
                                        .as_string()
                                        .unwrap_or_default();
                                    view! {
                                        <li class="study-version" data-version=number>
                                            <span>{format!("v{number} · {when}")}</span>
                                            <button
                                                type="button"
                                                class="study-branch"
                                                data-version=number
                                                on:click=move |_| {
                                                    let id = id.clone();
                                                    // Outlives the view: a write is finished even if the view closes.
                                                    spawn_detached(async move {
                                                        match api::branch_study(&id, number).await {
                                                            Ok(draft) => page.open_new(draft, "study.branched"),
                                                            Err(error) => message.set(error),
                                                        }
                                                    });
                                                }
                                            >{i18n::tf(&lang, "study.branch", &[("version", number.to_string())])}</button>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </div>
                    }
                })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_names_the_study_and_version_it_came_from() {
        assert_eq!(
            origin(r#"{"branched_from":{"study_id":"a","version":2}}"#),
            Some(Origin::Branched {
                study: "a".into(),
                version: 2
            })
        );
        assert_eq!(
            origin(r#"{"copied_from":"b","copied_version":1}"#),
            Some(Origin::Copied { study: "b".into() })
        );
        assert_eq!(
            origin(
                r#"{"branched_from":{"study_id":"a","version":2},"copied_from":"c","copied_version":1}"#
            ),
            Some(Origin::Copied { study: "c".into() })
        );
        assert_eq!(origin("{}"), None);
        assert_eq!(origin("not json"), None);
    }

    #[test]
    fn an_exported_file_is_named_after_the_study() {
        assert_eq!(file_name("Ruy López", "pgn"), "Ruy López.pgn");
        assert_eq!(file_name("a/b: c", "rbcstudy"), "a_b_ c.rbcstudy");
        assert_eq!(file_name("  ", "pgn"), format!("{}.pgn", "study"));
    }
}
