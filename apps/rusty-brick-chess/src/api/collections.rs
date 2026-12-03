use super::*;

pub async fn collections(State(state): State<AppState>) -> Result<Json<Vec<Collection>>, ApiError> {
    Ok(Json(state.db.collections()?))
}

#[derive(Deserialize)]
pub struct CreateCollection {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

pub async fn create_collection(
    State(state): State<AppState>,
    Json(body): Json<CreateCollection>,
) -> Result<(StatusCode, Json<Collection>), ApiError> {
    let c = state
        .db
        .create_collection(&body.name, body.description.as_deref())?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[derive(Deserialize)]
pub struct RenameCollection {
    pub name: String,
}

pub async fn rename_collection(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RenameCollection>,
) -> Result<StatusCode, ApiError> {
    if state.db.rename_collection(id, &body.name)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn delete_collection(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.db.delete_collection(id)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn add_to_collection(
    State(state): State<AppState>,
    Path((collection_id, game_id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    state.db.add_to_collection(collection_id, game_id)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn players(State(state): State<AppState>) -> Result<Json<Vec<PlayerRow>>, ApiError> {
    Ok(Json(state.db.players()?))
}

pub async fn events(State(state): State<AppState>) -> Result<Json<Vec<EventRow>>, ApiError> {
    Ok(Json(state.db.events()?))
}
