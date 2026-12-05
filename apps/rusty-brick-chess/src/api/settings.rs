use super::*;

/// The looks the frontend ships (`styles/tokens.css`).
pub const UI_LOOKS: [&str; 4] = ["deep", "hall", "hall-dark", "informator"];

#[derive(Serialize, Clone)]
pub struct SettingsResponse {
    pub engine_path: Option<String>,
    pub model_url: Option<String>,
    pub depth: u32,
    pub theme: String,
    /// The app's look: deep (default), hall, hall-dark or informator.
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

pub(crate) fn effective(state: &AppState) -> SettingsResponse {
    let stored = state.db.settings().unwrap_or_default();
    let get = |k: &str| stored.get(k).cloned().filter(|v| !v.trim().is_empty());
    SettingsResponse {
        engine_path: get("engine_path").or_else(|| state.engine_path.clone()),
        model_url: get("model_url").or_else(|| state.model_url.clone()),
        depth: get("depth")
            .and_then(|d| d.parse().ok())
            .unwrap_or(state.default_depth),
        theme: get("theme").unwrap_or_else(|| "look".into()),
        ui_look: get("ui_look")
            .filter(|v| UI_LOOKS.contains(&v.as_str()))
            .unwrap_or_else(|| "deep".into()),
        pieces: get("pieces").unwrap_or_else(|| "cburnett".into()),
        board_light: get("board_light").unwrap_or_else(|| "#eeeed2".into()),
        board_dark: get("board_dark").unwrap_or_else(|| "#769656".into()),
        show_coords: get("show_coords").as_deref() != Some("false"),
        language: get("language").unwrap_or_else(|| "en".into()),
        threads: get("threads").and_then(|v| v.parse().ok()).unwrap_or(0),
        hash_mb: get("hash_mb").and_then(|v| v.parse().ok()).unwrap_or(0),
        syzygy_path: get("syzygy_path"),
        variant_engine_path: get("variant_engine_path"),
        online_explorer: get("online_explorer").as_deref() == Some("true"),
        animate_last_move: get("animate_last_move").as_deref() == Some("true"),
        sound_enabled: get("sound_enabled").as_deref() != Some("false"),
        sound_theme: get("sound_theme").unwrap_or_else(|| "sfx".into()),
        sound_volume: get("sound_volume")
            .and_then(|v| v.parse().ok())
            .unwrap_or(70),
        piece_animation_ms: get("piece_animation_ms")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        puzzle_rating: get("puzzle_rating")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1500),
        profile_name: get("profile_name").unwrap_or_else(|| "Player".into()),
        profile_player: get("profile_player"),
        keybinds: get("keybinds").unwrap_or_else(|| {
            r#"{"previous":"ArrowLeft","next":"ArrowRight","start":"Home","end":"End","flip":"f"}"#
                .into()
        }),
        engines: get("engines")
            .and_then(|json| serde_json::from_str::<Vec<EngineEntry>>(&json).ok())
            .filter(|v| !v.is_empty())
            .map(|mut entries| {
                // Older settings used the localized control labels as UCI keys.
                for entry in &mut entries {
                    for (label, key) in [
                        ("Hilos", "Threads"),
                        ("Lines to analyse", "MultiPV"),
                        ("Líneas a analizar", "MultiPV"),
                    ] {
                        if let Some(value) = entry.options.remove(label) {
                            entry.options.entry(key.into()).or_insert(value);
                        }
                    }
                }
                entries
            })
            .unwrap_or_else(|| {
                state
                    .engine_path
                    .clone()
                    .map(|path| {
                        vec![EngineEntry {
                            name: "Stockfish".into(),
                            path,
                            options: BTreeMap::new(),
                        }]
                    })
                    .unwrap_or_default()
            }),
    }
}

pub async fn get_settings(State(state): State<AppState>) -> Json<SettingsResponse> {
    Json(effective(&state))
}

#[derive(Deserialize)]
pub struct SettingsInput {
    #[serde(default)]
    pub engine_path: Option<String>,
    #[serde(default)]
    pub model_url: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub ui_look: Option<String>,
    #[serde(default)]
    pub pieces: Option<String>,
    #[serde(default)]
    pub board_light: Option<String>,
    #[serde(default)]
    pub board_dark: Option<String>,
    #[serde(default)]
    pub show_coords: Option<bool>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub threads: Option<u32>,
    #[serde(default)]
    pub hash_mb: Option<u32>,
    #[serde(default)]
    pub syzygy_path: Option<String>,
    #[serde(default)]
    pub variant_engine_path: Option<String>,
    #[serde(default)]
    pub online_explorer: Option<bool>,
    #[serde(default)]
    pub animate_last_move: Option<bool>,
    #[serde(default)]
    pub sound_enabled: Option<bool>,
    #[serde(default)]
    pub sound_theme: Option<String>,
    #[serde(default)]
    pub sound_volume: Option<u32>,
    #[serde(default)]
    pub piece_animation_ms: Option<u32>,
    #[serde(default)]
    pub profile_name: Option<String>,
    #[serde(default)]
    pub profile_player: Option<String>,
    #[serde(default)]
    pub keybinds: Option<String>,
    #[serde(default)]
    pub engines: Option<Vec<EngineEntry>>,
}

pub async fn put_settings(
    State(state): State<AppState>,
    Json(body): Json<SettingsInput>,
) -> Result<Json<SettingsResponse>, ApiError> {
    if let Some(v) = body.engine_path {
        state.db.set_setting("engine_path", v.trim())?;
    }
    if let Some(v) = body.model_url {
        state.db.set_setting("model_url", v.trim())?;
    }
    if let Some(d) = body.depth {
        state.db.set_setting("depth", &d.to_string())?;
    }
    if let Some(v) = body.ui_look {
        let v = v.trim();
        if !UI_LOOKS.contains(&v) {
            return Err(ApiError::BadRequest(format!("unknown look: {v}")));
        }
        state.db.set_setting("ui_look", v)?;
    }
    if let Some(v) = body.theme {
        state.db.set_setting("theme", v.trim())?;
    }
    if let Some(v) = body.pieces {
        state.db.set_setting("pieces", v.trim())?;
    }
    if let Some(v) = body.board_light {
        state.db.set_setting("board_light", v.trim())?;
    }
    if let Some(v) = body.board_dark {
        state.db.set_setting("board_dark", v.trim())?;
    }
    if let Some(v) = body.show_coords {
        state
            .db
            .set_setting("show_coords", if v { "true" } else { "false" })?;
    }
    if let Some(v) = body.language {
        state.db.set_setting("language", v.trim())?;
    }
    if let Some(v) = body.threads {
        state.db.set_setting("threads", &v.to_string())?;
    }
    if let Some(v) = body.hash_mb {
        state.db.set_setting("hash_mb", &v.to_string())?;
    }
    if let Some(v) = body.syzygy_path {
        state.db.set_setting("syzygy_path", v.trim())?;
    }
    if let Some(v) = body.variant_engine_path {
        state.db.set_setting("variant_engine_path", v.trim())?;
    }
    if let Some(v) = body.online_explorer {
        state
            .db
            .set_setting("online_explorer", if v { "true" } else { "false" })?;
    }
    if let Some(v) = body.animate_last_move {
        state
            .db
            .set_setting("animate_last_move", if v { "true" } else { "false" })?;
    }
    if let Some(v) = body.sound_enabled {
        state
            .db
            .set_setting("sound_enabled", if v { "true" } else { "false" })?;
    }
    if let Some(v) = body.sound_theme {
        state.db.set_setting("sound_theme", v.trim())?;
    }
    if let Some(v) = body.sound_volume {
        state
            .db
            .set_setting("sound_volume", &v.min(100).to_string())?;
    }
    if let Some(v) = body.piece_animation_ms {
        state
            .db
            .set_setting("piece_animation_ms", &v.min(1000).to_string())?;
    }
    if let Some(v) = body.profile_name {
        state.db.set_setting("profile_name", v.trim())?;
    }
    if let Some(v) = body.profile_player {
        state.db.set_setting("profile_player", v.trim())?;
    }
    if let Some(v) = body.keybinds {
        let parsed: serde_json::Value =
            serde_json::from_str(&v).map_err(|e| ApiError::BadRequest(format!("keybinds: {e}")))?;
        state.db.set_setting("keybinds", &parsed.to_string())?;
    }
    if let Some(v) = body.engines {
        state
            .db
            .set_setting("engines", &serde_json::to_string(&v)?)?;
    }
    Ok(Json(effective(&state)))
}
