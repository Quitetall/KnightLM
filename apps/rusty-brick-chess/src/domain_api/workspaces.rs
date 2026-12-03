use super::*;

#[derive(Deserialize)]
pub struct CreateWorkspace {
    pub title: String,
    #[serde(default = "default_workspace_kind")]
    pub kind: String,
}

fn default_workspace_kind() -> String {
    "analysis".into()
}

#[derive(Deserialize)]
pub struct UpdateWorkspace {
    pub title: Option<String>,
    pub active_board_id: Option<String>,
}

pub async fn list_workspaces(
    State(state): State<AppState>,
) -> Result<Json<Vec<Workspace>>, ApiError> {
    Ok(Json(state.db.workspaces(true)?))
}

pub async fn create_workspace(
    State(state): State<AppState>,
    Json(body): Json<CreateWorkspace>,
) -> Result<Json<Workspace>, ApiError> {
    Ok(Json(state.db.create_workspace(&body.title, &body.kind)?))
}

pub async fn get_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    state.db.workspace(&id)?.map(Json).ok_or(ApiError::NotFound)
}

pub async fn update_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateWorkspace>,
) -> Result<Json<Workspace>, ApiError> {
    let active = body
        .active_board_id
        .as_deref()
        .map(|value| if value.is_empty() { None } else { Some(value) });
    Ok(Json(state.db.update_workspace(
        &id,
        body.title.as_deref(),
        active,
    )?))
}

pub async fn delete_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.db.archive_workspace(&id)?;
    Ok(Json(serde_json::json!({ "archived": true })))
}

#[derive(Deserialize)]
pub struct CreateBoard {
    pub parent_kind: String,
    pub parent_id: String,
    #[serde(default = "default_board_kind")]
    pub kind: String,
    pub title: String,
    pub start_fen: String,
    #[serde(default = "default_content")]
    pub content_json: String,
}

fn default_board_kind() -> String {
    "analysis".into()
}

fn default_content() -> String {
    "{}".into()
}

pub async fn list_boards(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Board>>, ApiError> {
    Ok(Json(state.db.boards("workspace", &id)?))
}

pub async fn create_board(
    State(state): State<AppState>,
    Json(body): Json<CreateBoard>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(state.db.create_board(
        &body.parent_kind,
        &body.parent_id,
        &body.kind,
        &body.title,
        &body.start_fen,
        &body.content_json,
    )?))
}

pub async fn get_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    state.db.board(&id)?.map(Json).ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
pub struct UpdateBoard {
    pub expected_revision: i64,
    pub content_json: String,
    pub actor: Option<String>,
}

pub async fn update_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBoard>,
) -> Result<Json<Board>, ApiError> {
    state
        .db
        .update_board_content(
            &id,
            body.expected_revision,
            &body.content_json,
            body.actor.as_deref(),
        )
        .map(Json)
        .map_err(write_error)
}

#[derive(Deserialize, Default)]
pub struct CopyBoard {
    pub parent_kind: Option<String>,
    pub parent_id: Option<String>,
    pub title: Option<String>,
}

pub async fn copy_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CopyBoard>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(state.db.copy_board(
        &id,
        body.parent_kind.as_deref(),
        body.parent_id.as_deref(),
        body.title.as_deref(),
    )?))
}

#[derive(Deserialize)]
pub struct ReparentBoard {
    pub parent_kind: String,
    pub parent_id: String,
    /// The revision the caller saw; a board that moved on is a conflict.
    pub expected_revision: i64,
}

/// Move a board to another parent.
///
/// One parent only: a board is in exactly one workspace or study chapter, and
/// moving it is a revision-checked write rather than a copy.
pub async fn reparent_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ReparentBoard>,
) -> Result<Json<Board>, ApiError> {
    let board = state
        .db
        .reparent_board(
            &id,
            &body.parent_kind,
            &body.parent_id,
            body.expected_revision,
        )
        .map_err(write_error)?;
    Ok(Json(board))
}

pub async fn lock_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(state.db.set_board_mutability(&id, "locked")?))
}

pub async fn unlock_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(state.db.set_board_mutability(&id, "mutable")?))
}
