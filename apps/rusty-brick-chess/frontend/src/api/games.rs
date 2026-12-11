//! Games: fetching, listing, importing and editing.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct GameSummary {
    pub id: i64,
    pub event: Option<String>,
    pub date: Option<String>,
    pub white: String,
    pub black: String,
    pub result: String,
    pub moves: String,
    pub fen: String,
    pub ply_count: i64,
    #[serde(default)]
    pub variant: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameDetail {
    pub id: i64,
    pub event: Option<String>,
    pub site: Option<String>,
    pub date: Option<String>,
    pub round: Option<String>,
    pub white: String,
    pub black: String,
    pub white_elo: Option<i32>,
    pub black_elo: Option<i32>,
    pub result: String,
    pub fen: String,
    pub moves: String,
    pub movetext: Option<String>,
    pub time_control: Option<String>,
    #[serde(default)]
    pub variant: Option<String>,
}

pub async fn get_game(id: i64) -> Result<GameDetail, String> {
    get(&format!("/api/games/{id}")).json().await
}

pub async fn get_game_summary(id: i64) -> Result<GameSummary, String> {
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

#[derive(Debug, Clone, Deserialize)]
pub struct EvalRow {
    pub ply: i64,
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

pub async fn evals(id: i64, depth: Option<u32>) -> Result<Vec<EvalRow>, String> {
    let url = match depth {
        Some(d) => format!("/api/games/{id}/evals?depth={d}"),
        None => format!("/api/games/{id}/evals"),
    };
    get(&url).json().await
}

#[derive(Deserialize)]
struct QueryResponse {
    games: Vec<GameSummary>,
    total: i64,
}

#[derive(Debug, Clone, Default)]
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

pub async fn list_games(filters: &Filters) -> Result<(Vec<GameSummary>, i64), String> {
    let mut url = String::from("/api/games?limit=100");
    if !filters.player.trim().is_empty() {
        url.push_str(&format!("&player={}", encode(filters.player.trim())));
    }
    if let Some(event) = filters.event.as_deref().filter(|e| !e.is_empty()) {
        url.push_str(&format!("&event={}", encode(event)));
    }
    if let Some(id) = filters.collection {
        url.push_str(&format!("&collection_id={id}"));
    }
    if !filters.date_from.trim().is_empty() {
        url.push_str(&format!("&date_from={}", encode(filters.date_from.trim())));
    }
    if !filters.date_to.trim().is_empty() {
        url.push_str(&format!("&date_to={}", encode(filters.date_to.trim())));
    }
    if !filters.result.trim().is_empty() {
        url.push_str(&format!("&result={}", encode(filters.result.trim())));
    }
    if let Ok(min) = filters.elo_min.trim().parse::<i32>() {
        url.push_str(&format!("&elo_min={min}"));
    }
    if let Ok(max) = filters.elo_max.trim().parse::<i32>() {
        url.push_str(&format!("&elo_max={max}"));
    }
    if !filters.variant.trim().is_empty() && filters.variant != "any" {
        url.push_str(&format!("&variant={}", encode(filters.variant.trim())));
    }
    if !filters.sort.trim().is_empty() && filters.sort != "newest" {
        url.push_str(&format!("&sort={}", encode(filters.sort.trim())));
    }
    let r: QueryResponse = get(&url).json().await?;
    Ok((r.games, r.total))
}

pub async fn import_pgn(pgn: &str) -> Result<usize, String> {
    import_pgn_ids(pgn).await.map(|ids| ids.len())
}

pub async fn import_pgn_ids(pgn: &str) -> Result<Vec<i64>, String> {
    #[derive(Deserialize)]
    struct Imported {
        imported: Vec<i64>,
    }
    let result: Imported = post("/api/games", &json!({ "pgn": pgn })).json().await?;
    Ok(result.imported)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Annotation {
    pub ply: i64,
    pub path: Option<String>,
    pub comment: Option<String>,
    pub nag: Option<i64>,
    pub shapes: Option<String>,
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
    let body = json!({
        "game_id": game_id,
        "ply": ply,
        "path": path,
        "comment": comment,
        "nag": nag,
        "shapes": shapes,
    });
    post(&format!("/api/games/{game_id}/annotations"), &body)
        .done()
        .await
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerRow {
    pub name: String,
    pub elo: Option<i32>,
    pub games: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EventRow {
    pub name: String,
    pub games: i64,
}

pub async fn players() -> Result<Vec<PlayerRow>, String> {
    get("/api/players").json().await
}

pub async fn events() -> Result<Vec<EventRow>, String> {
    get("/api/events").json().await
}

pub async fn search_position(
    fen: &str,
    partial: bool,
    variant: &str,
) -> Result<Vec<GameSummary>, String> {
    get(&format!(
        "/api/positions?fen={}&partial={partial}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .json()
    .await
}

pub async fn save_tags(id: i64, tags: Value) -> Result<GameDetail, String> {
    patch(&format!("/api/games/{id}"), &tags).json().await
}

pub async fn truncate_moves(id: i64, ply: usize) -> Result<GameDetail, String> {
    post(
        &format!("/api/games/{id}/moves/truncate"),
        &json!({ "ply": ply }),
    )
    .json()
    .await
}

pub async fn game_pgn_text(id: i64) -> Result<String, String> {
    get(&game_pgn_url(id)).text().await
}

pub async fn update_tree(id: i64, pgn: &str) -> Result<GameDetail, String> {
    put(&format!("/api/games/{id}/tree"), &json!({ "pgn": pgn }))
        .json()
        .await
}

pub async fn delete_tree_node(id: i64, path: &str) -> Result<GameDetail, String> {
    post(
        &format!("/api/games/{id}/tree/delete"),
        &json!({ "path": path }),
    )
    .json()
    .await
}

pub async fn promote_variation(id: i64, path: &str) -> Result<GameDetail, String> {
    post(
        &format!("/api/games/{id}/tree/promote"),
        &json!({ "path": path }),
    )
    .json()
    .await
}

pub async fn add_tree_move(
    id: i64,
    parent: &str,
    san: &str,
    clock: Option<&str>,
) -> Result<(GameDetail, String), String> {
    #[derive(Deserialize)]
    struct Added {
        game: GameDetail,
        #[serde(default)]
        path: String,
    }
    let added: Added = post(
        &format!("/api/games/{id}/tree/add"),
        &json!({ "parent": parent, "san": san, "clock": clock }),
    )
    .json()
    .await?;
    Ok((added.game, added.path))
}
