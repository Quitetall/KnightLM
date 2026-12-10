use super::*;

#[derive(Deserialize)]
pub struct SoundUpload {
    pub data: String,
}

fn sound_dir(state: &AppState) -> std::path::PathBuf {
    state.data_dir.join("sounds")
}

/// Custom sounds are stored under their stem ("Move"). Both upload and
/// playback accept the same name with or without a trailing ".ogg", so the UI
/// (which posts the stem) and the player (which asks for "Move.ogg") agree.
/// Returns None for anything that is not a plain alphanumeric/_/- name.
fn custom_sound_stem(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".ogg").unwrap_or(name);
    let safe = !stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    safe.then_some(stem)
}

#[cfg(test)]
mod custom_sound_tests {
    use super::custom_sound_stem;

    #[test]
    fn upload_and_playback_names_agree() {
        assert_eq!(custom_sound_stem("Move"), Some("Move"));
        assert_eq!(custom_sound_stem("Move.ogg"), Some("Move"));
        assert_eq!(custom_sound_stem("Low-Time_1.ogg"), Some("Low-Time_1"));
    }

    #[test]
    fn unsafe_names_are_refused() {
        for bad in [
            "",
            ".ogg",
            "../x",
            "a/b",
            "a.b",
            "Move.mp3",
            "bad name",
            "Move.ogg.ogg",
        ] {
            assert_eq!(custom_sound_stem(bad), None, "{bad:?}");
        }
    }
}

/// The largest custom sound accepted.
pub const MAX_SOUND_BYTES: usize = 8 * 1024 * 1024;

pub async fn upload_sound(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<SoundUpload>,
) -> Result<StatusCode, ApiError> {
    let Some(name) = custom_sound_stem(&name) else {
        return Err(ApiError::BadRequest(
            "That is not a valid sound name.".into(),
        ));
    };
    let payload = body
        .data
        .split_once(',')
        .map(|(_, data)| data)
        .unwrap_or(&body.data);
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| ApiError::BadRequest("The sound file could not be read.".into()))?;
    if bytes.is_empty() || bytes.len() > MAX_SOUND_BYTES {
        return Err(ApiError::BadRequest(
            "A sound must be a non-empty file of at most 8 MiB.".into(),
        ));
    }
    let dir = sound_dir(&state);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(name), bytes)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn custom_sound(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Response, ApiError> {
    let stem = custom_sound_stem(&name).ok_or(ApiError::NotFound)?;
    let bytes = std::fs::read(sound_dir(&state).join(stem)).map_err(|_| ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "audio/ogg"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct PieceSetBody {
    pub name: String,
    pub files: std::collections::BTreeMap<String, String>,
}

pub async fn piece_sets(
    State(state): State<AppState>,
) -> Result<Json<Vec<crate::pieces::PieceSet>>, ApiError> {
    Ok(Json(crate::pieces::list(&state.data_dir)?))
}

pub async fn upload_piece_set(
    State(state): State<AppState>,
    Json(body): Json<PieceSetBody>,
) -> Result<Json<Vec<crate::pieces::PieceSet>>, ApiError> {
    crate::pieces::save(&state.data_dir, body.name.trim(), &body.files)?;
    Ok(Json(crate::pieces::list(&state.data_dir)?))
}

pub async fn delete_piece_set(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<crate::pieces::PieceSet>>, ApiError> {
    crate::pieces::delete(&state.data_dir, &name)?;
    Ok(Json(crate::pieces::list(&state.data_dir)?))
}

pub async fn piece_file(
    State(state): State<AppState>,
    Path((name, code)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let code = code.strip_suffix(".svg").unwrap_or(&code);
    let bytes = crate::pieces::read(&state.data_dir, &name, code)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}
