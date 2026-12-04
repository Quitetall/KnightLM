//! Games: fetching, listing, importing and editing.

use super::*;

#[derive(Debug, Clone, Deserialize)]
pub struct GameSummary {
    pub id: i64,
    pub event: Option<String>,
    pub site: Option<String>,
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
    pub ply_count: i64,
    pub time_control: Option<String>,
    pub other: Option<serde_json::Value>,
    #[serde(default)]
    pub variant: Option<String>,
}

pub async fn get_game(id: i64) -> Result<GameDetail, String> {
    game_by_id(id).await
}

pub async fn get_game_summary(id: i64) -> Result<GameSummary, String> {
    game_by_id(id).await
}

async fn game_by_id<T: serde::de::DeserializeOwned>(id: i64) -> Result<T, String> {
    let resp = Request::get(&format!("/api/games/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PgnNode {
    pub san: String,
    #[serde(default)]
    pub nags: Vec<u32>,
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
    let resp = Request::delete(&format!("/api/games/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        Err(resp.text().await.unwrap_or_default())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct EvalRow {
    pub ply: i64,
    pub depth: u32,
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

pub async fn evals(id: i64, depth: Option<u32>) -> Result<Vec<EvalRow>, String> {
    let url = match depth {
        Some(d) => format!("/api/games/{id}/evals?depth={d}"),
        None => format!("/api/games/{id}/evals"),
    };
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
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
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let r: QueryResponse = resp.json().await.map_err(|e| e.to_string())?;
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
    let resp = Request::post("/api/games")
        .json(&serde_json::json!({ "pgn": pgn }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let result: Imported = resp.json().await.map_err(|e| e.to_string())?;
    Ok(result.imported)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Annotation {
    pub id: i64,
    pub game_id: i64,
    pub ply: i64,
    pub path: Option<String>,
    pub comment: Option<String>,
    pub nag: Option<i64>,
    pub shapes: Option<String>,
}

pub async fn annotations(game_id: i64) -> Result<Vec<Annotation>, String> {
    let resp = Request::get(&format!("/api/games/{game_id}/annotations"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn add_annotation(
    game_id: i64,
    ply: i64,
    path: Option<String>,
    comment: Option<String>,
    nag: Option<i64>,
    shapes: Option<String>,
) -> Result<(), String> {
    let resp = Request::post(&format!("/api/games/{game_id}/annotations"))
        .json(&serde_json::json!({
            "game_id": game_id,
            "ply": ply,
            "path": path,
            "comment": comment,
            "nag": nag,
            "shapes": shapes,
        }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    Ok(())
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
    let resp = Request::get("/api/players")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn events() -> Result<Vec<EventRow>, String> {
    let resp = Request::get("/api/events")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn search_position(
    fen: &str,
    partial: bool,
    variant: &str,
) -> Result<Vec<GameSummary>, String> {
    let resp = Request::get(&format!(
        "/api/positions?fen={}&partial={partial}&variant={}",
        encode(fen),
        encode(variant)
    ))
    .send()
    .await
    .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn save_tags(id: i64, tags: serde_json::Value) -> Result<GameDetail, String> {
    let resp = Request::patch(&format!("/api/games/{id}"))
        .json(&tags)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn update_moves(id: i64, moves: &str) -> Result<GameDetail, String> {
    let resp = Request::post(&format!("/api/games/{id}/moves"))
        .json(&serde_json::json!({ "moves": moves }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn truncate_moves(id: i64, ply: usize) -> Result<GameDetail, String> {
    let resp = Request::post(&format!("/api/games/{id}/moves/truncate"))
        .json(&serde_json::json!({ "ply": ply }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn game_pgn_text(id: i64) -> Result<String, String> {
    let resp = Request::get(&format!("/api/games/{id}/pgn"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.text().await.map_err(|e| e.to_string())
}

pub async fn update_tree(id: i64, pgn: &str) -> Result<GameDetail, String> {
    let resp = Request::put(&format!("/api/games/{id}/tree"))
        .json(&serde_json::json!({ "pgn": pgn }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn delete_tree_node(id: i64, path: &str) -> Result<GameDetail, String> {
    let resp = Request::post(&format!("/api/games/{id}/tree/delete"))
        .json(&serde_json::json!({ "path": path }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn promote_variation(id: i64, path: &str) -> Result<GameDetail, String> {
    let resp = Request::post(&format!("/api/games/{id}/tree/promote"))
        .json(&serde_json::json!({ "path": path }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn add_tree_move(
    id: i64,
    parent: &str,
    san: &str,
    clock: Option<&str>,
) -> Result<(GameDetail, String), String> {
    let resp = Request::post(&format!("/api/games/{id}/tree/add"))
        .json(&serde_json::json!({ "parent": parent, "san": san, "clock": clock }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let game: GameDetail = serde_json::from_value(v["game"].clone()).map_err(|e| e.to_string())?;
    Ok((game, v["path"].as_str().unwrap_or_default().to_owned()))
}
