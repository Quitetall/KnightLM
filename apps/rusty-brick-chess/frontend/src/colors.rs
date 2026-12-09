//! Board highlight and arrow colours you choose in Settings.
//!
//! Each look sets its own colours in `styles/tokens.css`; a colour chosen here
//! is put on `<html>` as an inline custom property, so it wins over every look.
//! Kept on this device (localStorage), applied at start.

use std::collections::BTreeMap;

use wasm_bindgen::JsCast;

const KEY: &str = "rbc.colors";

/// One colour Settings offers: the CSS variable, its label, the default shown
/// in the picker, and how opaque a highlight is drawn (percent; 100 for arrows).
pub struct Choice {
    pub var: &'static str,
    pub label: &'static str,
    pub default: &'static str,
    pub alpha: u8,
}

pub const CHOICES: [Choice; 8] = [
    Choice {
        var: "--hl-last",
        label: "colors.last",
        default: "#d4f28a",
        alpha: 50,
    },
    Choice {
        var: "--hl-sel",
        label: "colors.selected",
        default: "#ffffff",
        alpha: 30,
    },
    Choice {
        var: "--hl-pre",
        label: "colors.premove",
        default: "#ff7d5e",
        alpha: 50,
    },
    Choice {
        var: "--hl-check",
        label: "colors.check",
        default: "#ff5a3c",
        alpha: 78,
    },
    Choice {
        var: "--arrow-green",
        label: "colors.arrow_green",
        default: "#4a9e4a",
        alpha: 100,
    },
    Choice {
        var: "--arrow-red",
        label: "colors.arrow_red",
        default: "#d44a4a",
        alpha: 100,
    },
    Choice {
        var: "--arrow-blue",
        label: "colors.arrow_blue",
        default: "#4a7ad4",
        alpha: 100,
    },
    Choice {
        var: "--arrow-yellow",
        label: "colors.arrow_yellow",
        default: "#d4b84a",
        alpha: 100,
    },
];

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The colours you have chosen, by variable.
pub fn saved() -> BTreeMap<String, String> {
    storage()
        .and_then(|s| s.get_item(KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn valid(hex: &str) -> bool {
    hex.len() == 7 && hex.starts_with('#') && hex[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The CSS value for a chosen colour: highlights keep their transparency.
pub fn css_value(choice: &Choice, hex: &str) -> String {
    if choice.alpha >= 100 {
        hex.to_owned()
    } else {
        format!("color-mix(in srgb, {hex} {}%, transparent)", choice.alpha)
    }
}

fn root_style() -> Option<web_sys::CssStyleDeclaration> {
    let el = web_sys::window()?.document()?.document_element()?;
    Some(el.dyn_into::<web_sys::HtmlElement>().ok()?.style())
}

/// Puts every saved colour on the page; the look's own colours fill the rest.
pub fn apply_saved() {
    let Some(style) = root_style() else {
        return;
    };
    let chosen = saved();
    for choice in &CHOICES {
        match chosen.get(choice.var).filter(|hex| valid(hex)) {
            Some(hex) => {
                let _ = style.set_property(choice.var, &css_value(choice, hex));
            }
            None => {
                let _ = style.remove_property(choice.var);
            }
        }
    }
}

/// Chooses `hex` for `var` (None: back to the look's colour), and applies it.
pub fn set(var: &str, hex: Option<&str>) {
    let mut chosen = saved();
    match hex.filter(|hex| valid(hex)) {
        Some(hex) => {
            chosen.insert(var.to_owned(), hex.to_owned());
        }
        None => {
            chosen.remove(var);
        }
    }
    if let Some(s) = storage()
        && let Ok(raw) = serde_json::to_string(&chosen)
    {
        let _ = s.set_item(KEY, &raw);
    }
    apply_saved();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_keep_their_transparency_and_arrows_do_not() {
        let last = CHOICES.iter().find(|c| c.var == "--hl-last").unwrap();
        assert_eq!(
            css_value(last, "#112233"),
            "color-mix(in srgb, #112233 50%, transparent)"
        );
        let arrow = CHOICES.iter().find(|c| c.var == "--arrow-red").unwrap();
        assert_eq!(css_value(arrow, "#112233"), "#112233");
    }

    #[test]
    fn only_six_digit_hex_colours_are_taken() {
        assert!(valid("#a1B2c3"));
        assert!(!valid("#abc"));
        assert!(!valid("red"));
        assert!(!valid("#12345g"));
    }
}
