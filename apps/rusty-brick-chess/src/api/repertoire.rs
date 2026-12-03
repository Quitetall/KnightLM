use super::*;

#[derive(Deserialize)]
pub struct RepertoireBody {
    pub name: String,
    pub color: String,
}

pub async fn repertoires(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_db::Repertoire>>, ApiError> {
    Ok(Json(state.db.repertoires()?))
}

pub async fn create_repertoire(
    State(state): State<AppState>,
    Json(body): Json<RepertoireBody>,
) -> Result<(StatusCode, Json<rbc_db::Repertoire>), ApiError> {
    let rep = state.db.create_repertoire(&body.name, &body.color)?;
    Ok((StatusCode::CREATED, Json(rep)))
}

pub async fn delete_repertoire(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.db.delete_repertoire(id)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

#[derive(Deserialize)]
pub struct RepertoireImport {
    pub pgn: String,
}

pub async fn import_repertoire(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RepertoireImport>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let added = state.db.import_repertoire_pgn(id, &body.pgn)?;
    Ok(Json(serde_json::json!({ "imported": added })))
}

pub async fn import_repertoire_game(
    State(state): State<AppState>,
    Path((repertoire_id, game_id)): Path<(i64, i64)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pgn = state.db.export_pgn(game_id)?.ok_or(ApiError::NotFound)?;
    let added = state.db.import_repertoire_pgn(repertoire_id, &pgn)?;
    Ok(Json(serde_json::json!({ "imported": added })))
}

pub async fn next_repertoire_card(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Option<rbc_db::RepertoireCard>>, ApiError> {
    Ok(Json(state.db.next_repertoire_card(id)?))
}

#[derive(Deserialize)]
pub struct ReviewBody {
    pub card_id: i64,
    pub correct: bool,
}

pub async fn review_repertoire_card(
    State(state): State<AppState>,
    Json(body): Json<ReviewBody>,
) -> Result<Json<rbc_db::RepertoireCard>, ApiError> {
    Ok(Json(
        state
            .db
            .review_repertoire_card(body.card_id, body.correct)?,
    ))
}
