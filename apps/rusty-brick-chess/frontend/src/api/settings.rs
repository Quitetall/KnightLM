//! Settings, profile, vision, sounds, piece sets and sessions.

use super::*;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct EngineEntry {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub options: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Settings {
    #[serde(serialize_with = "unset_is_blank")]
    pub engine_path: Option<String>,
    #[serde(serialize_with = "unset_is_blank")]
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
    #[serde(serialize_with = "unset_is_blank")]
    pub syzygy_path: Option<String>,
    #[serde(serialize_with = "unset_is_blank")]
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
    #[serde(serialize_with = "unset_is_blank")]
    pub profile_player: Option<String>,
    pub keybinds: String,
    pub engines: Vec<EngineEntry>,
}

/// To the server null means "leave this setting alone" and "" means "unset",
/// so a field that was cleared is sent as "".
fn unset_is_blank<S: serde::Serializer>(value: &Option<String>, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(value.as_deref().unwrap_or_default())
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
    get("/api/settings").json().await
}

pub async fn save_settings(settings: &Settings) -> Result<Settings, String> {
    put("/api/settings", settings).json().await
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
    use super::Settings;

    #[test]
    fn a_cleared_setting_is_sent_as_blank_and_the_rating_is_not_sent() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "engine_path": "/usr/bin/stockfish", "model_url": null, "depth": 15,
            "theme": "look", "pieces": "cburnett", "board_light": "#eeeed2",
            "board_dark": "#769656", "show_coords": true, "language": "en",
            "threads": 0, "hash_mb": 0, "syzygy_path": null, "variant_engine_path": null,
            "animate_last_move": false, "sound_enabled": true, "sound_theme": "sfx",
            "sound_volume": 70, "piece_animation_ms": 0, "puzzle_rating": 1500,
            "profile_name": "Player", "profile_player": "me", "keybinds": "{}",
            "engines": [],
        }))
        .expect("the server's settings");
        settings.profile_player = None;
        let sent = serde_json::to_value(&settings).expect("the settings to save");
        assert_eq!(sent["engine_path"], "/usr/bin/stockfish");
        for cleared in [
            "model_url",
            "syzygy_path",
            "variant_engine_path",
            "profile_player",
        ] {
            assert_eq!(sent[cleared], "", "{cleared}");
        }
        assert!(sent.get("puzzle_rating").is_none());
    }
}
