//! Your own chess, for Home: your record, how accurately you have been playing,
//! the openings you get and the moves you could have played better.
//!
//! "You" is the name Play gives a person, the player chosen as your account in
//! your profile, and the accounts you linked. The record counts every game
//! under those names; recent games, openings and mistakes come from your newest
//! games under each. Accuracy and mistakes come from the reviews kept in the
//! database; nothing here runs an engine.

use super::*;
use brick_chess_analysis::{GameReport, LabelCounts, MoveLabel};

/// Your latest games shown one by one.
const RECENT: usize = 20;
const OPENINGS: usize = 6;
const MISTAKES: usize = 30;
/// So one bad game does not fill the list.
const MISTAKES_PER_GAME: usize = 3;
/// Openings are named within the first moves.
const BOOK_PLIES: usize = 30;

#[derive(Serialize, Default)]
pub struct You {
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    /// Newest first.
    pub recent: Vec<YourGame>,
    pub openings: Vec<YourOpening>,
    /// Newest game first.
    pub mistakes: Vec<YourMistake>,
}

#[derive(Serialize)]
pub struct YourGame {
    pub id: i64,
    pub white: String,
    pub black: String,
    /// Whether you had White.
    pub as_white: bool,
    pub date: Option<String>,
    /// `won`, `drawn`, `lost` or `unfinished`.
    pub outcome: &'static str,
    pub opening: Option<String>,
    /// `None` until the game is reviewed.
    pub accuracy: Option<f64>,
    pub their_accuracy: Option<f64>,
    /// The position the game ended in, for a picture of it (standard chess only).
    pub fen: Option<String>,
    /// The review's labels for your moves, `None` until the game is reviewed.
    pub counts: Option<LabelCounts>,
}

#[derive(Serialize)]
pub struct YourOpening {
    pub name: String,
    pub as_white: bool,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
}

#[derive(Serialize)]
pub struct YourMistake {
    pub game_id: i64,
    pub ply: usize,
    /// The position you had to move in.
    pub fen: String,
    pub as_white: bool,
    pub opponent: String,
    pub played: String,
    /// The engine's move, in UCI.
    pub best: String,
}

fn outcome(result: &str, as_white: bool) -> &'static str {
    match (result, as_white) {
        ("1-0", true) | ("0-1", false) => "won",
        ("1-0", false) | ("0-1", true) => "lost",
        ("1/2-1/2", _) => "drawn",
        _ => "unfinished",
    }
}

/// A standard game's positions, the start first, up to the first move that does
/// not play. Empty for a variant.
fn positions(game: &Game, plies: usize) -> Vec<String> {
    let standard = game
        .variant
        .as_deref()
        .is_none_or(|v| v.is_empty() || v == "standard");
    if !standard {
        return Vec::new();
    }
    let Ok((mut pos, _)) = knightlm_core::state::parse_chess(&game.fen) else {
        return Vec::new();
    };
    let fen = |pos: &Chess| Fen::from_position(pos, EnPassantMode::Legal).to_string();
    let mut out = vec![fen(&pos)];
    for san in game.moves.split_whitespace().take(plies) {
        let Some(next) = SanPlus::from_ascii(san.as_bytes())
            .ok()
            .and_then(|s| s.san.to_move(&pos).ok())
            .and_then(|m| pos.clone().play(m).ok())
        else {
            break;
        };
        pos = next;
        out.push(fen(&pos));
    }
    out
}

/// The opening family: "Sicilian Defense: Najdorf Variation" is a Sicilian.
fn opening(fens: &[String]) -> Option<String> {
    let name = fens
        .iter()
        .skip(1)
        .take(BOOK_PLIES)
        .rev()
        .find_map(|fen| rbc_db::classify_opening(fen))?
        .name;
    Some(name.split(':').next().unwrap_or(&name).to_owned())
}

/// The review of a game, if one is kept and is about these moves. Reviews
/// stored before a review was checked against its game can be about older moves.
fn review(db: &Db, game: &Game) -> anyhow::Result<Option<GameReport>> {
    let report = db
        .review(game.id)?
        .and_then(|json| serde_json::from_str::<GameReport>(&json).ok());
    Ok(report.filter(|r| {
        r.moves
            .iter()
            .map(|m| m.san.as_str())
            .eq(game.moves.split_whitespace())
    }))
}

fn mistakes(game: &Game, as_white: bool, report: &GameReport) -> Vec<YourMistake> {
    let fens = positions(game, usize::MAX);
    let turn = if as_white { "w" } else { "b" };
    report
        .moves
        .iter()
        .enumerate()
        .filter_map(|(ply, m)| {
            let fen = fens.get(ply)?;
            let best = m.best_move.clone().filter(|b| b.len() >= 4)?;
            let wrong = matches!(m.lichess, MoveLabel::Mistake | MoveLabel::Blunder);
            let yours = fen.split_whitespace().nth(1) == Some(turn);
            (wrong && yours && best != m.uci).then(|| YourMistake {
                game_id: game.id,
                ply,
                fen: fen.clone(),
                as_white,
                opponent: if as_white { &game.black } else { &game.white }.clone(),
                played: m.san.clone(),
                best,
            })
        })
        .take(MISTAKES_PER_GAME)
        .collect()
}

fn your_names(db: &Db, player: Option<String>) -> anyhow::Result<Vec<String>> {
    let stored = db.settings()?;
    let mut names = vec!["You".to_owned()];
    names.extend(player.or_else(|| stored.get("profile_player").cloned()));
    for key in ["lichess_user", "chesscom_user"] {
        names.extend(stored.get(key).cloned());
    }
    // The account's own spelling of the name, which is what its games carry.
    for key in ["lichess_profile", "chesscom_profile"] {
        names.extend(
            stored
                .get(key)
                .and_then(|raw| serde_json::from_str::<crate::accounts::Profile>(raw).ok())
                .map(|profile| profile.username),
        );
    }
    names.retain(|name| !name.trim().is_empty());
    names.sort();
    names.dedup();
    Ok(names)
}

#[derive(Deserialize)]
pub struct YouQuery {
    /// The player chosen in the profile, before it is saved.
    #[serde(default)]
    pub player: Option<String>,
}

pub async fn you(
    State(state): State<AppState>,
    Query(q): Query<YouQuery>,
) -> Result<Json<You>, ApiError> {
    Ok(Json(
        state.with_db(move |db| your_chess(db, q.player)).await?,
    ))
}

fn your_chess(db: &Db, player: Option<String>) -> anyhow::Result<You> {
    let names = your_names(db, player)?;
    let is_you = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    let mut games: BTreeMap<i64, Game> = BTreeMap::new();
    for name in &names {
        let found = db.query(&GameQuery {
            player: Some(name.clone()),
            limit: Some(500),
            ..Default::default()
        })?;
        games.extend(found.games.into_iter().map(|g| (g.id, g)));
    }
    let record = db.player_record(&names)?;
    let count = |n: i64| usize::try_from(n).unwrap_or(0);
    let mut out = You {
        wins: count(record.wins),
        draws: count(record.draws),
        losses: count(record.losses),
        ..You::default()
    };
    let mut openings: BTreeMap<(String, bool), YourOpening> = BTreeMap::new();
    for game in games.values().rev() {
        let as_white = is_you(&game.white);
        if as_white && is_you(&game.black) {
            continue;
        }
        let outcome = outcome(&game.result, as_white);
        let name = opening(&positions(game, BOOK_PLIES));
        let tally = match outcome {
            "won" => Some([1, 0, 0]),
            "drawn" => Some([0, 1, 0]),
            "lost" => Some([0, 0, 1]),
            _ => None,
        };
        if let (Some([w, d, l]), Some(name)) = (tally, &name) {
            let row = openings
                .entry((name.clone(), as_white))
                .or_insert_with(|| YourOpening {
                    name: name.clone(),
                    as_white,
                    wins: 0,
                    draws: 0,
                    losses: 0,
                });
            row.wins += w;
            row.draws += d;
            row.losses += l;
        }
        let listed = out.recent.len() < RECENT;
        if !listed && out.mistakes.len() >= MISTAKES {
            continue;
        }
        let report = review(db, game)?;
        if let Some(report) = &report {
            let room = MISTAKES - out.mistakes.len();
            out.mistakes
                .extend(mistakes(game, as_white, report).into_iter().take(room));
        }
        if listed {
            let counts = report.as_ref().map(|r| {
                if as_white {
                    r.white_counts.clone()
                } else {
                    r.black_counts.clone()
                }
            });
            let (white, black) =
                report.map_or((None, None), |r| (r.white_accuracy, r.black_accuracy));
            let (accuracy, their_accuracy) = if as_white {
                (white, black)
            } else {
                (black, white)
            };
            out.recent.push(YourGame {
                id: game.id,
                white: game.white.clone(),
                black: game.black.clone(),
                as_white,
                date: game.date.clone(),
                outcome,
                opening: name,
                accuracy,
                their_accuracy,
                fen: positions(game, usize::MAX).pop(),
                counts,
            });
        }
    }
    out.openings = openings.into_values().collect();
    out.openings
        .sort_by_key(|o| std::cmp::Reverse(o.wins + o.draws + o.losses));
    out.openings.truncate(OPENINGS);
    Ok(out)
}
