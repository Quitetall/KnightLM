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
    pub online_explorer: bool,
    pub animate_last_move: bool,
    pub sound_enabled: bool,
    pub sound_theme: String,
    pub sound_volume: u32,
    pub piece_animation_ms: u32,
    pub puzzle_rating: i32,
    pub profile_name: String,
    pub profile_player: Option<String>,
    pub keybinds: String,
    pub engines: Vec<EngineEntry>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine_path: None,
            model_url: None,
            depth: 15,
            theme: "look".into(),
            ui_look: default_look(),
            pieces: "cburnett".into(),
            board_light: "#eeeed2".into(),
            board_dark: "#769656".into(),
            show_coords: true,
            language: "en".into(),
            threads: 0,
            hash_mb: 0,
            syzygy_path: None,
            variant_engine_path: None,
            online_explorer: false,
            animate_last_move: false,
            sound_enabled: true,
            sound_theme: "sfx".into(),
            sound_volume: 70,
            piece_animation_ms: 0,
            puzzle_rating: 1500,
            profile_name: "Player".into(),
            profile_player: None,
            keybinds: "{\"previous\":\"ArrowLeft\",\"next\":\"ArrowRight\",\"start\":\"Home\",\"end\":\"End\",\"flip\":\"f\"}".into(),
            engines: Vec::new(),
        }
    }
}

fn default_look() -> String {
    "deep".into()
}

/// Saves the look alone, so a change in Settings sticks without pressing Save.
pub async fn save_ui_look(look: &str) -> Result<(), String> {
    let resp = Request::put("/api/settings")
        .json(&serde_json::json!({ "ui_look": look }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

pub async fn get_settings() -> Result<Settings, String> {
    let resp = Request::get("/api/settings")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn save_settings(settings: &Settings) -> Result<Settings, String> {
    let resp = Request::put("/api/settings")
        .json(&serde_json::json!({
            "engine_path": settings.engine_path,
            "model_url": settings.model_url,
            "depth": settings.depth,
            "theme": settings.theme,
            "ui_look": settings.ui_look,
            "pieces": settings.pieces,
            "board_light": settings.board_light,
            "board_dark": settings.board_dark,
            "show_coords": settings.show_coords,
            "language": settings.language,
            "threads": settings.threads,
            "hash_mb": settings.hash_mb,
            "syzygy_path": settings.syzygy_path,
            "variant_engine_path": settings.variant_engine_path,
            "online_explorer": settings.online_explorer,
            "animate_last_move": settings.animate_last_move,
            "sound_enabled": settings.sound_enabled,
            "sound_theme": settings.sound_theme,
            "sound_volume": settings.sound_volume,
            "piece_animation_ms": settings.piece_animation_ms,
            "profile_name": settings.profile_name,
            "profile_player": settings.profile_player,
            "keybinds": settings.keybinds,
            "engines": settings.engines,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionStatus {
    pub installed: bool,
    pub path: String,
    pub bytes: u64,
    pub name: String,
    pub license: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

pub async fn vision_status() -> Result<VisionStatus, String> {
    let resp = Request::get("/api/vision")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn download_vision() -> Result<VisionStatus, String> {
    let resp = Request::post("/api/vision/download")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionResult {
    pub placement: String,
    pub confidence: f32,
    pub board: [f32; 4],
    pub detections: usize,
    pub turn: String,
}

pub async fn recognize_image(image: &str) -> Result<VisionResult, String> {
    let resp = Request::post("/api/vision/recognize")
        .json(&serde_json::json!({ "image": image }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn upload_sound(name: &str, data_url: &str) -> Result<(), String> {
    let resp = Request::post(&format!("/api/sounds/custom/{name}"))
        .json(&serde_json::json!({ "data": data_url }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub name: String,
    pub games: i64,
    pub as_white: i64,
    pub as_black: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub unfinished: i64,
    pub score_pct: f32,
    pub recent: Vec<GameSummary>,
}

pub async fn profile(player: &str) -> Result<Profile, String> {
    let resp = Request::get(&format!("/api/profile?player={}", url_component(player)))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

/// Minimal percent-encoding for query values (no extra dependency).
fn url_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[derive(Debug, Clone, Deserialize)]
pub struct PieceSetInfo {
    pub name: String,
    pub pieces: usize,
}

pub async fn piece_sets() -> Result<Vec<PieceSetInfo>, String> {
    let resp = Request::get("/api/pieces")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn upload_piece_set(
    name: &str,
    files: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<PieceSetInfo>, String> {
    let resp = Request::post("/api/pieces")
        .json(&serde_json::json!({ "name": name, "files": files }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn delete_piece_set(name: &str) -> Result<Vec<PieceSetInfo>, String> {
    let resp = Request::delete(&format!("/api/pieces/{name}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

/// Whether this database was reset, and how many old sessions were set aside.
pub async fn session_notice() -> Result<(bool, i64), String> {
    let resp = Request::get("/api/session/notice")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok((
        value["reset"].as_bool().unwrap_or(false),
        value["legacy_sessions"].as_i64().unwrap_or(0),
    ))
}

pub async fn load_session(client: &str) -> Result<Option<String>, String> {
    let resp = Request::get(&format!("/api/session?client={client}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(value["payload"].as_str().map(str::to_owned))
}

pub async fn save_session(client: &str, payload: &str) -> Result<(), String> {
    let resp = Request::put("/api/session")
        .json(&serde_json::json!({ "client": client, "payload": payload }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}
