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

/// The settings in force: each stored value, else its default. A failed read
/// is an error and not the defaults, which a save would write over the stored
/// values.
pub(crate) async fn effective(state: &AppState) -> Result<SettingsResponse, ApiError> {
    let stored = state.with_db(|db| db.settings()).await?;
    let get = |k: &str| stored.get(k).cloned().filter(|v| !v.trim().is_empty());
    Ok(SettingsResponse {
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
    })
}

pub async fn get_settings(
    State(state): State<AppState>,
) -> Result<Json<SettingsResponse>, ApiError> {
    Ok(Json(effective(&state).await?))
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
    // Everything that can be refused is checked before anything is written.
    let ui_look = body.ui_look.map(|v| v.trim().to_owned());
    if let Some(look) = ui_look.as_deref().filter(|look| !UI_LOOKS.contains(look)) {
        return Err(ApiError::BadRequest(format!("unknown look: {look}")));
    }
    let keybinds = body
        .keybinds
        .map(|v| match serde_json::from_str::<serde_json::Value>(&v) {
            Ok(parsed) => Ok(parsed.to_string()),
            Err(e) => Err(ApiError::BadRequest(format!("keybinds: {e}"))),
        })
        .transpose()?;
    let engines = body
        .engines
        .map(|v| serde_json::to_string(&v))
        .transpose()?;
    let text = |v: Option<String>| v.map(|v| v.trim().to_owned());
    let number = |v: Option<u32>| v.map(|v| v.to_string());
    let flag = |v: Option<bool>| v.map(|v| v.to_string());
    let changes: Vec<(&str, String)> = [
        ("engine_path", text(body.engine_path)),
        ("model_url", text(body.model_url)),
        ("depth", number(body.depth)),
        ("ui_look", ui_look),
        ("theme", text(body.theme)),
        ("pieces", text(body.pieces)),
        ("board_light", text(body.board_light)),
        ("board_dark", text(body.board_dark)),
        ("show_coords", flag(body.show_coords)),
        ("language", text(body.language)),
        ("threads", number(body.threads)),
        ("hash_mb", number(body.hash_mb)),
        ("syzygy_path", text(body.syzygy_path)),
        ("variant_engine_path", text(body.variant_engine_path)),
        ("animate_last_move", flag(body.animate_last_move)),
        ("sound_enabled", flag(body.sound_enabled)),
        ("sound_theme", text(body.sound_theme)),
        (
            "sound_volume",
            number(body.sound_volume.map(|v| v.min(100))),
        ),
        (
            "piece_animation_ms",
            number(body.piece_animation_ms.map(|v| v.min(1000))),
        ),
        ("profile_name", text(body.profile_name)),
        ("profile_player", text(body.profile_player)),
        ("keybinds", keybinds),
        ("engines", engines),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value?)))
    .collect();
    state
        .with_db(move |db| {
            let changes: Vec<_> = changes
                .iter()
                .map(|(k, v)| (*k, Some(v.as_str())))
                .collect();
            db.set_settings(&changes)
        })
        .await?;
    Ok(Json(effective(&state).await?))
}
