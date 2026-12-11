//! Comparing the context a turn was sent with the context rebuilt today.
//!
//! Replay is only useful if it can say *what* changed. A turn stores the exact
//! compiled context it used; rebuilding it later and hashing the whole thing
//! answers "same or not", which is not enough to debug a drift. This diff names
//! the sections that appeared, vanished or changed, and gives each a digest so
//! a reader can see it is a different section rather than a different order.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::canonical::{canonical_json, sha256_hex};

/// One section whose content differs between the two contexts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionChange {
    /// The section id, for example `position` or `legal_moves`.
    pub id: String,
    /// `sha256:<hex>` of the stored content's canonical JSON.
    pub stored_sha256: String,
    /// The same of the rebuilt content.
    pub rebuilt_sha256: String,
}

/// How a stored context differs from a rebuilt one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextDiff {
    /// True when both hold the same sections with the same content.
    pub identical: bool,
    /// Section ids only the rebuilt context has.
    pub added: Vec<String>,
    /// Section ids only the stored context has.
    pub removed: Vec<String>,
    /// Section ids in both with different content.
    pub changed: Vec<SectionChange>,
}

/// Diff two compiled contexts (their canonical `data`, section by section).
///
/// Sections are matched by id, so their order does not matter. A context that is
/// not an object counts as having no sections.
pub fn diff_contexts(stored: &Value, rebuilt: &Value) -> ContextDiff {
    let empty = Map::new();
    let stored = stored.as_object().unwrap_or(&empty);
    let rebuilt = rebuilt.as_object().unwrap_or(&empty);

    let mut added = Vec::new();
    let mut changed = Vec::new();
    for (id, rebuilt) in rebuilt {
        match stored.get(id) {
            None => added.push(id.clone()),
            Some(stored) if stored != rebuilt => changed.push(SectionChange {
                id: id.clone(),
                stored_sha256: digest(stored),
                rebuilt_sha256: digest(rebuilt),
            }),
            Some(_) => {}
        }
    }
    let mut removed: Vec<String> = stored
        .keys()
        .filter(|id| !rebuilt.contains_key(*id))
        .cloned()
        .collect();

    // A stable reading order: the diff is shown, not just counted.
    added.sort();
    removed.sort();
    changed.sort_by(|a, b| a.id.cmp(&b.id));

    ContextDiff {
        identical: added.is_empty() && removed.is_empty() && changed.is_empty(),
        added,
        removed,
        changed,
    }
}

fn digest(value: &Value) -> String {
    format!("sha256:{}", sha256_hex(canonical_json(value).as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn identical_contexts_differ_in_nothing_whatever_the_key_order() {
        let stored = json!({"system": {"mode": "chat", "v": 1}, "position": {"fen": "start"}});
        let rebuilt = json!({"position": {"fen": "start"}, "system": {"v": 1, "mode": "chat"}});
        let diff = diff_contexts(&stored, &rebuilt);
        assert!(diff.identical);
        assert!(diff.added.is_empty() && diff.removed.is_empty() && diff.changed.is_empty());
    }

    #[test]
    fn added_and_removed_sections_are_named() {
        let stored = json!({"system": 1, "engine": {"score": 12}});
        let rebuilt = json!({"system": 1, "position": 3});
        let diff = diff_contexts(&stored, &rebuilt);
        assert!(!diff.identical);
        assert_eq!(diff.added, ["position"]);
        assert_eq!(diff.removed, ["engine"]);
        assert!(diff.changed.is_empty());
    }

    #[test]
    fn a_changed_section_is_named_with_both_digests() {
        let stored = json!({"position": {"fen": "start"}, "legal_moves": ["e4"]});
        let rebuilt = json!({"position": {"fen": "end"}, "legal_moves": ["e4"]});
        let diff = diff_contexts(&stored, &rebuilt);
        assert!(!diff.identical);
        let [change] = diff.changed.as_slice() else {
            panic!("only the position changed: {diff:?}");
        };
        assert_eq!(change.id, "position");
        assert!(change.stored_sha256.starts_with("sha256:"));
        assert_ne!(change.stored_sha256, change.rebuilt_sha256);
    }

    #[test]
    fn a_context_that_is_not_an_object_has_no_sections() {
        let diff = diff_contexts(&json!(null), &json!({"system": 1}));
        assert_eq!(diff.added, ["system"]);
        assert!(!diff.identical);
    }
}
