use super::*;
use rbc_wire::SettingsInput;

/// The settings in force: each stored value, else its default. A failed read
/// is an error and not the defaults, which a save would write over the stored
/// values.
pub(crate) async fn effective(state: &AppState) -> Result<Settings, ApiError> {
    let owned = state.clone();
    state
        .with_db(move |db| Ok(settings_from(&db.settings()?, &owned)))
        .await
}

/// The settings in force given the stored values, for work already off the
/// async workers. The engines and the model server come from this install's
/// config, never from the database file.
pub(crate) fn settings_from(stored: &BTreeMap<String, String>, state: &AppState) -> Settings {
    let config = crate::app_config::load(&state.data_dir).unwrap_or_else(|error| {
        eprintln!("RustyBrickChess: {error:#}");
        Default::default()
    });
    let get = |k: &str| {
        let source = if crate::app_config::AUTHORITY_SETTINGS.contains(&k) {
            &config.settings
        } else {
            stored
        };
        source.get(k).cloned().filter(|v| !v.trim().is_empty())
    };
    Settings {
        engine_path: get("engine_path").or_else(|| state.engine_path.clone()),
        model_url: get("model_url").or_else(|| state.model_url.clone()),
        depth: get("depth")
            .and_then(|d| d.parse().ok())
            .unwrap_or(state.default_depth),
        theme: get("theme").unwrap_or_else(|| "look".into()),
        ui_look: get("ui_look")
            .filter(|v| rbc_wire::UI_LOOKS.contains(&v.as_str()))
            .unwrap_or_else(|| "deep".into()),
        pieces: get("pieces")
            .filter(|v| pieces_ok(v))
            .unwrap_or_else(|| "cburnett".into()),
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
    }
}

/// Whether a piece set value is a set name, or `custom:` and an uploaded
/// set's name. The board puts the name into markup, so nothing else may pass.
fn pieces_ok(value: &str) -> bool {
    crate::pieces::valid_name(value.strip_prefix("custom:").unwrap_or(value))
}

pub async fn get_settings(State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    Ok(Json(effective(&state).await?))
}

pub async fn put_settings(
    State(state): State<AppState>,
    Json(body): Json<SettingsInput>,
) -> Result<Json<Settings>, ApiError> {
    // Everything that can be refused is checked before anything is written.
    let ui_look = body.ui_look.map(|v| v.trim().to_owned());
    if let Some(look) = ui_look
        .as_deref()
        .filter(|look| !rbc_wire::UI_LOOKS.contains(look))
    {
        return Err(ApiError::BadRequest(format!("unknown look: {look}")));
    }
    let pieces = body.pieces.map(|v| v.trim().to_owned());
    if pieces.as_deref().is_some_and(|v| !pieces_ok(v)) {
        return Err(ApiError::BadRequest("unknown piece set".into()));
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
        ("pieces", pieces),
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
    let (mut authority, changes): (Vec<_>, Vec<_>) = changes
        .into_iter()
        .partition(|(key, _)| crate::app_config::AUTHORITY_SETTINGS.contains(key));
    // Settings sends every field on each save; one already in force is no
    // change, so a config that does not read blocks only a real change to an
    // engine or the model server, not a theme or a sound.
    let current = effective(&state).await?;
    authority.retain(|(key, value)| {
        let in_force = match *key {
            "engine_path" => current.engine_path.clone(),
            "model_url" => current.model_url.clone(),
            "variant_engine_path" => current.variant_engine_path.clone(),
            "engines" => serde_json::to_string(&current.engines).ok(),
            _ => None,
        };
        *value != in_force.unwrap_or_default()
    });
    state
        .with_db(move |db| {
            let changes: Vec<_> = changes
                .iter()
                .map(|(k, v)| (*k, Some(v.as_str())))
                .collect();
            db.set_settings(&changes)
        })
        .await?;
    if !authority.is_empty() {
        let data_dir = state.data_dir.clone();
        blocking(move || {
            crate::app_config::update(&data_dir, |config| {
                for (key, value) in authority {
                    // An emptied field unsets the setting, as it does in the database.
                    if value.is_empty() {
                        config.settings.remove(key);
                    } else {
                        config.settings.insert(key.to_owned(), value);
                    }
                }
            })
        })
        .await??;
    }
    Ok(Json(effective(&state).await?))
}
