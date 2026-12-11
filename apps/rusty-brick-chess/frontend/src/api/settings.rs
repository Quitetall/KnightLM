//! Settings, profile, vision, sounds, piece sets and sessions.

use super::*;
use std::cell::Cell;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct EngineEntry {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub options: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Settings {
    pub engine_path: Option<String>,
    pub model_url: Option<String>,
    pub depth: u32,
    pub theme: String,
    /// The app's look: deep (default), hall, hall-dark or informator.
    #[serde(default = "default_look")]
    pub ui_look: String,
    pub pieces: String,
    pub board_light: String,
    pub board_dark: String,
    pub show_coords: bool,
    pub language: String,
    pub threads: u32,
    pub hash_mb: u32,
    pub syzygy_path: Option<String>,
    pub variant_engine_path: Option<String>,
    pub animate_last_move: bool,
    pub sound_enabled: bool,
    pub sound_theme: String,
    pub sound_volume: u32,
    pub piece_animation_ms: u32,
    /// Read only: the server works it out from your attempts.
    #[serde(skip_serializing)]
    pub puzzle_rating: i32,
    pub profile_name: String,
    pub profile_player: Option<String>,
    pub keybinds: String,
    pub engines: Vec<EngineEntry>,
}

impl Settings {
    /// The settings a person can unset.
    fn optional(&mut self) -> [&mut Option<String>; 5] {
        [
            &mut self.engine_path,
            &mut self.model_url,
            &mut self.syzygy_path,
            &mut self.variant_engine_path,
            &mut self.profile_player,
        ]
    }

    /// Which of `optional` have a value.
    fn held(&self) -> [bool; 5] {
        self.clone().optional().map(|setting| setting.is_some())
    }

    /// What to send, given which optional settings this page held a value for.
    /// To the server null means "leave this setting alone" and "" means
    /// "unset". Only a setting this page held can have been cleared here: one it
    /// never had may have been set since, in the desktop menu or another window.
    fn to_send(&self, held: [bool; 5]) -> Self {
        let mut sent = self.clone();
        for (setting, held) in sent.optional().into_iter().zip(held) {
            if held && setting.is_none() {
                *setting = Some(String::new());
            }
        }
        sent
    }
}

thread_local! {
    /// The settings this page had a value for when it last loaded or saved them.
    static HELD: Cell<[bool; 5]> = const { Cell::new([false; 5]) };
}

fn default_look() -> String {
    "deep".into()
}

/// Saves the look alone, so a change in Settings sticks without pressing Save.
pub async fn save_ui_look(look: &str) -> Result<(), String> {
    put("/api/settings", &json!({ "ui_look": look }))
        .done()
        .await
}

pub async fn get_settings() -> Result<Settings, String> {
    let settings: Settings = get("/api/settings").json().await?;
    HELD.set(settings.held());
    Ok(settings)
}

pub async fn save_settings(settings: &Settings) -> Result<Settings, String> {
    let saved = put("/api/settings", &settings.to_send(HELD.get()))
        .json()
        .await?;
    // Not what the answer holds: it can have a value this page does not show.
    HELD.set(settings.held());
    Ok(saved)
}

/// The desktop menu saved an engine and this page now shows it, so clearing
/// the field must unset it.
pub fn note_engine_held() {
    let mut held = HELD.get();
    // engine_path comes first in `optional`.
    held[0] = true;
    HELD.set(held);
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionStatus {
    pub installed: bool,
    pub name: String,
    pub license: String,
    pub sha256: String,
    pub size: u64,
}

pub async fn vision_status() -> Result<VisionStatus, String> {
    get("/api/vision").json().await
}

pub async fn download_vision() -> Result<VisionStatus, String> {
    post_empty("/api/vision/download").json().await
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionResult {
    pub placement: String,
    pub confidence: f32,
    pub detections: usize,
    pub turn: String,
}

pub async fn recognize_image(image: &str) -> Result<VisionResult, String> {
    post("/api/vision/recognize", &json!({ "image": image }))
        .json()
        .await
}

pub async fn upload_sound(name: &str, data_url: &str) -> Result<(), String> {
    post(
        &format!("/api/sounds/custom/{}", encode(name)),
        &json!({ "data": data_url }),
    )
    .done()
    .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub name: String,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub unfinished: i64,
    pub score_pct: f32,
}

pub async fn profile(player: &str) -> Result<Profile, String> {
    get(&format!("/api/profile?player={}", encode(player)))
        .json()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct PieceSetInfo {
    pub name: String,
    pub pieces: usize,
}

pub async fn piece_sets() -> Result<Vec<PieceSetInfo>, String> {
    get("/api/pieces").json().await
}

pub async fn upload_piece_set(
    name: &str,
    files: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<PieceSetInfo>, String> {
    post("/api/pieces", &json!({ "name": name, "files": files }))
        .json()
        .await
}

pub async fn delete_piece_set(name: &str) -> Result<Vec<PieceSetInfo>, String> {
    delete(&format!("/api/pieces/{}", encode(name)))
        .json()
        .await
}

/// Whether this database was reset, and how many old sessions were set aside.
pub async fn session_notice() -> Result<(bool, i64), String> {
    let value: Value = get("/api/session/notice").json().await?;
    Ok((
        value["reset"].as_bool().unwrap_or(false),
        value["legacy_sessions"].as_i64().unwrap_or(0),
    ))
}

pub async fn load_session(client: &str) -> Result<Option<String>, String> {
    let value: Value = get(&format!("/api/session?client={}", encode(client)))
        .json()
        .await?;
    Ok(value["payload"].as_str().map(str::to_owned))
}

pub async fn save_session(client: &str, payload: &str) -> Result<(), String> {
    put(
        "/api/session",
        &json!({ "client": client, "payload": payload }),
    )
    .done()
    .await
}

#[cfg(test)]
mod tests {
    use super::{HELD, Settings, note_engine_held};

    fn server_settings() -> Settings {
        serde_json::from_value(serde_json::json!({
            "engine_path": "/usr/bin/stockfish", "model_url": null, "depth": 15,
            "theme": "look", "pieces": "cburnett", "board_light": "#eeeed2",
            "board_dark": "#769656", "show_coords": true, "language": "en",
            "threads": 0, "hash_mb": 0, "syzygy_path": null, "variant_engine_path": null,
            "animate_last_move": false, "sound_enabled": true, "sound_theme": "sfx",
            "sound_volume": 70, "piece_animation_ms": 0, "puzzle_rating": 1500,
            "profile_name": "Player", "profile_player": "me", "keybinds": "{}",
            "engines": [],
        }))
        .expect("the server's settings")
    }

    #[test]
    fn only_a_setting_this_page_held_is_sent_as_cleared() {
        let mut settings = server_settings();
        let held = settings.held();
        settings.profile_player = None;
        let sent = serde_json::to_value(settings.to_send(held)).expect("the settings to save");
        assert_eq!(sent["engine_path"], "/usr/bin/stockfish");
        assert_eq!(sent["profile_player"], "");
        for never_held in ["model_url", "syzygy_path", "variant_engine_path"] {
            assert!(sent[never_held].is_null(), "{never_held}");
        }
        assert!(sent.get("puzzle_rating").is_none());
    }

    #[test]
    fn an_engine_picked_in_the_desktop_menu_can_be_cleared() {
        let mut settings = server_settings();
        settings.engine_path = None;
        HELD.set(settings.held());
        note_engine_held();
        let sent =
            serde_json::to_value(settings.to_send(HELD.get())).expect("the settings to save");
        assert_eq!(sent["engine_path"], "");
        assert!(sent["model_url"].is_null());
    }
}
