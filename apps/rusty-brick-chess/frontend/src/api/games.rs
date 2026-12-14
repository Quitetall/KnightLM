//! Games: fetching, listing, importing and editing.

use super::*;

pub use rbc_wire::GamesImported;
use rbc_wire::{
    AddTreeMove, GameQuery, NewAnnotation, PgnText, PositionQuery, QueryResponse, ReportQuery,
    TreeMoveAdded, TreePath, TruncateMoves,
};
pub use rbc_wire::{Annotation, EvalRow, EventRow, Game, GameTags, PlayerRow};

thread_local! {
    /// The database file this page's tabs show games of, once the page has let
    /// go of every game of another file (`handlers::library::keep_games_of`,
    /// `Session::settle_games`). A game id names another game in any other file.
    static GAMES_IN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The header the server checks an edit of a game against the open file by.
const DATABASE_HEADER: &str = "x-rbc-database";

/// Records that every game this page shows is in `open`, the file the server
/// has open as `databases` lists it.
pub fn games_are_in(open: &str) {
    GAMES_IN.set(Some(open.to_owned()));
}

impl Call {
    /// Sent as an edit of a game by id: it names the file the page's games are
    /// in, and the server refuses it when another window has opened another
    /// file since, instead of editing the game with that id there. That is
    /// the only conflict an edit of a game meets.
    pub(super) async fn on_game(self) -> Result<Response, String> {
        let request = self.0.map_err(|e| e.to_string())?;
        if let Some(file) = GAMES_IN.with_borrow(Clone::clone) {
            request.headers().set(DATABASE_HEADER, &encode(&file));
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        if response.status() == 409 {
            return Err(i18n::t(&page_lang(), "api.database_switched").into());
        }
        checked(response).await
    }
}

/// The game as an edit of it left it.
async fn edit_game(call: Call) -> Result<Game, String> {
    call.on_game()
        .await?
        .json()
        .await
        .map_err(|e| e.to_string())
}

pub async fn get_game(id: i64) -> Result<Game, String> {
    get(&format!("/api/games/{id}")).json().await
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

/// What a game's own PGN says about one move: its NAG glyphs and its comment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MoveNotes {
    pub glyphs: String,
    pub comment: Option<String>,
}

/// The notes of every move that has some, by tree path (the paths
/// `model::flatten_nodes` gives the same moves).
pub fn move_notes(nodes: &[PgnNode]) -> std::collections::HashMap<String, MoveNotes> {
    fn walk(
        nodes: &[PgnNode],
        prefix: &str,
        out: &mut std::collections::HashMap<String, MoveNotes>,
    ) {
        for (i, node) in nodes.iter().enumerate() {
            let path = format!("{prefix}{i}");
            let comment = [node.pre_comment.as_deref(), node.post_comment.as_deref()]
                .into_iter()
                .flatten()
                .map(without_commands)
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let glyphs: String = node.nags.iter().map(|&nag| nag_glyph(nag)).collect();
            if !glyphs.is_empty() || !comment.is_empty() {
                out.insert(
                    path.clone(),
                    MoveNotes {
                        glyphs,
                        comment: Some(comment).filter(|c| !c.is_empty()),
                    },
                );
            }
            for (j, variation) in node.variations.iter().enumerate() {
                walk(variation, &format!("{path}~{j}."), out);
            }
        }
    }
    let mut out = std::collections::HashMap::new();
    walk(nodes, "", &mut out);
    out
}

/// A comment without its `[%clk …]`, `[%eval …]` and other embedded commands,
/// which other parts of the page read and show themselves.
fn without_commands(comment: &str) -> String {
    let mut text = String::new();
    let mut rest = comment;
    while let Some(start) = rest.find("[%") {
        text.push_str(&rest[..start]);
        match rest[start..].find(']') {
            Some(end) => rest = &rest[start + end + 1..],
            None => rest = "",
        }
    }
    text.push_str(rest);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How a NAG reads next to its move: the usual glyph, or `$n` for the rest.
pub fn nag_glyph(nag: u32) -> String {
    match nag {
        1 => "!",
        2 => "?",
        3 => "!!",
        4 => "??",
        5 => "!?",
        6 => "?!",
        7 => "□",
        10 => "=",
        13 => "∞",
        14 => "⩲",
        15 => "⩱",
        16 => "±",
        17 => "∓",
        18 => "+−",
        19 => "−+",
        _ => return format!(" ${nag}"),
    }
    .to_owned()
}

pub fn game_pgn_url(id: i64) -> String {
    format!("/api/games/{id}/pgn")
}

pub async fn delete_game(id: i64) -> Result<(), String> {
    delete(&format!("/api/games/{id}"))
        .on_game()
        .await
        .map(drop)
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

/// Stores the games of `pgn` that can be replayed and skips the rest; refused
/// only when there is none to store.
pub async fn import_pgn(pgn: &str) -> Result<GamesImported, String> {
    let body = PgnText { pgn: pgn.into() };
    post("/api/games", &body).json().await
}

pub async fn import_pgn_ids(pgn: &str) -> Result<Vec<i64>, String> {
    Ok(import_pgn(pgn).await?.imported)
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
        .on_game()
        .await
        .map(drop)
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
    edit_game(patch(&format!("/api/games/{id}"), tags)).await
}

pub async fn truncate_moves(id: i64, ply: usize) -> Result<Game, String> {
    edit_game(post(
        &format!("/api/games/{id}/moves/truncate"),
        &TruncateMoves { ply },
    ))
    .await
}

pub async fn game_pgn_text(id: i64) -> Result<String, String> {
    get(&game_pgn_url(id)).text().await
}

pub async fn update_tree(id: i64, pgn: &str) -> Result<Game, String> {
    edit_game(put(
        &format!("/api/games/{id}/tree"),
        &PgnText { pgn: pgn.into() },
    ))
    .await
}

pub async fn delete_tree_node(id: i64, path: &str) -> Result<Game, String> {
    edit_game(post(
        &format!("/api/games/{id}/tree/delete"),
        &TreePath { path: path.into() },
    ))
    .await
}

pub async fn promote_variation(id: i64, path: &str) -> Result<Game, String> {
    edit_game(post(
        &format!("/api/games/{id}/tree/promote"),
        &TreePath { path: path.into() },
    ))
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
        .on_game()
        .await?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    Ok((added.game, added.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_own_comments_and_nags_are_read_by_tree_path() {
        let json = r#"[
            {"san":"e4","nags":[1],"post_comment":"Best by test [%clk 0:05:00]"},
            {"san":"e5","variations":[[{"san":"c5","nags":[5,14],"pre_comment":"[%eval 0.3]"}]]},
            {"san":"Nf3","post_comment":"[%clk 0:04:58]","nags":[146]}
        ]"#;
        let notes = move_notes(&parse_movetext(json));
        assert_eq!(
            notes.get("0"),
            Some(&MoveNotes {
                glyphs: "!".into(),
                comment: Some("Best by test".into()),
            })
        );
        assert_eq!(
            notes.get("1~0.0"),
            Some(&MoveNotes {
                glyphs: "!?⩲".into(),
                comment: None,
            })
        );
        assert_eq!(notes.get("2").map(|n| n.glyphs.as_str()), Some(" $146"));
        assert!(
            !notes.contains_key("1"),
            "a move with nothing to say has no notes"
        );
    }
}
