//! PGN movetext tree editing and export.
use super::*;

impl Db {
    /// Replace the whole movetext tree from PGN text (variations allowed).
    pub fn update_pgn_tree(&self, id: i64, pgn: &str) -> Result<bool> {
        let Some(game) = self.get(id)? else {
            return Ok(false);
        };
        let games = knightlm_notation::pgn::parse_all(pgn.as_bytes())?;
        let Some(parsed) = games.into_iter().next() else {
            anyhow::bail!("no movetext");
        };
        let mut nodes = parsed.movetext;
        let (start, mode) = variant_start(&game.fen, game.variant.as_deref())?;
        let (sans, ucis) = validate_tree(&mut nodes, &start, mode)?;
        self.apply_tree(id, &nodes, &sans, &ucis)?;
        Ok(true)
    }

    /// Remove a node and everything after it in its own line.
    pub fn delete_tree_node(&self, id: i64, path: &str) -> Result<bool> {
        let Some(game) = self.get(id)? else {
            return Ok(false);
        };
        let mut nodes: Vec<knightlm_notation::pgn::PgnNode> = game
            .movetext
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        {
            let (line, idx) = resolve_tree_path(&mut nodes, path)?;
            let first_variation = line
                .get_mut(idx)
                .and_then(|node| (!node.variations.is_empty()).then(|| node.variations.remove(0)));
            line.truncate(idx);
            if let Some(variation) = first_variation {
                line.extend(variation);
            }
        }
        prune_tree(&mut nodes);
        let (start, mode) = variant_start(&game.fen, game.variant.as_deref())?;
        let (sans, ucis) = validate_tree(&mut nodes, &start, mode)?;
        self.apply_tree(id, &nodes, &sans, &ucis)?;
        Ok(true)
    }

    /// Promote a variation to the mainline; the old line becomes a variation.
    pub fn promote_variation(&self, id: i64, path: &str) -> Result<bool> {
        let Some(game) = self.get(id)? else {
            return Ok(false);
        };
        let Some((prefix, variation)) = path.rsplit_once('~') else {
            anyhow::bail!("not a variation");
        };
        let Some((j, _)) = variation.split_once('.') else {
            anyhow::bail!("bad variation path");
        };
        let j: usize = j.parse()?;
        let mut nodes: Vec<knightlm_notation::pgn::PgnNode> = game
            .movetext
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        {
            let (parent, at) = resolve_tree_path(&mut nodes, prefix)?;
            let old_line = parent.split_off(at);
            if old_line.is_empty() {
                anyhow::bail!("empty line");
            }
            let promoted = old_line[0]
                .variations
                .get(j)
                .cloned()
                .context("variation not found")?;
            let mut demoted = old_line;
            demoted[0].variations.remove(j);
            let mut promoted = promoted;
            if let Some(first) = promoted.first_mut() {
                first.variations.push(demoted);
            }
            parent.extend(promoted);
        }
        prune_tree(&mut nodes);
        let (start, mode) = variant_start(&game.fen, game.variant.as_deref())?;
        let (sans, ucis) = validate_tree(&mut nodes, &start, mode)?;
        self.apply_tree(id, &nodes, &sans, &ucis)?;
        Ok(true)
    }

    /// Play a move after `parent_path` (empty = start). Reuses an existing
    /// continuation when it matches, otherwise creates a variation. The clock
    /// is written into the node's PGN comment. Returns the node's tree path.
    pub fn add_tree_move(
        &self,
        id: i64,
        parent_path: &str,
        san: &str,
        clock: Option<&str>,
    ) -> Result<(Game, String)> {
        let Some(game) = self.get(id)? else {
            anyhow::bail!("game not found");
        };
        let mut nodes: Vec<knightlm_notation::pgn::PgnNode> = game
            .movetext
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let (start, mode) = variant_start(&game.fen, game.variant.as_deref())?;
        let line_sans = sans_along_path(&nodes, parent_path, &start, mode)?;
        let position = play_sans(&start, &line_sans, mode)?;
        let parsed = SanPlus::from_ascii(san.as_bytes())?;
        let mv = parsed
            .san
            .to_move(&position)
            .with_context(|| format!("illegal move: {san}"))?;
        let canonical = SanPlus::from_move(position.clone(), mv).to_string();

        let (new_path, existing) = if parent_path.is_empty() {
            match nodes.first() {
                Some(next) if next.san == canonical => ("0".to_owned(), true),
                Some(_) => {
                    let mut node = new_node(&canonical, clock);
                    // A new first move is an alternative to the existing one.
                    node.variations.clear();
                    let branch = vec![node];
                    let at = 0usize;
                    let existing_node = &mut nodes[at];
                    existing_node.variations.push(branch);
                    let j = existing_node.variations.len() - 1;
                    (format!("0~{j}.0"), false)
                }
                None => {
                    nodes.push(new_node(&canonical, clock));
                    ("0".to_owned(), false)
                }
            }
        } else {
            let (line, idx) = resolve_tree_path(&mut nodes, parent_path)?;
            match line.get(idx + 1) {
                Some(next) if next.san == canonical => {
                    if let Some(clock) = clock {
                        set_clock_comment(&mut line[idx + 1], clock);
                    }
                    (next_child_path(parent_path, idx + 1), true)
                }
                Some(_) => {
                    let next_path = next_child_path(parent_path, idx + 1);
                    let mut node = new_node(&canonical, clock);
                    node.variations.clear();
                    let branch = vec![node];
                    let next = &mut line[idx + 1];
                    next.variations.push(branch);
                    let j = next.variations.len() - 1;
                    (format!("{next_path}~{j}.0"), false)
                }
                None => {
                    line.push(new_node(&canonical, clock));
                    (next_child_path(parent_path, idx + 1), false)
                }
            }
        };
        if let Some(clock) = clock.filter(|_| existing) {
            let (line, idx) = resolve_tree_path(&mut nodes, &new_path)?;
            set_clock_comment(&mut line[idx], clock);
        }
        prune_tree(&mut nodes);
        let (sans, ucis) = validate_tree(&mut nodes, &start, mode)?;
        self.apply_tree(id, &nodes, &sans, &ucis)?;
        let game = self.get(id)?.context("game")?;
        Ok((game, new_path))
    }

    pub(crate) fn apply_tree(
        &self,
        id: i64,
        nodes: &[knightlm_notation::pgn::PgnNode],
        sans: &[String],
        ucis: &[String],
    ) -> Result<()> {
        let movetext = serde_json::to_string(nodes)?;
        let Some(game) = self.get(id)? else {
            anyhow::bail!("game not found");
        };
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE games SET moves = ?2, movetext = ?3, ply_count = ?4 WHERE id = ?1",
            params![id, sans.join(" "), movetext, sans.len() as i64],
        )?;
        for table in ["positions", "evals", "game_reviews", "annotations"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE game_id = ?1"),
                params![id],
            )?;
        }
        index_positions(
            &tx,
            id,
            &game.fen,
            ucis,
            &game.variant.clone().unwrap_or_else(|| "standard".into()),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Export one game as PGN, preserving variations, comments and NAGs.
    pub fn export_pgn(&self, id: i64) -> Result<Option<String>> {
        let (game, annotations) = {
            let conn = self.conn.lock().expect("db lock");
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
        if game.fen != "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1" {
            tags.insert("FEN".into(), game.fen.clone());
            tags.insert("SetUp".into(), "1".into());
        }
        if let Some(other) = &game.other {
            for (k, v) in other {
                tags.insert(k.clone(), v.clone());
            }
        }
        let mut movetext = game
            .movetext
            .as_deref()
            .and_then(|json| {
                serde_json::from_str::<Vec<knightlm_notation::pgn::PgnNode>>(json).ok()
            })
            .unwrap_or_else(|| {
                game.moves
                    .split_whitespace()
                    .map(|san| knightlm_notation::pgn::PgnNode {
                        san: san.to_owned(),
                        nags: Vec::new(),
                        pre_comment: None,
                        post_comment: None,
                        variations: Vec::new(),
                    })
                    .collect()
            });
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

pub(crate) fn new_node(san: &str, clock: Option<&str>) -> knightlm_notation::pgn::PgnNode {
    knightlm_notation::pgn::PgnNode {
        san: san.to_owned(),
        nags: Vec::new(),
        pre_comment: None,
        post_comment: clock.map(|c| format!("[%clk {c}]")),
        variations: Vec::new(),
    }
}

pub(crate) fn set_clock_comment(node: &mut knightlm_notation::pgn::PgnNode, clock: &str) {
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

pub(crate) fn next_child_path(parent: &str, index: usize) -> String {
    if parent.is_empty() {
        return index.to_string();
    }
    if let Some((base, last)) = parent.rsplit_once('.')
        && let Ok(last) = last.parse::<usize>()
    {
        return format!("{base}.{}", last + 1);
    }
    parent
        .parse::<usize>()
        .map(|p| (p + 1).to_string())
        .unwrap_or_else(|_| index.to_string())
}

pub(crate) fn sans_along_path(
    nodes: &[knightlm_notation::pgn::PgnNode],
    path: &str,
    start: &shakmaty::variant::VariantPosition,
    mode: CastlingMode,
) -> Result<Vec<String>> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let (first, rest) = split_tree_path(path)?;
    let mut out = Vec::new();
    let mut line = nodes;
    let mut idx = first;
    let mut segments = rest.as_slice();
    loop {
        for node in line.iter().take(idx + 1) {
            out.push(node.san.clone());
        }
        if segments.is_empty() {
            break;
        }
        let (variation, node) = segments[0];
        let owner = line.get(idx).context("move not found")?;
        line = owner.variations.get(variation).context("variation")?;
        idx = node;
        segments = &segments[1..];
    }
    // Validate on the way out so callers get a canonical position.
    let _ = play_sans(start, &out, mode)?;
    Ok(out)
}

pub(crate) fn play_sans(
    pos: &shakmaty::variant::VariantPosition,
    sans: &[String],
    _mode: CastlingMode,
) -> Result<shakmaty::variant::VariantPosition> {
    let mut pos = pos.clone();
    for san in sans {
        let mv = SanPlus::from_ascii(san.as_bytes())?.san.to_move(&pos)?;
        pos = pos.play(mv)?;
    }
    Ok(pos)
}

pub(crate) fn split_tree_path(path: &str) -> Result<(usize, Vec<(usize, usize)>)> {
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

pub(crate) fn resolve_tree_path<'a>(
    nodes: &'a mut Vec<knightlm_notation::pgn::PgnNode>,
    path: &str,
) -> Result<(&'a mut Vec<knightlm_notation::pgn::PgnNode>, usize)> {
    fn walk<'a>(
        line: &'a mut Vec<knightlm_notation::pgn::PgnNode>,
        idx: usize,
        rest: &[(usize, usize)],
    ) -> Result<(&'a mut Vec<knightlm_notation::pgn::PgnNode>, usize)> {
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

pub(crate) fn pgn_shape_comments(json: &str) -> Vec<String> {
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

pub(crate) fn prune_tree(nodes: &mut [knightlm_notation::pgn::PgnNode]) {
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
) -> Result<(shakmaty::variant::VariantPosition, CastlingMode)> {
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

pub(crate) fn validate_tree(
    nodes: &mut [knightlm_notation::pgn::PgnNode],
    start: &shakmaty::variant::VariantPosition,
    mode: CastlingMode,
) -> Result<(Vec<String>, Vec<String>)> {
    let mut position = start.clone();
    let mut sans = Vec::new();
    let mut ucis = Vec::new();
    for node in nodes.iter_mut() {
        let mv = SanPlus::from_ascii(node.san.as_bytes())?
            .san
            .to_move(&position)
            .with_context(|| format!("illegal move: {}", node.san))?;
        let san = SanPlus::from_move(position.clone(), mv).to_string();
        node.san = san.clone();
        for variation in &mut node.variations {
            validate_tree(variation, &position, mode)?;
        }
        ucis.push(UciMove::from_move(mv, mode).to_string());
        sans.push(san);
        position = position.play(mv)?;
    }
    Ok((sans, ucis))
}
