//! The context an assistant turn is sent with, as `rbc_context` compiles it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One rendered section. `content` is the canonical text; `data` is the
/// structured form for tooling and training.
///
/// A compiled context's hash covers its sections as they serialize, and every
/// stored turn keeps that hash: a renamed, retyped or added field changes the
/// hash of every context compiled after it, and an added field without a
/// default no longer reads from the turns already stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextSection {
    pub id: String,
    pub version: u32,
    pub priority: u8,
    pub required: bool,
    pub content: String,
    pub data: Option<Value>,
    pub tokens: u32,
    pub included: bool,
    pub truncated: bool,
}

/// What the Assistant shows of a compiled context: its hash, its size and its
/// sections. The send route answers with it; the compile route and each stored
/// turn's `_rbc_packet` hold the whole `rbc_context::CompiledContext`, which
/// reads as this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextSummary {
    pub sha256: String,
    pub spec_id: String,
    pub spec_version: u32,
    pub tokens: u32,
    pub sections: Vec<ContextSection>,
}

/// One section whose content differs between the two contexts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionChange {
    /// The section id, for example `position` or `legal_moves`.
    pub id: String,
    /// `sha256:<hex>` of the stored content's canonical JSON.
    pub stored_sha256: String,
    /// The same of the rebuilt content.
    pub rebuilt_sha256: String,
}

/// How a stored context differs from a rebuilt one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A turn's `_rbc_packet` as every build since the packet was first stored
    /// wrote it. The inspector reads it as a summary; a field added to either
    /// type needs a default to keep these rows readable.
    #[test]
    fn a_stored_packet_reads_as_a_summary() {
        let row = json!({
            "schema": "rbc-context/1",
            "spec_id": "chat-v1",
            "spec_version": 1,
            "tokenizer": "estimate-v1",
            "sections": [{
                "id": "position",
                "version": 1,
                "priority": 0,
                "required": true,
                "content": "FEN: 8/8/8/8/8/2k5/5R2/7K w - - 0 1",
                "data": {"fen": "8/8/8/8/8/2k5/5R2/7K w - - 0 1"},
                "tokens": 12,
                "included": true,
                "truncated": false
            }],
            "prompt": "FEN: 8/8/8/8/8/2k5/5R2/7K w - - 0 1",
            "data": {"position": {"fen": "8/8/8/8/8/2k5/5R2/7K w - - 0 1"}},
            "tokens": 12,
            "sha256": "9dfaf81b"
        });
        let summary: ContextSummary = serde_json::from_value(row).expect("a stored packet reads");
        assert_eq!((summary.sha256.as_str(), summary.tokens), ("9dfaf81b", 12));
        let [section] = summary.sections.as_slice() else {
            panic!("one section: {summary:?}");
        };
        assert!(section.included && section.required && !section.truncated);
        assert_eq!(section.id, "position");
    }
}
