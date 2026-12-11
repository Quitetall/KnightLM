use super::*;
use rbc_wire::{CardReview, Imported, NewRepertoire, PgnText};

pub async fn repertoires(
    State(state): State<AppState>,
) -> Result<Json<Vec<rbc_db::Repertoire>>, ApiError> {
    Ok(Json(state.with_db(|db| db.repertoires()).await?))
}

pub async fn create_repertoire(
    State(state): State<AppState>,
    Json(body): Json<NewRepertoire>,
) -> Result<(StatusCode, Json<rbc_db::Repertoire>), ApiError> {
    let rep = state
        .with_db(move |db| db.create_repertoire(&body.name, &body.color))
        .await?;
    Ok((StatusCode::CREATED, Json(rep)))
}

pub async fn delete_repertoire(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state.with_db(move |db| db.delete_repertoire(id)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn import_repertoire(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PgnText>,
) -> Result<Json<Imported>, ApiError> {
    let imported = state
        .with_db(move |db| db.import_repertoire_pgn(id, &body.pgn))
        .await?;
    Ok(Json(Imported { imported }))
}

pub async fn import_repertoire_game(
    State(state): State<AppState>,
    Path((repertoire_id, game_id)): Path<(i64, i64)>,
) -> Result<Json<Imported>, ApiError> {
    let imported = state
        .with_db(move |db| match db.export_pgn(game_id)? {
            Some(pgn) => db.import_repertoire_pgn(repertoire_id, &pgn).map(Some),
            None => Ok(None),
        })
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(Imported { imported }))
}

pub async fn next_repertoire_card(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Option<rbc_db::RepertoireCard>>, ApiError> {
    Ok(Json(
        state.with_db(move |db| db.next_repertoire_card(id)).await?,
    ))
}

pub async fn review_repertoire_card(
    State(state): State<AppState>,
    Json(body): Json<CardReview>,
) -> Result<Json<rbc_db::RepertoireCard>, ApiError> {
    Ok(Json(
        state
            .with_db(move |db| db.review_repertoire_card(body.card_id, body.correct))
            .await?,
    ))
}
