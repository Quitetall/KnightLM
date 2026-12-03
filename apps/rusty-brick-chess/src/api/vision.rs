use super::*;

#[derive(Serialize)]
pub struct VisionStatus {
    pub installed: bool,
    pub path: String,
    pub bytes: u64,
    pub name: &'static str,
    pub license: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

fn vision_status(state: &AppState) -> VisionStatus {
    let status = crate::vision::status(&state.data_dir);
    VisionStatus {
        installed: status.installed,
        path: status.path,
        bytes: status.bytes,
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
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || crate::vision::download(&data_dir))
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(vision_status(&state)))
}

#[derive(Deserialize)]
pub struct VisionImage {
    pub image: String,
}

#[derive(Serialize)]
pub struct VisionResult {
    pub placement: String,
    pub confidence: f32,
    pub board: [f32; 4],
    pub detections: usize,
    pub turn: String,
}

pub async fn recognize_image(
    State(state): State<AppState>,
    Json(body): Json<VisionImage>,
) -> Result<Json<VisionResult>, ApiError> {
    use base64::Engine;
    let payload = body
        .image
        .split_once(',')
        .map(|(_, data)| data)
        .unwrap_or(&body.image);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("invalid image: {e}")))?;
    let model = crate::vision::model_path(&state.data_dir);
    let result = tokio::task::spawn_blocking(move || crate::vision::recognize(&model, &bytes))
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))??;
    Ok(Json(VisionResult {
        placement: result.placement,
        confidence: result.confidence,
        board: result.board,
        detections: result.detections,
        turn: result.turn,
    }))
}
