//! The app's look: which token set in `styles/tokens.css` the page uses.
//!
//! `index.html` applies the saved look before the app loads (from localStorage),
//! so the first paint is right; the server setting `ui_look` is the record.

/// The looks the stylesheet defines, in the order Settings lists them.
pub const LOOKS: [&str; 4] = ["deep", "hall", "hall-dark", "informator"];

/// The look the page has now (set by the boot script), or the default.
pub fn current() -> String {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|e| e.get_attribute("data-look"))
        .filter(|v| LOOKS.contains(&v.as_str()))
        .unwrap_or_else(|| "deep".into())
}

/// Puts `look` on the page and remembers it for the next start.
pub fn apply(look: &str) {
    let look = if LOOKS.contains(&look) { look } else { "deep" };
    let Some(window) = web_sys::window() else {
        return;
    };
    if let Some(el) = window.document().and_then(|d| d.document_element()) {
        let _ = el.set_attribute("data-look", look);
    }
    if let Ok(Some(storage)) = window.local_storage() {
        let _ = storage.set_item("rbc-look", look);
    }
}
