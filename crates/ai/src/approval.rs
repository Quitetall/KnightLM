//! The approval queue: what a write would have done, and who said yes.
//!
//! A tool call that the policy does not auto-approve becomes a **request**, not
//! an action. The request carries a [`Changeset`] — the board before, the board
//! after, and a line per difference — so a person can judge it without the model
//! being involved again.
//!
//! The lifecycle is deliberately small:
//!
//! ```text
//! pending --approve--> approved
//! pending --deny-----> denied
//! pending --deadline->  expired
//! ```
//!
//! Only `pending` moves. Resolving twice, or resolving something the deadline
//! already passed, is refused by name: a queue that silently accepts a second
//! answer is a queue that can be raced into applying a write nobody approved.
//!
//! Auto-approval lives in [`crate::policy`], not here: a scope the profile
//! grants means the call never becomes a request at all, which is why no record
//! exists for it.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::board::BoardContent;
use crate::policy::Origin;
use crate::protocol::{ApprovalRequest, ApprovalStatus, ToolCall};
use rbc_db::{AiApproval, AiApprovalInput, Db, Refusal};

/// How long an untouched request stays actionable: fifteen minutes.
pub const DEFAULT_TTL_MS: i64 = 15 * 60 * 1000;

/// One board write, as it stands and as it would stand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardChange {
    pub board_id: String,
    pub title: String,
    /// The revision the write would carry; a stale one is a conflict, not an
    /// approval.
    pub expected_revision: i64,
    pub action: String,
    pub before: BoardContent,
    pub after: BoardContent,
}

/// What a pending request would change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Changeset {
    /// One line for the queue row.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardChange>,
    /// One line per difference, so the queue can show a diff without parsing
    /// the two contents.
    pub notes: Vec<String>,
    /// The arguments the approved call is replayed with, so answering "yes"
    /// can execute exactly what was reviewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<serde_json::Value>,
}

impl Changeset {
    /// A board write: the stored content and the proposed one.
    pub fn for_board(
        board_id: impl Into<String>,
        title: impl Into<String>,
        expected_revision: i64,
        action: impl Into<String>,
        before: BoardContent,
        after: BoardContent,
    ) -> Self {
        let action = action.into();
        let notes = note_changes(&before, &after);
        let summary = match notes.first() {
            Some(first) => format!("{action}: {first}"),
            None => action.clone(),
        };
        Self {
            summary,
            board: Some(BoardChange {
                board_id: board_id.into(),
                title: title.into(),
                expected_revision,
                action,
                before,
                after,
            }),
            notes,
            arguments: None,
        }
    }

    /// Record the arguments to replay when the request is approved.
    pub fn with_arguments(mut self, arguments: serde_json::Value) -> Self {
        self.arguments = Some(arguments);
        self
    }

    /// The stored JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// One line per field that differs between two board contents.
fn note_changes(before: &BoardContent, after: &BoardContent) -> Vec<String> {
    let mut notes = Vec::new();
    if before.moves.len() != after.moves.len() {
        let added = after
            .moves
            .get(before.moves.len().min(after.moves.len())..)
            .unwrap_or_default();
        notes.push(if added.is_empty() {
            format!("moves {} -> {}", before.moves.len(), after.moves.len())
        } else {
            format!(
                "moves {} -> {} ({})",
                before.moves.len(),
                after.moves.len(),
                added.join(" ")
            )
        });
    }
    if before.arrows.len() != after.arrows.len() {
        notes.push(format!(
            "arrows {} -> {}",
            before.arrows.len(),
            after.arrows.len()
        ));
    }
    if before.circles.len() != after.circles.len() {
        notes.push(format!(
            "circles {} -> {}",
            before.circles.len(),
            after.circles.len()
        ));
    }
    if before.annotations.len() != after.annotations.len() {
        notes.push(format!(
            "annotations {} -> {}",
            before.annotations.len(),
            after.annotations.len()
        ));
    }
    if before.notes_md != after.notes_md {
        notes.push(format!(
            "notes {} -> {} chars",
            before.notes_md.chars().count(),
            after.notes_md.chars().count()
        ));
    }
    if notes.is_empty() {
        notes.push("no visible change".to_string());
    }
    notes
}

/// The queue over one database.
pub struct ApprovalStore<'a> {
    db: &'a Db,
    ttl_ms: i64,
}

impl<'a> ApprovalStore<'a> {
    /// A queue whose requests live for [`DEFAULT_TTL_MS`].
    pub fn new(db: &'a Db) -> Self {
        Self {
            db,
            ttl_ms: DEFAULT_TTL_MS,
        }
    }

    /// A queue with a deadline of its own, for tests and for a short-lived job.
    pub fn with_ttl(db: &'a Db, ttl_ms: i64) -> Self {
        Self { db, ttl_ms }
    }

    /// Queue a request for a call the policy would not auto-approve.
    pub fn request(
        &self,
        origin: Origin,
        session_id: Option<&str>,
        call: &ToolCall,
        changeset: &Changeset,
        now: i64,
    ) -> Result<ApprovalRequest> {
        let (target_kind, target_id) = match &changeset.board {
            Some(board) => ("board", board.board_id.clone()),
            None => ("", String::new()),
        };
        let row = self.db.create_ai_approval(&AiApprovalInput {
            origin: origin.as_str().to_string(),
            session_id: session_id.map(str::to_string),
            target_kind: target_kind.to_string(),
            target_id,
            action: changeset
                .board
                .as_ref()
                .map(|board| board.action.clone())
                .unwrap_or_else(|| call.name.clone()),
            tool: call.name.clone(),
            summary: changeset.summary.clone(),
            changeset_json: changeset.to_json(),
            created: now,
            expires: Some(now + self.ttl_ms.max(0)),
        })?;
        let request = to_request(row);
        self.audit("approval.created", &request);
        Ok(request)
    }

    /// Read one request.
    pub fn get(&self, id: &str) -> Result<Option<ApprovalRequest>> {
        Ok(self.db.ai_approval(id)?.map(to_request))
    }

    /// Everything still actionable, oldest first, after expiring what is due.
    pub fn pending(&self, now: i64) -> Result<Vec<ApprovalRequest>> {
        self.expire_due(now)?;
        Ok(self
            .db
            .ai_approvals(ApprovalStatus::Pending.as_str())?
            .into_iter()
            .map(to_request)
            .collect())
    }

    /// Approves a pending request. An unknown one, one already answered and one
    /// past its deadline are refused with an [`rbc_db::Refusal`].
    pub fn approve(&self, id: &str, now: i64) -> Result<ApprovalRequest> {
        self.resolve(id, ApprovalStatus::Approved, now)
    }

    /// Denies a pending request, with the same refusals as [`Self::approve`].
    pub fn deny(&self, id: &str, now: i64) -> Result<ApprovalRequest> {
        self.resolve(id, ApprovalStatus::Denied, now)
    }

    /// Write an audit row for one approval transition. Best effort: the
    /// transition has been stored by now, and a missing audit row must not turn
    /// a recorded answer into a reported failure.
    fn audit(&self, action: &str, request: &ApprovalRequest) {
        let _ = self.db.append_audit(
            "approval",
            action,
            request.target_kind.as_deref().unwrap_or(""),
            request.target_id.as_deref().unwrap_or(""),
            &serde_json::json!({
                "approval_id": request.id,
                "tool": request.tool,
                "origin": request.origin,
            })
            .to_string(),
        );
    }

    /// Expire every request whose deadline has passed.
    pub fn expire_due(&self, now: i64) -> Result<usize> {
        self.db.expire_ai_approvals(now)
    }

    fn resolve(&self, id: &str, answer: ApprovalStatus, now: i64) -> Result<ApprovalRequest> {
        let row = self.row(id)?;
        if row.status != ApprovalStatus::Pending.as_str() {
            bail!(already_resolved(&row));
        }
        if row.expires.is_some_and(|expires| now >= expires) {
            let _ = self.expire_due(now);
            bail!(Refusal::Conflict(
                "the approval expired before it was answered".into()
            ));
        }
        // The update only matches a pending row, so a request answered by
        // someone else in the meantime is reported rather than overwritten.
        let Some(resolved) = self.db.resolve_ai_approval(id, answer.as_str(), now)? else {
            bail!(already_resolved(&self.row(id)?));
        };
        let request = to_request(resolved);
        // Every transition leaves a row; the approval row alone is a current
        // state, not a history.
        self.audit(&format!("approval.{}", answer.as_str()), &request);
        Ok(request)
    }

    fn row(&self, id: &str) -> Result<AiApproval> {
        match self.db.ai_approval(id)? {
            Some(row) => Ok(row),
            None => bail!(Refusal::NotFound(format!("no approval {id}"))),
        }
    }
}

fn already_resolved(row: &AiApproval) -> Refusal {
    Refusal::Conflict(format!(
        "the approval was already resolved as {}",
        row.status
    ))
}

fn to_request(row: AiApproval) -> ApprovalRequest {
    ApprovalRequest {
        id: row.id,
        origin: Origin::parse(&row.origin).unwrap_or(Origin::InApp),
        session_id: row.session_id,
        target_kind: (!row.target_kind.is_empty()).then_some(row.target_kind),
        target_id: (!row.target_id.is_empty()).then_some(row.target_id),
        action: row.action,
        tool: row.tool,
        changeset_summary: row.summary,
        changeset: serde_json::from_str(&row.changeset_json).ok(),
        status: ApprovalStatus::parse(&row.status).unwrap_or_default(),
        created_at: row.created,
        resolved_at: row.resolved,
        expires_at: row.expires,
    }
}

/// A changeset read back from storage.
pub fn changeset_of(request: &ApprovalRequest) -> Option<Changeset> {
    Changeset::deserialize(request.changeset.as_ref()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(moves: &[&str]) -> BoardContent {
        BoardContent {
            moves: moves.iter().map(|mv| mv.to_string()).collect(),
            ..BoardContent::default()
        }
    }

    #[test]
    fn approvals_changeset_notes_the_move_that_would_be_played() {
        let changeset = Changeset::for_board(
            "b1",
            "Board",
            3,
            "play_move",
            content(&["e4"]),
            content(&["e4", "e5"]),
        );
        assert_eq!(changeset.notes, vec!["moves 1 -> 2 (e5)"]);
        assert_eq!(changeset.summary, "play_move: moves 1 -> 2 (e5)");
        let board = changeset.board.expect("board change");
        assert_eq!(board.expected_revision, 3);
        assert_eq!(board.action, "play_move");
    }

    #[test]
    fn approvals_changeset_says_when_nothing_visible_changes() {
        let changeset = Changeset::for_board(
            "b1",
            "Board",
            1,
            "clear_shapes",
            content(&["e4"]),
            content(&["e4"]),
        );
        assert_eq!(changeset.notes, vec!["no visible change"]);
    }

    #[test]
    fn approvals_changeset_counts_arrows_and_notes() {
        let mut after = content(&[]);
        after.arrows.push(crate::board::Arrow {
            from: "e2".into(),
            to: "e4".into(),
            color: "green".into(),
        });
        after.notes_md = "a plan".into();
        let changeset = Changeset::for_board("b1", "Board", 1, "draw_arrow", content(&[]), after);
        assert!(
            changeset
                .notes
                .iter()
                .any(|note| note.contains("arrows 0 -> 1"))
        );
        assert!(
            changeset
                .notes
                .iter()
                .any(|note| note.contains("notes 0 -> 6 chars"))
        );
    }
}
