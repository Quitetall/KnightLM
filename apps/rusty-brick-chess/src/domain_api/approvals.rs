use super::*;

// --- session permissions ---------------------------------------------------

#[derive(Deserialize)]
pub struct SetPermissions {
    #[serde(default)]
    pub in_app: Vec<String>,
    #[serde(default)]
    pub mcp: Vec<String>,
}

/// `PUT /api/ai/sessions/{id}/permissions`
///
/// The scopes this session may take without asking. Naming a scope the policy
/// does not know is refused rather than stored, so a typo cannot quietly grant
/// nothing (or everything).
pub async fn set_ai_permissions(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetPermissions>,
) -> Result<Json<rbc_db::AiSession>, ApiError> {
    let parse = |scopes: &[String]| -> Result<Vec<rbc_ai::policy::PermissionScope>, ApiError> {
        scopes
            .iter()
            .map(|scope| match scope.as_str() {
                "board-write" => Ok(rbc_ai::policy::PermissionScope::BoardWrite),
                "study-content" => Ok(rbc_ai::policy::PermissionScope::StudyContent),
                "destructive" => Ok(rbc_ai::policy::PermissionScope::Destructive),
                other => Err(ApiError::BadRequest(format!("unknown scope {other}"))),
            })
            .collect()
    };
    let profile = rbc_ai::policy::PermissionProfile {
        in_app: parse(&body.in_app)?,
        mcp: parse(&body.mcp)?,
    };
    let json = serde_json::to_string(&profile)?;
    Ok(Json(state.db.set_ai_session_permissions(&id, &json)?))
}

// --- approval queue --------------------------------------------------------

/// `GET /api/ai/approvals` — everything still actionable, oldest first.
pub async fn list_approvals(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let store = rbc_ai::approval::ApprovalStore::new(&state.db);
    let pending = store
        .pending(crate::ai_host::now_ms())
        .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))?;
    Ok(Json(serde_json::json!({"pending": pending})))
}

/// `GET /api/ai/approvals/{id}` — the status an MCP client polls.
pub async fn get_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let store = rbc_ai::approval::ApprovalStore::new(&state.db);
    match store
        .get(&id)
        .map_err(|error| ApiError::Internal(anyhow::anyhow!(error)))?
    {
        Some(request) => Ok(Json(serde_json::json!(request))),
        None => Err(ApiError::NotFound),
    }
}

/// `POST /api/ai/approvals/{id}/approve`
pub async fn approve_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    resolve_approval(&state, &id, true)
}

/// `POST /api/ai/approvals/{id}/deny`
pub async fn deny_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    resolve_approval(&state, &id, false)
}

/// Answer a pending request, reporting a lost race by name.
fn resolve_approval(
    state: &AppState,
    id: &str,
    approve: bool,
) -> Result<Json<serde_json::Value>, ApiError> {
    use rbc_ai::approval::{ApprovalError, ApprovalStore};
    let store = ApprovalStore::new(&state.db);
    let now = crate::ai_host::now_ms();
    let resolved = if approve {
        store.approve(id, now)
    } else {
        store.deny(id, now)
    };
    match resolved {
        Ok(request) => {
            // Approving means "do it": the reviewed call is replayed here, with
            // the arguments the person saw. A refused write leaves the approval
            // approved (the decision stands) and reports why nothing was
            // written, so the answer is never a silent no-op.
            let result = if approve {
                execute_approved(&state.db, &request)
            } else {
                None
            };
            Ok(Json(serde_json::json!({
                "approval": request,
                "result": result,
            })))
        }
        Err(ApprovalError::NotFound(_)) => Err(ApiError::NotFound),
        Err(error @ ApprovalError::AlreadyResolved(_)) | Err(error @ ApprovalError::Expired) => {
            Err(ApiError::BadRequest(error.to_string()))
        }
    }
}

/// Replay the call an approval was granted for.
///
/// The tool and its arguments come from the stored changeset, not from the
/// request, so what runs is exactly what was reviewed. Board and study writes
/// go through the same host the agent loop uses, which means the revision
/// checks still apply: an approval for a board that moved since is a conflict,
/// not a blind overwrite.
fn execute_approved(
    db: &rbc_db::Db,
    request: &rbc_ai::protocol::ApprovalRequest,
) -> Option<rbc_ai::protocol::ToolResult> {
    let changeset = rbc_ai::approval::changeset_of(request)?;
    let arguments = changeset.arguments?;
    let call = rbc_ai::protocol::ToolCall::new(request.id.clone(), request.tool.clone(), arguments);
    let mut host = rbc_ai::board::BoardWriteHost::new(db, "approval");
    Some(rbc_ai::agent::ToolHost::call(&mut host, &call))
}

/// `POST /api/ai/sessions/{id}/cancel`
///
/// Stops the turn running for this session. The provider checks the token
/// before every round and before every tool call, so a cancelled turn stops
/// before its next write; the answer says whether a turn was actually running,
/// because cancelling nothing is not an error, it is a no-op.
pub async fn cancel_ai_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let cancel = state
        .turn_cancels
        .lock()
        .expect("turn registry")
        .get(&id)
        .cloned();
    let cancelled = match cancel {
        Some(cancel) => {
            cancel.cancel();
            true
        }
        None => false,
    };
    Ok(Json(serde_json::json!({
        "session_id": id,
        "cancelled": cancelled,
    })))
}
