//! Keyboard focus: moving it to what a render just made, and telling a
//! shortcut from typing.

use gloo_timers::callback::Timeout;
use wasm_bindgen::JsCast;

/// Focuses the element `find` returns once the current render is in the DOM.
/// The view may be gone by then, so `find` reads its `NodeRef`s with `try_`.
pub fn focus_soon(find: impl FnOnce() -> Option<web_sys::Element> + 'static) {
    Timeout::new(0, move || {
        if let Some(element) = find().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
            let _ = element.focus();
        }
    })
    .forget();
}

/// Whether a key event is text going into a field, so not a shortcut.
pub fn typing(ev: &web_sys::Event) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|element| {
            matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
                || element
                    .closest("[contenteditable]")
                    .ok()
                    .flatten()
                    .is_some()
        })
}
