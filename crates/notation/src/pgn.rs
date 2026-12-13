//! PGN reading (via `pgn-reader`) and a small writer.
//!
//! `pgn-reader` is the streaming parser: tags, SAN, NAGs, comments, recursive
//! variations and outcomes. We collect them into a small AST (`PgnGame`) that
//! keeps the fidelity the viewer needs, and keep a compact writer for export.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use serde::{Deserialize, Serialize};

use pgn_reader::{Nag, Outcome, RawComment, RawTag, Reader, SanPlus, Skip, Visitor};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgnNode {
    pub san: String,
    pub nags: Vec<u32>,
    pub pre_comment: Option<String>,
    pub post_comment: Option<String>,
    pub variations: Vec<Vec<PgnNode>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgnGame {
    pub tags: BTreeMap<String, String>,
    pub movetext: Vec<PgnNode>,
    pub result: Option<String>,
}

#[derive(Debug)]
pub struct PgnError(pub String);

impl std::fmt::Display for PgnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for PgnError {}

/// Deeper variation nesting is refused while parsing: every later walk of the
/// tree (drop, clone, export, validation) recurses once per level, and a
/// crafted PGN could otherwise nest far enough to overflow the stack. Above
/// the 41 levels a stored tree can hold, so it refuses nothing that imports.
const MAX_PARSE_DEPTH: usize = 64;

#[derive(Default)]
struct Collector {
    tags: BTreeMap<String, String>,
    result: Option<String>,
    /// Stack of movetexts: index 0 is the main line; each variation pushes one.
    stack: Vec<Vec<PgnNode>>,
    /// A comment seen before the next move.
    pending_pre: Option<String>,
}

impl Collector {
    fn push_node(&mut self, node: PgnNode) {
        if let Some(level) = self.stack.last_mut() {
            level.push(node);
        }
    }
    fn last_mut(&mut self) -> Option<&mut PgnNode> {
        self.stack.last_mut().and_then(|v| v.last_mut())
    }
}

impl Visitor for Collector {
    type Tags = ();
    type Movetext = ();
    type Output = Result<PgnGame, PgnError>;

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        self.tags.clear();
        self.result = None;
        self.stack.clear();
        self.pending_pre = None;
        ControlFlow::Continue(())
    }

    fn tag(
        &mut self,
        _tags: &mut Self::Tags,
        name: &[u8],
        value: RawTag<'_>,
    ) -> ControlFlow<Self::Output> {
        self.tags.insert(
            String::from_utf8_lossy(name).into_owned(),
            String::from_utf8_lossy(value.as_bytes()).into_owned(),
        );
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, _tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        self.stack = vec![Vec::new()];
        ControlFlow::Continue(())
    }

    fn san(
        &mut self,
        _movetext: &mut Self::Movetext,
        san_plus: SanPlus,
    ) -> ControlFlow<Self::Output> {
        let pre = self.pending_pre.take();
        self.push_node(PgnNode {
            san: san_plus.to_string(),
            nags: Vec::new(),
            pre_comment: pre,
            post_comment: None,
            variations: Vec::new(),
        });
        ControlFlow::Continue(())
    }

    fn nag(&mut self, _movetext: &mut Self::Movetext, nag: Nag) -> ControlFlow<Self::Output> {
        if let Some(last) = self.last_mut() {
            last.nags.push(u32::from(nag.0));
        }
        ControlFlow::Continue(())
    }

    fn comment(
        &mut self,
        _movetext: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        let text = String::from_utf8_lossy(comment.as_bytes())
            .trim()
            .to_owned();
        if let Some(last) = self.last_mut() {
            match &mut last.post_comment {
                Some(prev) => {
                    prev.push(' ');
                    prev.push_str(&text);
                }
                None => last.post_comment = Some(text),
            }
        } else {
            self.pending_pre = Some(text);
        }
        ControlFlow::Continue(())
    }

    fn begin_variation(
        &mut self,
        _movetext: &mut Self::Movetext,
    ) -> ControlFlow<Self::Output, Skip> {
        if self.stack.len() > MAX_PARSE_DEPTH {
            return ControlFlow::Break(Err(PgnError(format!(
                "variations nested more than {MAX_PARSE_DEPTH} levels deep"
            ))));
        }
        // Descend into the variation rather than skipping it.
        self.stack.push(Vec::new());
        ControlFlow::Continue(Skip(false))
    }

    fn end_variation(&mut self, _movetext: &mut Self::Movetext) -> ControlFlow<Self::Output> {
        if self.stack.len() > 1 {
            let variation = self.stack.pop().unwrap_or_default();
            if let Some(parent_last) = self.stack.last_mut().and_then(|v| v.last_mut()) {
                parent_last.variations.push(variation);
            }
        }
        ControlFlow::Continue(())
    }

    fn outcome(
        &mut self,
        _movetext: &mut Self::Movetext,
        outcome: Outcome,
    ) -> ControlFlow<Self::Output> {
        self.result = Some(outcome.to_string());
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, _movetext: Self::Movetext) -> Self::Output {
        let movetext = if self.stack.is_empty() {
            Vec::new()
        } else {
            self.stack.remove(0)
        };
        Ok(PgnGame {
            tags: std::mem::take(&mut self.tags),
            movetext,
            result: self.result.take(),
        })
    }
}

/// Parse a single PGN game.
pub fn parse(input: &str) -> Result<PgnGame, PgnError> {
    let mut reader = Reader::new(input.as_bytes());
    let mut collector = Collector::default();
    match reader.read_game(&mut collector) {
        Ok(Some(game)) => game,
        Ok(None) => Ok(PgnGame {
            tags: BTreeMap::new(),
            movetext: Vec::new(),
            result: None,
        }),
        Err(e) => Err(PgnError(format!("PGN parse error: {e}"))),
    }
}

/// Parse every game in a potentially multi-game PGN stream.
pub fn parse_all(input: &[u8]) -> Result<Vec<PgnGame>, PgnError> {
    read_games(input).collect()
}

/// Read one game at a time without retaining the input or previous games.
pub fn read_games(input: impl std::io::Read) -> impl Iterator<Item = Result<PgnGame, PgnError>> {
    let mut reader = Reader::new(input);
    let mut collector = Collector::default();
    std::iter::from_fn(move || {
        reader.read_game(&mut collector).transpose().map(|game| {
            game.map_err(|e| PgnError(format!("PGN parse error: {e}")))
                .flatten()
        })
    })
}

pub fn write(game: &PgnGame) -> String {
    let mut out = String::new();
    for (k, v) in &game.tags {
        out.push_str(&format!("[{} \"{}\"]\n", k, v));
    }
    if !game.tags.is_empty() {
        out.push('\n');
    }
    write_nodes(&mut out, &game.movetext, 0);
    if let Some(r) = &game.result {
        out.push(' ');
        out.push_str(r);
    }
    out.push('\n');
    out
}

fn write_nodes(out: &mut String, nodes: &[PgnNode], start_ply: usize) {
    let mut line_start = true;
    let mut need_space = false;
    for (offset, node) in nodes.iter().enumerate() {
        let ply = start_ply + offset;
        if need_space {
            out.push(' ');
        }
        let number = ply / 2 + 1;
        if ply.is_multiple_of(2) {
            out.push_str(&format!("{number}. "));
        } else if line_start {
            out.push_str(&format!("{number}... "));
        }
        if let Some(pc) = &node.pre_comment {
            out.push_str(&format!("{{{}}} ", pc));
        }
        out.push_str(&node.san);
        for nag in &node.nags {
            out.push_str(&format!(" ${}", nag));
        }
        if let Some(c) = &node.post_comment {
            out.push_str(&format!(" {{{}}}", c));
        }
        if !node.variations.is_empty() {
            for var in &node.variations {
                out.push_str(" (");
                write_nodes(out, var, ply);
                out.push(')');
            }
            // The next mainline move follows a variation, so it needs its
            // move number spelled out again (PGN requires it after ")").
            line_start = true;
        } else {
            line_start = false;
        }
        need_space = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(levels: usize) -> String {
        format!("1. e4 {}{}", "(1. e4 ".repeat(levels), ")".repeat(levels))
    }

    fn depth(nodes: &[PgnNode]) -> usize {
        nodes
            .iter()
            .flat_map(|node| &node.variations)
            .map(|variation| 1 + depth(variation))
            .max()
            .unwrap_or(0)
    }

    /// A server blocking thread has a 2 MiB stack; a tree nested this deep
    /// would overflow it when walked or dropped.
    fn on_small_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(work)
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn variations_nested_past_the_limit_are_refused_not_a_crash() {
        let deep = nested(200_000);
        let (all, one) = on_small_stack(move || {
            (
                parse_all(deep.as_bytes()).map(drop).map_err(|e| e.0),
                parse(&deep).map(drop).map_err(|e| e.0),
            )
        });
        assert!(all.unwrap_err().contains("nested"));
        assert!(one.unwrap_err().contains("nested"));
    }

    #[test]
    fn nesting_up_to_the_limit_reads_whole() {
        let game = parse(&nested(MAX_PARSE_DEPTH)).unwrap();
        assert_eq!(depth(&game.movetext), MAX_PARSE_DEPTH);
        assert!(parse(&nested(MAX_PARSE_DEPTH + 1)).is_err());
    }

    #[test]
    fn the_game_after_a_refused_one_still_reads() {
        let text = format!("{} *\n\n1. d4 d5 *\n", nested(MAX_PARSE_DEPTH + 1));
        let games: Vec<_> = read_games(text.as_bytes()).collect();
        assert_eq!(games.len(), 2);
        assert!(games[0].is_err());
        let next = games[1].as_ref().unwrap();
        assert_eq!(next.movetext.len(), 2);
        assert_eq!(next.movetext[0].san, "d4");
    }
}
