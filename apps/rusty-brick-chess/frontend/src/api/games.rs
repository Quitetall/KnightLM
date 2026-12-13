//! Games: fetching, listing, importing and editing.

use super::*;

use rbc_wire::{
    AddTreeMove, GameQuery, GamesImported, NewAnnotation, PgnText, PositionQuery, QueryResponse,
    ReportQuery, TreeMoveAdded, TreePath, TruncateMoves,
};
pub use rbc_wire::{Annotation, EvalRow, EventRow, Game, GameTags, PlayerRow};

pub async fn get_game(id: i64) -> Result<Game, String> {
    get(&format!("/api/games/{id}")).json().await
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PgnNode {
    pub san: String,
    #[serde(default)]
    pub pre_comment: Option<String>,
    #[serde(default)]
    pub post_comment: Option<String>,
    #[serde(default)]
    pub variations: Vec<Vec<PgnNode>>,
}

pub fn parse_movetext(json: &str) -> Vec<PgnNode> {
    serde_json::from_str(json).unwrap_or_default()
}

pub fn game_pgn_url(id: i64) -> String {
    format!("/api/games/{id}/pgn")
}

pub async fn delete_game(id: i64) -> Result<(), String> {
    delete(&format!("/api/games/{id}")).done().await
}

pub async fn evals(id: i64, depth: Option<u32>) -> Result<Vec<EvalRow>, String> {
    get_with(&format!("/api/games/{id}/evals"), &ReportQuery { depth })
        .json()
        .await
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    pub player: String,
    pub event: Option<String>,
    pub collection: Option<i64>,
    pub date_from: String,
    pub date_to: String,
    pub result: String,
    pub elo_min: String,
    pub elo_max: String,
    pub variant: String,
    pub sort: String,
}

impl Filters {
    /// What `GET /api/games` is asked for: the page of 100 games these filters
    /// keep that starts at `offset`. A blank field, `any` variant and `newest`
    /// order are left out.
    pub(super) fn query(&self, offset: usize) -> GameQuery {
        let filled = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        GameQuery {
            player: filled(&self.player),
            event: self.event.clone().filter(|event| !event.is_empty()),
            collection_id: self.collection,
            date_from: filled(&self.date_from),
            date_to: filled(&self.date_to),
            result: filled(&self.result),
            elo_min: self.elo_min.trim().parse().ok(),
            elo_max: self.elo_max.trim().parse().ok(),
            variant: filled(&self.variant).filter(|_| self.variant != "any"),
            sort: filled(&self.sort).filter(|_| self.sort != "newest"),
            limit: Some(PAGE as u32),
            offset: (offset > 0).then_some(offset as u32),
            ..GameQuery::default()
        }
    }
}

/// How many games one Library page holds.
pub const PAGE: usize = 100;

/// The page of games `filters` keep that starts at `offset`, and how many
/// they keep in all.
pub async fn list_games(filters: &Filters, offset: usize) -> Result<(Vec<Game>, i64), String> {
    let r: QueryResponse = get_with("/api/games", &filters.query(offset))
        .json()
        .await?;
    Ok((r.games, r.total))
}

pub async fn import_pgn(pgn: &str) -> Result<usize, String> {
    import_pgn_ids(pgn).await.map(|ids| ids.len())
}

pub async fn import_pgn_ids(pgn: &str) -> Result<Vec<i64>, String> {
    let body = PgnText { pgn: pgn.into() };
    let result: GamesImported = post("/api/games", &body).json().await?;
    Ok(result.imported)
}

pub async fn annotations(game_id: i64) -> Result<Vec<Annotation>, String> {
    get(&format!("/api/games/{game_id}/annotations"))
        .json()
        .await
}

pub async fn add_annotation(
    game_id: i64,
    ply: i64,
    path: Option<String>,
    comment: Option<String>,
    nag: Option<i64>,
    shapes: Option<String>,
) -> Result<(), String> {
    let body = NewAnnotation {
        ply,
        path,
        comment,
        nag,
        shapes,
    };
    post(&format!("/api/games/{game_id}/annotations"), &body)
        .done()
        .await
}

pub async fn players() -> Result<Vec<PlayerRow>, String> {
    get("/api/players").json().await
}

pub async fn events() -> Result<Vec<EventRow>, String> {
    get("/api/events").json().await
}

pub async fn search_position(fen: &str, partial: bool, variant: &str) -> Result<Vec<Game>, String> {
    let query = PositionQuery {
        fen: fen.into(),
        partial,
        variant: Some(variant.into()),
    };
    get_with("/api/positions", &query).json().await
}

pub async fn save_tags(id: i64, tags: &GameTags) -> Result<Game, String> {
    patch(&format!("/api/games/{id}"), tags).json().await
}

pub async fn truncate_moves(id: i64, ply: usize) -> Result<Game, String> {
    post(
        &format!("/api/games/{id}/moves/truncate"),
        &TruncateMoves { ply },
    )
    .json()
    .await
}

pub async fn game_pgn_text(id: i64) -> Result<String, String> {
    get(&game_pgn_url(id)).text().await
}

pub async fn update_tree(id: i64, pgn: &str) -> Result<Game, String> {
    put(
        &format!("/api/games/{id}/tree"),
        &PgnText { pgn: pgn.into() },
    )
    .json()
    .await
}

pub async fn delete_tree_node(id: i64, path: &str) -> Result<Game, String> {
    post(
        &format!("/api/games/{id}/tree/delete"),
        &TreePath { path: path.into() },
    )
    .json()
    .await
}

pub async fn promote_variation(id: i64, path: &str) -> Result<Game, String> {
    post(
        &format!("/api/games/{id}/tree/promote"),
        &TreePath { path: path.into() },
    )
    .json()
    .await
}

pub async fn add_tree_move(
    id: i64,
    parent: &str,
    san: &str,
    clock: Option<&str>,
) -> Result<(Game, String), String> {
    let body = AddTreeMove {
        parent: parent.into(),
        san: san.into(),
        clock: clock.map(str::to_owned),
    };
    let added: TreeMoveAdded = post(&format!("/api/games/{id}/tree/add"), &body)
        .json()
        .await?;
    Ok((added.game, added.path))
}
