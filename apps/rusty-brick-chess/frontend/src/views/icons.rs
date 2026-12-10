//! Small line icons for the rail, the tab strip and the New tab page. They take
//! `currentColor`, so every look colours them; all are decorative (`aria-hidden`).

use leptos::prelude::*;

fn path(name: &str) -> &'static str {
    match name {
        "home" => r#"<path d="M4 11l8-7 8 7"/><path d="M6 10v10h12V10"/><path d="M10 20v-6h4v6"/>"#,
        "play" => {
            r#"<path d="M8 20h9v-2.5l-1.6-1.6c.9-2.6.8-5.6-.9-8L12 5.5l-.8 2.4-2.6 1.7c-.9.7-.8 2.2.6 2.4l2.6-.6-2.5 4.4L8 17.5z"/>"#
        }
        "train" => {
            r#"<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="4"/><circle cx="12" cy="12" r=".6" fill="currentColor"/>"#
        }
        "workbench" => {
            r#"<rect x="4" y="4" width="16" height="16" rx="1.5"/><path d="M4 12h16M12 4v16"/>"#
        }
        "settings" => {
            r#"<circle cx="12" cy="12" r="3"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1"/>"#
        }
        "analysis" => {
            r#"<rect x="4" y="4" width="16" height="16" rx="1"/><path d="M4 9.3h16M4 14.7h16M9.3 4v16M14.7 4v16"/>"#
        }
        "database" => {
            r#"<ellipse cx="12" cy="6" rx="7" ry="2.5"/><path d="M5 6v12c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5V6"/><path d="M5 12c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5"/>"#
        }
        "openings" => {
            r#"<path d="M4 5.5C6.5 4.5 9.5 4.5 12 6c2.5-1.5 5.5-1.5 8-.5V19c-2.5-1-5.5-1-8 .5-2.5-1.5-5.5-1.5-8-.5z"/><path d="M12 6v13.5"/>"#
        }
        "review" => {
            r#"<path d="M4 18l5-6 4 3 7-9"/><circle cx="9" cy="12" r="1.2" fill="currentColor"/><circle cx="13" cy="15" r="1.2" fill="currentColor"/>"#
        }
        "first" => r#"<path d="M6 5v14M18 6l-8 6 8 6"/>"#,
        "prev" => r#"<path d="M15 6l-7 6 7 6"/>"#,
        "next" => r#"<path d="M9 6l7 6-7 6"/>"#,
        "last" => r#"<path d="M18 5v14M6 6l8 6-8 6"/>"#,
        "flip" => r#"<path d="M8 4v14M4.5 14.5 8 18l3.5-3.5M16 20V6M12.5 9.5 16 6l3.5 3.5"/>"#,
        "puzzles" => r#"<path d="M5 9h3.5a2 2 0 1 1 4 0H16v3.5a2 2 0 1 1 0 4V20H5z"/>"#,
        "assistant" => r#"<path d="M4 6h16v10H9l-5 4z"/>"#,
        "play-tab" => r#"<circle cx="12" cy="12" r="8"/><path d="M10 8.5l5 3.5-5 3.5z"/>"#,
        "new" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "search" => r#"<circle cx="11" cy="11" r="6"/><path d="M20 20l-4.5-4.5"/>"#,
        "close" => r#"<path d="M7 7l10 10M17 7L7 17"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5v.5"/>"#,
        _ => r#"<rect x="5" y="5" width="14" height="14" rx="2"/>"#,
    }
}

/// An inline SVG icon by name.
pub fn icon(name: &str) -> impl IntoView + use<> {
    let svg = format!(
        r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        path(name)
    );
    view! { <span class="ico" aria-hidden="true" inner_html=svg></span> }
}
