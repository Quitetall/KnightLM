use super::*;

/// The largest picture accepted for recognition.
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// The request body limit of a recognition: the picture as a base64 data URL,
/// a third larger.
pub const VISION_BODY_LIMIT: usize = 12 * 1024 * 1024;

/// One recognition at a time: each loads and optimises the ~100 MB model and
/// may decode a large picture, so parallel requests multiply that.
static RECOGNIZE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
/// One download at a time: two would each hold the 100 MB body and write the
/// same partial file.
static DOWNLOAD: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Serialize)]
pub struct VisionStatus {
    #[serde(flatten)]
    model: crate::vision::ModelStatus,
    name: &'static str,
    license: &'static str,
    url: &'static str,
    sha256: &'static str,
    size: u64,
}

fn vision_status(state: &AppState) -> VisionStatus {
    VisionStatus {
        model: crate::vision::status(&state.data_dir),
        name: crate::vision::NAME,
        license: crate::vision::LICENSE,
        url: crate::vision::URL,
        sha256: crate::vision::SHA256,
        size: crate::vision::SIZE,
    }
}

pub async fn get_vision(State(state): State<AppState>) -> Json<VisionStatus> {
    Json(vision_status(&state))
}

pub async fn download_vision(
    State(state): State<AppState>,
) -> Result<Json<VisionStatus>, ApiError> {
    let permit = DOWNLOAD
        .try_acquire()
        .map_err(|_| ApiError::Conflict("the vision model is already downloading".into()))?;
    let data_dir = state.data_dir.clone();
    // The permit goes with the download, which carries on if the client leaves.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::vision::download(&data_dir)
    })
    .await??;
    Ok(Json(vision_status(&state)))
}

#[derive(Deserialize)]
pub struct VisionImage {
    pub image: String,
}

pub async fn recognize_image(
    State(state): State<AppState>,
    Json(body): Json<VisionImage>,
) -> Result<Json<crate::vision::Recognition>, ApiError> {
    let bytes = data_url_bytes(&body.image, "The image could not be read.")?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err(ApiError::BadRequest(
            "An image must be a non-empty file of at most 8 MiB.".into(),
        ));
    }
    let model = crate::vision::model_path(&state.data_dir);
    if !model.exists() {
        return Err(ApiError::Unavailable("vision model is not installed"));
    }
    let permit = RECOGNIZE
        .acquire()
        .await
        .map_err(|e| ApiError::Internal(e.into()))?;
    let recognition = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::vision::recognize(&model, &bytes)
    })
    .await??;
    Ok(Json(recognition))
}
