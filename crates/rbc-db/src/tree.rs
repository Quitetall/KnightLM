//! PGN movetext tree editing and export.

use anyhow::{Context, Result};
use knightlm_core::state::{START_FEN, parse_variant_fen, variant_for_name};
use knightlm_notation::pgn::PgnNode;
use rusqlite::params;
use serde::Deserialize;
use shakmaty::variant::VariantPosition;
use shakmaty::{CastlingMode, Position, san::SanPlus, uci::UciMove};
use std::collections::{BTreeMap, HashMap};

use crate::annotations::game_annotations;
use crate::explorer::adjust_opening_index;
use crate::games::get_game;
use crate::positions::index_positions;
use crate::refusal::invalid;
use crate::{Db, Refusal};
use rbc_wire::Game;

/// The deepest variation nesting a stored tree can have and still be read back:
/// serde_json refuses JSON nested past 127 levels, and a node at variation level
/// k puts its own arrays at depth 3 + 3k.
const MAX_VARIATION_DEPTH: usize = 41;

/// A NAG is a byte (PGN's `$n`), so a larger one can mark the node a note is
/// on while an edit moves nodes about: the mark goes wherever its node goes.
/// The marks come off before the tree is stored.
const NOTE_MARK: u32 = 256;

/// What a movetext edit starts from.
enum Start {
    Stored,
    /// The stored tree, or just its main line when it cannot be read back.
    Readable,
    /// Movetext that replaces the stored tree, notes and all: the Edit moves
    /// box it comes from is filled by `export_pgn`, which writes each note into
    /// the text. Keeping the annotation rows as well would store every note
    /// twice, and bring back one taken out of the text.
    Replacement(Vec<PgnNode>),
}

impl Db {
    /// Replace the whole movetext tree from PGN text (variations allowed).
    pub fn update_pgn_tree(&self, id: i64, pgn: &str) -> Result<bool> {
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes()).map_err(invalid)?;
        let Some(parsed) = games.into_iter().next() else {
            anyhow::bail!(Refusal::Invalid("no movetext".into()));
        };
        check_variation_depth(&parsed.movetext)?;
        let edited = self.edit_movetext(
            id,
            Start::Replacement(parsed.movetext),
            |nodes, (start, mode)| validate_tree(nodes, start, *mode, true).map(drop),
        )?;
        Ok(edited.is_some())
    }

    /// Remove a node and everything after it in its own line. Its first
    /// alternative takes its place, and the others stay alternatives to that.
    pub fn delete_tree_node(&self, id: i64, path: &str) -> Result<bool> {
        let edited = self.edit_movetext(id, Start::Stored, |nodes, _| {
            let (line, idx) = resolve_tree_path(nodes, path)?;
            let mut alternatives = std::mem::take(&mut line[idx].variations)
                .into_iter()
                .filter(|variation| !variation.is_empty());
            line.truncate(idx);
            if let Some(mut first) = alternatives.next() {
                first[0].variations.extend(alternatives);
                line.extend(first);
            }
            prune_tree(nodes);
            Ok(())
        })?;
        Ok(edited.is_some())
    }

    /// Promote a variation to the mainline; the old line becomes a variation.
    pub fn promote_variation(&self, id: i64, path: &str) -> Result<bool> {
        let edited = self.edit_movetext(id, Start::Stored, |nodes, _| {
            let (prefix, variation) = path.rsplit_once('~').context("not a variation")?;
            let (j, _) = variation.split_once('.').context("bad variation path")?;
            let j: usize = j.parse().context("bad variation path")?;
            let (parent, at) = resolve_tree_path(nodes, prefix)?;
            let mut demoted = parent.split_off(at);
            anyhow::ensure!(j < demoted[0].variations.len(), "variation not found");
            let mut promoted = demoted[0].variations.remove(j);
            if let Some(first) = promoted.first_mut() {
                first.variations.push(demoted);
            }
            parent.extend(promoted);
            prune_tree(nodes);
            Ok(())
        })?;
        Ok(edited.is_some())
    }

    /// Keep the first `ply` moves of the main line, with the variations,
    /// comments and annotations on them, and drop everything after.
    pub fn truncate_mainline(&self, id: i64, ply: usize) -> Result<bool> {
        let edited = self.edit_movetext(id, Start::Readable, |nodes, _| {
            nodes.truncate(ply);
            Ok(())
        })?;
        Ok(edited.is_some())
    }

    /// Play a move after `parent_path` (empty = start). Reuses the continuation
    /// or the variation that starts with it, otherwise creates a variation. The
    /// clock is written into the node's PGN comment. Returns the node's tree path.
    pub fn add_tree_move(
        &self,
        id: i64,
        parent_path: &str,
        san: &str,
        clock: Option<&str>,
    ) -> Result<(Game, String)> {
        self.edit_movetext(id, Start::Stored, |nodes, (start, _)| {
            let position = position_after(nodes, parent_path, start)?;
            let mv = SanPlus::from_ascii(san.as_bytes())?
                .san
                .to_move(&position)
                .with_context(|| format!("illegal move: {san}"))?;
            let canonical = SanPlus::from_move(position, mv).to_string();
            let (line, at) = if parent_path.is_empty() {
                (nodes, 0)
            } else {
                let (line, parent) = resolve_tree_path(nodes, parent_path)?;
                (line, parent + 1)
            };
            let path = match parent_path.rsplit_once('.') {
                Some((variation, _)) => format!("{variation}.{at}"),
                None => at.to_string(),
            };
            match line.get_mut(at) {
                None => line.push(new_node(&canonical, clock)),
                Some(next) if next.san == canonical => {
                    if let Some(clock) = clock {
                        set_clock_comment(next, clock);
                    }
                }
                // Another move is recorded here: this one is an alternative to it.
                Some(next) => {
                    let known = next
                        .variations
                        .iter()
                        .position(|line| line.first().is_some_and(|first| first.san == canonical));
                    let j = match known {
                        Some(j) => {
                            if let Some(clock) = clock {
                                set_clock_comment(&mut next.variations[j][0], clock);
                            }
                            j
                        }
                        None => {
                            next.variations.push(vec![new_node(&canonical, clock)]);
                            next.variations.len() - 1
                        }
                    };
                    return Ok(format!("{path}~{j}.0"));
                }
            }
            Ok(path)
        })?
        .map(|(path, game)| (game, path))
        .ok_or_else(|| Refusal::NotFound("game not found".into()).into())
    }

    /// Change a game's movetext and everything derived from it in one
    /// transaction, so an edit made meanwhile is never overwritten, and return
    /// what `edit` returned with the game as it now is. `None` when there is no
    /// such game.
    ///
    /// An annotation stays on its move wherever the edit puts it, and goes only
    /// with the move: it names the move by a path, and paths shift when a
    /// variation is promoted or a move before it is deleted.
    fn edit_movetext<R>(
        &self,
        id: i64,
        from: Start,
        edit: impl FnOnce(&mut Vec<PgnNode>, &(VariantPosition, CastlingMode)) -> Result<R>,
    ) -> Result<Option<(R, Game)>> {
        self.write(|tx| {
            let Some(mut game) = get_game(tx, id)? else {
                return Ok(None);
            };
            let (mut nodes, notes) = match from {
                Start::Stored => (stored_tree(&game)?, game_annotations(tx, id)?),
                Start::Readable => (readable_tree(&game), game_annotations(tx, id)?),
                Start::Replacement(nodes) => {
                    tx.execute("DELETE FROM annotations WHERE game_id = ?1", [id])?;
                    (nodes, Vec::new())
                }
            };
            let start = variant_start(&game.fen, game.variant.as_deref())?;
            // Each note's mark goes with its node; one that names no move of
            // the tree is left as it is.
            let mut marked = Vec::new();
            for note in notes {
                let path = match note.path.filter(|path| !path.is_empty()) {
                    Some(path) => path,
                    // A note with no path names main-line move `ply`.
                    None => note.ply.to_string(),
                };
                if let Ok((line, at)) = resolve_tree_path(&mut nodes, &path) {
                    line[at].nags.push(NOTE_MARK + marked.len() as u32);
                    marked.push((note.id, path));
                }
            }
            // The stored game is sound, so what fails here is what the caller asked for.
            let out = edit(&mut nodes, &start).map_err(invalid)?;
            check_variation_depth(&nodes)?;
            let mut found = HashMap::new();
            if !marked.is_empty() {
                take_marks(&mut nodes, "", 0, &mut found);
            }
            let (sans, ucis) =
                validate_tree(&mut nodes, &start.0, start.1, false).map_err(invalid)?;
            game.moves = sans.join(" ");
            game.movetext = Some(serde_json::to_string(&nodes)?);
            game.ply_count = sans.len() as i64;
            adjust_opening_index(tx, id, -1)?;
            tx.execute(
                "UPDATE games SET moves = ?2, movetext = ?3, ply_count = ?4 WHERE id = ?1",
                params![id, game.moves, game.movetext, game.ply_count],
            )?;
            for table in ["positions", "evals", "game_reviews"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE game_id = ?1"),
                    params![id],
                )?;
            }
            for (mark, (note, was)) in (NOTE_MARK..).zip(marked) {
                match found.remove(&mark) {
                    Some((now, _)) if now == was => {}
                    Some((now, ply)) => {
                        tx.execute(
                            "UPDATE annotations SET path = ?2, ply = ?3 WHERE id = ?1",
                            params![note, now, ply as i64],
                        )?;
                    }
                    None => {
                        tx.execute("DELETE FROM annotations WHERE id = ?1", [note])?;
                    }
                }
            }
            index_positions(
                tx,
                id,
                &game.fen,
                &ucis,
                game.variant.as_deref().unwrap_or("standard"),
            )?;
            adjust_opening_index(tx, id, 1)?;
            Ok(Some((out, game)))
        })
    }

    /// Export one game as PGN, preserving variations, comments and NAGs.
    pub fn export_pgn(&self, id: i64) -> Result<Option<String>> {
        let (game, annotations) = {
            let conn = self.conn();
            let Some(game) = get_game(&conn, id)? else {
                return Ok(None);
            };
            (game, game_annotations(&conn, id)?)
        };
        let mut tags: BTreeMap<String, String> = BTreeMap::new();
        let pairs = [
            ("Event", &game.event),
            ("Site", &game.site),
            ("Date", &game.date),
            ("Round", &game.round),
            ("TimeControl", &game.time_control),
        ];
        for (k, v) in pairs {
            if let Some(v) = v {
                tags.insert(k.to_owned(), v.clone());
            }
        }
        tags.insert("White".into(), game.white.clone());
        tags.insert("Black".into(), game.black.clone());
        tags.insert("Result".into(), game.result.clone());
        if let Some(elo) = game.white_elo {
            tags.insert("WhiteElo".into(), elo.to_string());
        }
        if let Some(elo) = game.black_elo {
            tags.insert("BlackElo".into(), elo.to_string());
        }
        if game.fen != START_FEN {
            tags.insert("FEN".into(), game.fen.clone());
            tags.insert("SetUp".into(), "1".into());
        }
        if let Some(other) = &game.other {
            for (k, v) in other {
                tags.insert(k.clone(), v.clone());
            }
        }
        let mut movetext = readable_tree(&game);
        for annotation in annotations {
            let node = match annotation.path.as_deref().filter(|path| !path.is_empty()) {
                Some(path) => resolve_tree_path(&mut movetext, path)
                    .ok()
                    .map(|(line, index)| &mut line[index]),
                None => usize::try_from(annotation.ply)
                    .ok()
                    .and_then(|index| movetext.get_mut(index)),
            };
            let Some(node) = node else { continue };
            if let Some(nag) = annotation.nag.and_then(|nag| u8::try_from(nag).ok())
                && nag > 0
                && !node.nags.contains(&u32::from(nag))
            {
                node.nags.push(u32::from(nag));
            }
            let mut additions = Vec::new();
            if let Some(comment) = annotation
                .comment
                .filter(|comment| !comment.trim().is_empty())
            {
                additions.push(comment.replace('{', "(").replace('}', ")"));
            }
            if let Some(shapes) = annotation.shapes {
                additions.extend(pgn_shape_comments(&shapes));
            }
            if !additions.is_empty() {
                let comment = node.post_comment.get_or_insert_with(String::new);
                if !comment.is_empty() {
                    comment.push(' ');
                }
                comment.push_str(&additions.join(" "));
            }
        }
        let out = knightlm_notation::pgn::PgnGame {
            tags,
            movetext,
            result: Some(game.result.clone()),
        };
        Ok(Some(knightlm_notation::pgn::write(&out)))
    }
}

/// A game's movetext tree. An archive game has only its main line.
fn stored_tree(game: &Game) -> Result<Vec<PgnNode>> {
    match game.movetext.as_deref() {
        Some(json) => Ok(serde_json::from_str(json)?),
        None => Ok(mainline_nodes(&game.moves)),
    }
}

/// A game's movetext tree, or just its main line when an older build stored the
/// tree nested too deep to be read back.
fn readable_tree(game: &Game) -> Vec<PgnNode> {
    stored_tree(game).unwrap_or_else(|_| mainline_nodes(&game.moves))
}

/// Space-separated SAN as a line with no variations or comments.
pub(crate) fn mainline_nodes(moves: &str) -> Vec<PgnNode> {
    moves
        .split_whitespace()
        .map(|san| new_node(san, None))
        .collect()
}

fn new_node(san: &str, clock: Option<&str>) -> PgnNode {
    PgnNode {
        san: san.to_owned(),
        nags: Vec::new(),
        pre_comment: None,
        post_comment: clock.map(|c| format!("[%clk {c}]")),
        variations: Vec::new(),
    }
}

fn set_clock_comment(node: &mut PgnNode, clock: &str) {
    let tag = format!("[%clk {clock}]");
    let comment = node.post_comment.get_or_insert_with(String::new);
    if let Some(start) = comment.find("[%clk ")
        && let Some(end) = comment[start..].find(']')
    {
        comment.replace_range(start..start + end + 1, &tag);
        return;
    }
    if !comment.is_empty() {
        comment.push(' ');
    }
    comment.push_str(&tag);
}

/// The position after the node at `path` (empty = the start). A variation on a
/// node replaces that node's move, so it continues from the moves before it.
fn position_after(
    nodes: &[PgnNode],
    path: &str,
    start: &VariantPosition,
) -> Result<VariantPosition> {
    let mut position = start.clone();
    let mut play = |line: &[PgnNode]| -> Result<()> {
        for node in line {
            let mv = SanPlus::from_ascii(node.san.as_bytes())?
                .san
                .to_move(&position)?;
            position.play_unchecked(mv);
        }
        Ok(())
    };
    if !path.is_empty() {
        let (mut idx, variations) = split_tree_path(path)?;
        let mut line = nodes;
        for (variation, node) in variations {
            let replaced = line.get(idx).context("move not found")?;
            play(&line[..idx])?;
            line = replaced
                .variations
                .get(variation)
                .context("variation not found")?;
            idx = node;
        }
        play(line.get(..=idx).context("move not found")?)?;
    }
    Ok(position)
}

/// Takes the marks [`NOTE_MARK`] put on nodes off again, and finds where
/// each marked node is now: its path, and how many moves lead to it.
fn take_marks(
    line: &mut [PgnNode],
    prefix: &str,
    ply: usize,
    found: &mut HashMap<u32, (String, usize)>,
) {
    for (i, node) in line.iter_mut().enumerate() {
        node.nags.retain(|&nag| {
            if nag >= NOTE_MARK {
                found.insert(nag, (format!("{prefix}{i}"), ply + i));
            }
            nag < NOTE_MARK
        });
        for (j, variation) in node.variations.iter_mut().enumerate() {
            take_marks(variation, &format!("{prefix}{i}~{j}."), ply + i, found);
        }
    }
}

fn split_tree_path(path: &str) -> Result<(usize, Vec<(usize, usize)>)> {
    let mut segments = path.split('~');
    let first = segments
        .next()
        .unwrap_or("0")
        .parse::<usize>()
        .context("bad path")?;
    let mut rest = Vec::new();
    for segment in segments {
        let mut parts = segment.split('.');
        let j = parts.next().context("bad variation")?.parse::<usize>()?;
        let i = parts
            .next()
            .context("bad variation node")?
            .parse::<usize>()?;
        rest.push((j, i));
    }
    Ok((first, rest))
}

fn resolve_tree_path<'a>(
    nodes: &'a mut Vec<PgnNode>,
    path: &str,
) -> Result<(&'a mut Vec<PgnNode>, usize)> {
    fn walk<'a>(
        line: &'a mut Vec<PgnNode>,
        idx: usize,
        rest: &[(usize, usize)],
    ) -> Result<(&'a mut Vec<PgnNode>, usize)> {
        if rest.is_empty() {
            anyhow::ensure!(idx < line.len(), "move not found");
            return Ok((line, idx));
        }
        let (variation, node) = rest[0];
        let owner = line.get_mut(idx).context("move not found")?;
        let branch = owner
            .variations
            .get_mut(variation)
            .context("variation not found")?;
        walk(branch, node, &rest[1..])
    }
    let (first, rest) = split_tree_path(path)?;
    walk(nodes, first, &rest)
}

fn pgn_shape_comments(json: &str) -> Vec<String> {
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum PgnShape {
        Arrow {
            from: String,
            to: String,
            color: String,
        },
        Circle {
            square: String,
            color: String,
        },
        #[serde(other)]
        Other,
    }

    let color_code = |color: &str| match color {
        "green" => Some('G'),
        "red" => Some('R'),
        "blue" => Some('B'),
        "yellow" => Some('Y'),
        _ => None,
    };
    let square = |name: &str| matches!(name.as_bytes(), [b'a'..=b'h', b'1'..=b'8']);
    let mut arrows = Vec::new();
    let mut circles = Vec::new();
    for shape in serde_json::from_str::<Vec<PgnShape>>(json).unwrap_or_default() {
        match shape {
            PgnShape::Arrow { from, to, color } if square(&from) && square(&to) => {
                if let Some(code) = color_code(&color) {
                    arrows.push(format!("{code}{from}{to}"));
                }
            }
            PgnShape::Circle {
                square: name,
                color,
            } if square(&name) => {
                if let Some(code) = color_code(&color) {
                    circles.push(format!("{code}{name}"));
                }
            }
            _ => {}
        }
    }
    [("cal", arrows), ("csl", circles)]
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(tag, items)| format!("[%{tag} {}]", items.join(",")))
        .collect()
}

fn prune_tree(nodes: &mut [PgnNode]) {
    for node in nodes.iter_mut() {
        node.variations.retain(|line| !line.is_empty());
        for variation in &mut node.variations {
            prune_tree(variation);
        }
    }
}

pub(crate) fn variant_start(
    fen: &str,
    variant: Option<&str>,
) -> Result<(VariantPosition, CastlingMode)> {
    let name = variant.unwrap_or("standard");
    let variant = variant_for_name(name);
    let mode = if variant == shakmaty::variant::Variant::Chess {
        if name.eq_ignore_ascii_case("chess960") {
            shakmaty::CastlingMode::Chess960
        } else {
            knightlm_core::state::castling_mode_for_fen(fen)
        }
    } else {
        CastlingMode::Standard
    };
    parse_variant_fen(fen, variant, mode)
}

/// Refuses a tree nested deeper than [`MAX_VARIATION_DEPTH`]. Iterative, so a
/// deep tree cannot exhaust the stack here; ask before any recursive walk.
pub(crate) fn check_variation_depth(nodes: &[PgnNode]) -> Result<()> {
    let mut pending = vec![(nodes, 0)];
    while let Some((line, depth)) = pending.pop() {
        for variation in line.iter().flat_map(|node| &node.variations) {
            anyhow::ensure!(
                depth < MAX_VARIATION_DEPTH,
                Refusal::Invalid(format!(
                    "variations nested more than {MAX_VARIATION_DEPTH} levels deep are not supported"
                ))
            );
            pending.push((variation, depth + 1));
        }
    }
    Ok(())
}

/// Check the moves of a tree, rewrite its SAN in canonical form, and return the
/// main line as SAN and as UCI.
///
/// An import checks only the main line, so a stored variation may hold a null
/// move or another that cannot be played. Unless `strict`, it stays as it is.
pub(crate) fn validate_tree(
    nodes: &mut [PgnNode],
    start: &VariantPosition,
    mode: CastlingMode,
    strict: bool,
) -> Result<(Vec<String>, Vec<String>)> {
    let mut position = start.clone();
    let mut sans = Vec::new();
    let mut ucis = Vec::new();
    for node in nodes.iter_mut() {
        let mv = SanPlus::from_ascii(node.san.as_bytes())
            .with_context(|| format!("invalid SAN: {}", node.san))?
            .san
            .to_move(&position)
            .with_context(|| format!("illegal move: {}", node.san))?;
        let san = SanPlus::from_move(position.clone(), mv).to_string();
        node.san = san.clone();
        for variation in &mut node.variations {
            let checked = validate_tree(variation, &position, mode, strict);
            if strict {
                checked?;
            }
        }
        ucis.push(UciMove::from_move(mv, mode).to_string());
        sans.push(san);
        position = position.play(mv)?;
    }
    Ok((sans, ucis))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pgn_nested_past_the_parser_limit_is_refused_on_a_server_sized_stack() {
        let refusals = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let deep = format!(
                    "1. e4 {}{} *",
                    "(1. e4 ".repeat(200_000),
                    ")".repeat(200_000)
                );
                let db = Db::open_memory().unwrap();
                let id = db.import_pgn("1. e4 e5 *", None).unwrap()[0];
                let refused = |error: anyhow::Error| error.downcast::<Refusal>().unwrap();
                (
                    refused(db.import_pgn(&deep, None).unwrap_err()),
                    refused(db.update_pgn_tree(id, &deep).unwrap_err()),
                    refused(db.import_pgn_lenient(&deep, None).unwrap_err()),
                )
            })
            .unwrap()
            .join()
            .unwrap();
        for refusal in [refusals.0, refusals.1, refusals.2] {
            assert!(
                matches!(&refusal, Refusal::Invalid(why) if why.contains("nested")),
                "{refusal:?}"
            );
        }
    }
}
