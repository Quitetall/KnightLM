use super::*;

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

/// The largest custom sound accepted.
pub const MAX_SOUND_BYTES: usize = 8 * 1024 * 1024;
/// The request body limit of a sound upload: base64 makes the file a third
/// larger, and the data URL adds a short prefix.
pub const SOUND_BODY_LIMIT: usize = 12 * 1024 * 1024;

pub async fn upload_sound(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<rbc_wire::SoundUpload>,
) -> Result<StatusCode, ApiError> {
    let Some(name) = custom_sound_stem(&name) else {
        return Err(ApiError::BadRequest(
            "That is not a valid sound name.".into(),
        ));
    };
    let bytes = data_url_bytes(&body.data, "The sound file could not be read.")?;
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

pub async fn piece_sets(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_wire::PieceSet>>, ApiError> {
    Ok(Json(crate::pieces::list(&state.data_dir)?))
}

pub async fn upload_piece_set(
    State(state): State<AppState>,
    Json(body): Json<rbc_wire::PieceSetUpload>,
) -> Result<Json<Vec<rbc_wire::PieceSet>>, ApiError> {
    crate::pieces::save(&state.data_dir, body.name.trim(), &body.files)?;
    Ok(Json(crate::pieces::list(&state.data_dir)?))
}

pub async fn delete_piece_set(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<rbc_wire::PieceSet>>, ApiError> {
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
            // A set comes from anywhere and may carry script. An <img> never
            // runs it, but a page can navigate a tab here; sandboxed, the SVG
            // renders in an opaque origin with scripts off.
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod piece_file_tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_piece_opened_as_a_page_cannot_run_its_script() {
        let dir = tempfile::tempdir().unwrap();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(document.domain)"/>"#;
        let files =
            BTreeMap::from(crate::pieces::CODES.map(|code| (code.to_owned(), svg.to_owned())));
        crate::pieces::save(dir.path(), "web", &files).unwrap();
        let state = AppState::new(
            Db::open_memory().unwrap(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
        );
        let request = axum::http::Request::get("/api/pieces/web/K.svg")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = crate::router(state).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers().clone();
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(
            csp.contains("sandbox")
                && csp.contains("default-src 'none'")
                && csp.contains("frame-ancestors 'none'"),
            "{csp}"
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            body,
            svg.as_bytes(),
            "the picture itself is served as uploaded"
        );
    }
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
