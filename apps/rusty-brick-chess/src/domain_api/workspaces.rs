use super::*;
use rbc_wire::{
    BoardRevision, CopyBoard, CopyRevision, CreateBoard, CreateWorkspace, RenameWorkspace,
    ReparentBoard, UpdateBoard, WorkspaceListQuery,
};

pub async fn list_workspaces(
    State(state): State<AppState>,
    Query(query): Query<WorkspaceListQuery>,
) -> Result<Json<Vec<Workspace>>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                if query.archived {
                    db.archived_workspaces()
                } else {
                    db.workspaces(false)
                }
            })
            .await?,
    ))
}

pub async fn get_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    state
        .with_db(move |db| db.workspace(&id))
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn rename_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RenameWorkspace>,
) -> Result<Json<Workspace>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.rename_workspace(&id, &body.title))
            .await?,
    ))
}

pub async fn archive_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_workspace_archived(&id, true))
            .await?,
    ))
}

pub async fn restore_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_workspace_archived(&id, false))
            .await?,
    ))
}

pub async fn create_workspace(
    State(state): State<AppState>,
    Json(body): Json<CreateWorkspace>,
) -> Result<Json<Workspace>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.create_workspace(&body.title, &body.kind))
            .await?,
    ))
}

pub async fn list_boards(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Board>>, ApiError> {
    Ok(Json(
        state.with_db(move |db| db.boards("workspace", &id)).await?,
    ))
}

pub async fn create_board(
    State(state): State<AppState>,
    Json(body): Json<CreateBoard>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                db.create_board(
                    &body.parent_kind,
                    &body.parent_id,
                    &body.kind,
                    &body.title,
                    &body.start_fen,
                    &body.content_json,
                )
            })
            .await?,
    ))
}

pub async fn get_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    state
        .with_db(move |db| db.board(&id))
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn update_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBoard>,
) -> Result<Json<Board>, ApiError> {
    let db = state.db.clone();
    blocking(move || {
        db.update_board_content(
            &id,
            body.expected_revision,
            &body.content_json,
            Some("person"),
        )
    })
    .await?
    .map(Json)
    .map_err(write_error)
}

pub async fn copy_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CopyBoard>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| {
                db.copy_board(
                    &id,
                    body.parent_kind.as_deref(),
                    body.parent_id.as_deref(),
                    body.title.as_deref(),
                )
            })
            .await?,
    ))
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
    let db = state.db.clone();
    blocking(move || {
        db.reparent_board(
            &id,
            &body.parent_kind,
            &body.parent_id,
            body.expected_revision,
        )
    })
    .await?
    .map(Json)
    .map_err(write_error)
}

pub async fn lock_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_board_mutability(&id, "locked"))
            .await?,
    ))
}

pub async fn unlock_board(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.set_board_mutability(&id, "mutable"))
            .await?,
    ))
}

pub async fn board_revisions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<BoardRevision>>, ApiError> {
    Ok(Json(
        state.with_db(move |db| db.board_revisions(&id)).await?,
    ))
}

/// Open an old revision as a new board beside the original; the original and
/// its history are untouched.
pub async fn copy_board_revision(
    State(state): State<AppState>,
    Path((id, revision)): Path<(String, i64)>,
    Json(body): Json<CopyRevision>,
) -> Result<Json<Board>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.copy_board_revision(&id, revision, &body.title))
            .await?,
    ))
}
