//! Rebindable navigation keys.

/// Rebinding-friendly navigation keys (Settings -> Keybinds).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Keybinds {
    pub previous: String,
    pub next: String,
    pub start: String,
    pub end: String,
    pub flip: String,
}

impl Default for Keybinds {
    fn default() -> Self {
        Self {
            previous: "ArrowLeft".into(),
            next: "ArrowRight".into(),
            start: "Home".into(),
            end: "End".into(),
            flip: "f".into(),
        }
    }
}
