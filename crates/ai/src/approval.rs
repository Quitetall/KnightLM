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
use crate::protocol::{ApprovalRequest, ApprovalStatus, ToolCall, ToolResult};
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
    notes.extend(shape_changes(before, after));
    for annotation in &after.annotations {
        if !before.annotations.contains(annotation) {
            let mark = [annotation.nag.as_deref(), annotation.comment.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            // Named by its move and half-move count: a board may start from
            // any position, so a move number could name the wrong move.
            let ply = annotation.ply as usize + 1;
            let at = match after.moves.get(annotation.ply as usize) {
                Some(san) => format!("{san} (ply {ply})"),
                None => format!("ply {ply}"),
            };
            notes.push(format!("annotates {at}: {}", shortened(&mark)));
        }
    }
    if before.notes_md != after.notes_md {
        notes.push(if after.notes_md.trim().is_empty() {
            "clears the notes".to_string()
        } else {
            format!(
                "rewrites the notes ({} chars): {}",
                after.notes_md.chars().count(),
                shortened(&after.notes_md)
            )
        });
    }
    if notes.is_empty() {
        notes.push("no visible change".to_string());
    }
    notes
}

/// The arrows and circles drawn at each position, in words: "adds arrow
/// e2-e4", "removes circle d5", "recolours arrow g1-f3".
fn shape_changes(before: &BoardContent, after: &BoardContent) -> Vec<String> {
    let shapes = |content: &BoardContent| -> Vec<(String, serde_json::Value)> {
        content
            .ply_shapes
            .iter()
            .flat_map(|(at, shapes)| shapes.iter().map(move |shape| (at.clone(), shape.clone())))
            .collect()
    };
    let (old, new) = (shapes(before), shapes(after));
    let named = |(at, shape): &(String, serde_json::Value)| {
        let name = match rbc_wire::PlyShape::deserialize(shape) {
            Ok(rbc_wire::PlyShape::Arrow(arrow)) => format!("arrow {}-{}", arrow.from, arrow.to),
            Ok(rbc_wire::PlyShape::Circle(circle)) => format!("circle {}", circle.square),
            Err(_) => "shape".to_string(),
        };
        (at.clone(), name)
    };
    let mut removed: Vec<_> = old.iter().filter(|s| !new.contains(s)).map(named).collect();
    let added: Vec<_> = new.iter().filter(|s| !old.contains(s)).map(named).collect();
    let mut notes = Vec::new();
    for shape in added {
        // Drawn again on the same squares in another colour.
        if let Some(index) = removed.iter().position(|old| *old == shape) {
            removed.remove(index);
            notes.push(format!("recolours {}", shape.1));
        } else {
            notes.push(format!("adds {}", shape.1));
        }
    }
    if removed.len() > 3 {
        notes.push(format!("removes {} shapes", removed.len()));
    } else {
        notes.extend(
            removed
                .into_iter()
                .map(|(_, name)| format!("removes {name}")),
        );
    }
    notes
}

/// At most 60 characters of `text`, on one line.
fn shortened(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(60) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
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

    /// Read one request as it stands at `now`, an overdue one expired, with
    /// what the write did if it was approved and ran.
    pub fn current(
        &self,
        id: &str,
        now: i64,
    ) -> Result<Option<(ApprovalRequest, Option<ToolResult>)>> {
        self.expire_due(now)?;
        Ok(self.db.ai_approval(id)?.map(|row| {
            let result = row
                .result_json
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok());
            (to_request(row), result)
        }))
    }

    /// Keep what an approved request did when it ran, for whoever polls it.
    pub fn record_result(&self, id: &str, result: &ToolResult) -> Result<()> {
        self.db
            .set_ai_approval_result(id, &serde_json::to_string(result)?)?;
        Ok(())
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

    /// Expire every request whose deadline has passed, each with an audit row.
    pub fn expire_due(&self, now: i64) -> Result<usize> {
        let expired = self.db.expire_ai_approvals(now)?;
        for row in &expired {
            self.audit("approval.expired", &to_request(row.clone()));
        }
        Ok(expired.len())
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
    fn approvals_changeset_counts_old_arrows_and_words_the_notes() {
        let mut after = content(&[]);
        after.arrows.push(rbc_wire::Arrow {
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
                .any(|note| note == "rewrites the notes (6 chars): a plan")
        );
    }

    #[test]
    fn approvals_changeset_names_the_annotated_move_by_its_san() {
        let mut after = content(&["e4", "e5"]);
        after.annotations.push(rbc_wire::PlyAnnotation {
            ply: 1,
            nag: Some("?!".into()),
            comment: None,
        });
        let changeset =
            Changeset::for_board("b1", "Board", 1, "annotate", content(&["e4", "e5"]), after);
        assert_eq!(changeset.notes, vec!["annotates e5 (ply 2): ?!"]);
    }

    fn queued(store: &ApprovalStore<'_>) -> ApprovalRequest {
        let call = ToolCall::new("c1", "play_move", serde_json::json!({"board_id": "b1"}));
        let changeset = Changeset::for_board(
            "b1",
            "Board",
            1,
            "play_move",
            content(&[]),
            content(&["e4"]),
        );
        store
            .request(Origin::Mcp, None, &call, &changeset, 0)
            .expect("request")
    }

    #[test]
    fn approvals_an_overdue_request_reads_as_expired_and_is_audited_once() {
        let db = Db::open_memory().expect("db");
        let store = ApprovalStore::with_ttl(&db, 10);
        let request = queued(&store);
        let (before, _) = store.current(&request.id, 5).unwrap().unwrap();
        assert_eq!(before.status, ApprovalStatus::Pending);
        let (after, result) = store.current(&request.id, 20).unwrap().unwrap();
        assert_eq!(after.status, ApprovalStatus::Expired);
        assert!(result.is_none());
        store.current(&request.id, 30).unwrap();
        let expired: Vec<_> = db
            .audit_log(50)
            .unwrap()
            .into_iter()
            .filter(|row| row.action == "approval.expired")
            .collect();
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].detail["approval_id"], request.id.as_str());
    }

    #[test]
    fn approvals_an_approved_request_keeps_what_its_write_did() {
        let db = Db::open_memory().expect("db");
        let store = ApprovalStore::new(&db);
        let request = queued(&store);
        store.approve(&request.id, 1).unwrap();
        let mut result = crate::result::ok(
            &ToolCall::new("c1", "play_move", serde_json::json!({})),
            "played e4",
            serde_json::json!({}),
        );
        result.revision = Some(2);
        store.record_result(&request.id, &result).unwrap();
        let (_, kept) = store.current(&request.id, 2).unwrap().unwrap();
        assert_eq!(kept.expect("a result").revision, Some(2));
    }
}
