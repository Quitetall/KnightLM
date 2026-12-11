use super::*;

pub async fn collections(State(state): State<AppState>) -> Result<Json<Vec<Collection>>, ApiError> {
    Ok(Json(state.with_db(|db| db.collections()).await?))
}

#[derive(Deserialize)]
pub struct CreateCollection {
    pub name: String,
}

pub async fn create_collection(
    State(state): State<AppState>,
    Json(body): Json<CreateCollection>,
) -> Result<(StatusCode, Json<Collection>), ApiError> {
    let c = state
        .with_db(move |db| db.create_collection(&body.name, None))
        .await?;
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
    if state
        .with_db(move |db| db.rename_collection(id, &body.name))
        .await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn delete_collection(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.with_db(move |db| db.delete_collection(id)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn add_to_collection(
    State(state): State<AppState>,
    Path((collection_id, game_id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    state
        .with_db(move |db| db.add_to_collection(collection_id, game_id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn players(State(state): State<AppState>) -> Result<Json<Vec<PlayerRow>>, ApiError> {
    Ok(Json(state.with_db(|db| db.players()).await?))
}

pub async fn events(State(state): State<AppState>) -> Result<Json<Vec<EventRow>>, ApiError> {
    Ok(Json(state.with_db(|db| db.events()).await?))
}
