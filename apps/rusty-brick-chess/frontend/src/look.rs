//! The app's look: which token set in `styles/tokens.css` the page uses.
//!
//! `index.html` applies the saved look before the app loads (from localStorage),
//! so the first paint is right; the server setting `ui_look` is the record.

/// The looks the stylesheet defines, in the order Settings lists them, with
/// their labels.
pub const LOOKS: [(&str, &str); 4] = [
    ("deep", "look.deep"),
    ("hall", "look.hall"),
    ("hall-dark", "look.hall_dark"),
    ("informator", "look.informator"),
];

fn is_look(value: &str) -> bool {
    rbc_wire::UI_LOOKS.contains(&value)
}

/// The look the page has now (set by the boot script), or the default.
pub fn current() -> String {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|e| e.get_attribute("data-look"))
        .filter(|v| is_look(v))
        .unwrap_or_else(|| "deep".into())
}

/// Puts `look` on the page and remembers it for the next start.
pub fn apply(look: &str) {
    let look = if is_look(look) { look } else { "deep" };
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = el.set_attribute("data-look", look);
    }
    crate::store::set("rbc-look", look);
}

/// The built-in board themes the Settings and board pickers offer, with their
/// labels. Settings adds "custom" after them.
pub const BOARD_THEMES: [(&str, &str); 4] = [
    ("look", "theme.look"),
    ("green", "theme.green"),
    ("brown", "theme.brown"),
    ("blue", "theme.blue"),
];

/// The piece animation speeds Settings offers, in milliseconds, with their labels.
pub const ANIMATION_SPEEDS: [(u32, &str); 4] = [
    (0, "anim.off"),
    (120, "anim.fast"),
    (200, "anim.normal"),
    (320, "anim.slow"),
];

/// The offered speed nearest to a stored one (older builds stored any value).
pub fn animation_preset(ms: u32) -> u32 {
    ANIMATION_SPEEDS
        .iter()
        .map(|(preset, _)| *preset)
        .min_by_key(|preset| preset.abs_diff(ms))
        .unwrap_or(0)
}

/// Whether the system asks for less motion.
pub fn reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        })
        .is_some_and(|m| m.matches())
}

#[cfg(test)]
mod tests {
    use super::{LOOKS, animation_preset};

    /// Settings offers each look the server accepts, and no other.
    #[test]
    fn the_looks_offered_are_the_ones_the_server_accepts() {
        assert_eq!(LOOKS.map(|(look, _)| look), rbc_wire::UI_LOOKS);
    }

    #[test]
    fn a_stored_speed_shows_as_the_nearest_choice() {
        assert_eq!(animation_preset(0), 0);
        assert_eq!(animation_preset(180), 200);
        assert_eq!(animation_preset(100), 120);
        assert_eq!(animation_preset(400), 320);
    }
}
