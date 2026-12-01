//! On-demand capability request tool (`request_capability`, Section 6.4).
//!
//! When the model needs a non-default capability (`browser` or `ssh`) that is not yet enabled
//! for the current conversation, it invokes `request_capability` with a concrete `reason`.
//! The request routes through the unified `AskGate(AskKind::EnableCapability)`. Once approved,
//! the capability is persisted to `conversation_capabilities` so subsequent turns in the same
//! conversation reuse it without prompting again.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::{AskGate, AskOutcome};
use kernel::{
    AppError, AppResult, ApprovalRequest, AskKind, CapabilityKind, EventSink, RiskCategory,
    RuleLayer, Store,
};

pub const REQUEST_CAPABILITY_TOOL_NAME: &str = "request_capability";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RequestCapabilityArgs {
    pub capability: CapabilityKind,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestCapabilityOutcome {
    pub capability: CapabilityKind,
    pub granted: bool,
    pub already_granted: bool,
    pub reason: String,
    pub note: Option<String>,
}

/// JSON Schema shared by both OpenAI and Claude tool specs for `request_capability`.
pub fn request_capability_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "capability": {
                "type": "string",
                "enum": ["browser", "ssh", "computer"],
                "description": "The conversation capability to request ('browser' for ego lite browser, 'ssh' for remote SSH diagnostics, 'computer' for local desktop automation)."
            },
            "reason": {
                "type": "string",
                "description": "Concrete explanation shown to the user and recorded in the run trace explaining why this capability is needed for the current task."
            }
        },
        "required": ["capability", "reason"],
        "additionalProperties": false
    })
}

fn capability_label(capability: CapabilityKind) -> &'static str {
    match capability {
        CapabilityKind::Browser => "ego lite browser",
        CapabilityKind::Ssh => "SSH remote diagnostics",
        CapabilityKind::Computer => "desktop automation (Computer Use)",
    }
}

fn capability_rule_id(capability: CapabilityKind) -> &'static str {
    match capability {
        CapabilityKind::Browser => "capability_enable_browser",
        CapabilityKind::Ssh => "capability_enable_ssh",
        CapabilityKind::Computer => "capability_enable_computer",
    }
}

fn capability_risk_category(capability: CapabilityKind) -> RiskCategory {
    match capability {
        CapabilityKind::Browser => RiskCategory::ExternalSubmit,
        CapabilityKind::Ssh => RiskCategory::HighRiskSsh,
        CapabilityKind::Computer => RiskCategory::ComputerControl,
    }
}

/// Builds a Section 6.2 `ApprovalRequest` (`AskKind::EnableCapability`) displaying the
/// requested capability and the model's concrete `reason`.
pub fn build_enable_capability_ask_request(
    conversation_id: &str,
    capability: CapabilityKind,
    reason: &str,
) -> ApprovalRequest {
    let label = capability_label(capability);
    let clean_reason = reason.trim();
    let summary = format!("Enable {label} for this conversation");
    let why_asked = format!("The assistant requested {label}: {clean_reason}");

    ApprovalRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id: None,
        kind: AskKind::EnableCapability,
        category: capability_risk_category(capability),
        summary,
        why_asked,
        rule_id: Some(capability_rule_id(capability).to_string()),
        rule_layer: Some(RuleLayer::Default),
        matched_snippet: Some(clean_reason.to_string()),
        merged_items: Vec::new(),
        target_url: None,
        actions_preview: vec![format!("enable-capability {} — {}", label, clean_reason)],
        created_at: Utc::now().to_rfc3339(),
    }
}

/// Checks whether `args.capability` is already granted in `conversation_id`; if not, routes
/// an `AskKind::EnableCapability` request through `AskGate` and persists the grant on approval.
pub async fn execute_request_capability(
    store: &dyn Store,
    gate: &AskGate,
    run_id: Option<&str>,
    conversation_id: &str,
    args: &RequestCapabilityArgs,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    sink: &dyn EventSink,
) -> AppResult<RequestCapabilityOutcome> {
    let reason = args.reason.trim().to_string();
    if reason.is_empty() {
        return Err(AppError::InvalidInput(
            "request_capability requires a non-empty reason".to_string(),
        ));
    }

    let existing = store.list_conversation_capabilities(conversation_id)?;
    if existing.iter().any(|cap| cap.capability == args.capability) {
        return Ok(RequestCapabilityOutcome {
            capability: args.capability,
            granted: true,
            already_granted: true,
            reason,
            note: None,
        });
    }

    let req = build_enable_capability_ask_request(conversation_id, args.capability, &reason);
    match gate.ask_and_wait(run_id, req, cancel_rx, sink).await {
        AskOutcome::Approved { note, .. } => {
            store.grant_conversation_capability(conversation_id, args.capability)?;
            Ok(RequestCapabilityOutcome {
                capability: args.capability,
                granted: true,
                already_granted: false,
                reason,
                note,
            })
        }
        AskOutcome::Denied { error, .. } => Err(error),
        AskOutcome::Cancelled => Err(AppError::Cancelled(
            "Capability request cancelled by user".to_string(),
        )),
    }
}

/// Parses raw tool JSON arguments and executes `execute_request_capability`, returning a
/// serialized JSON payload suitable for tool output recording.
pub async fn execute_request_capability_json(
    store: &dyn Store,
    gate: &AskGate,
    run_id: Option<&str>,
    conversation_id: &str,
    raw_args: Value,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    sink: &dyn EventSink,
) -> AppResult<(RequestCapabilityOutcome, String)> {
    let args: RequestCapabilityArgs = serde_json::from_value(raw_args).map_err(|err| {
        AppError::InvalidInput(format!("Invalid request_capability arguments: {err}"))
    })?;
    let outcome = execute_request_capability(
        store,
        gate,
        run_id,
        conversation_id,
        &args,
        cancel_rx,
        sink,
    )
    .await?;
    let payload = serde_json::to_string(&outcome).map_err(|err| {
        AppError::Internal(format!(
            "Failed to serialize request_capability outcome: {err}"
        ))
    })?;
    Ok((outcome, payload))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use kernel::{ApprovalDecision, HarnessEvent};
    use store::SqliteStore;

    use super::*;

    fn setup_store() -> (SqliteStore, String) {
        let db = SqliteStore::open_in_memory().expect("in-memory store");
        let conv = db
            .create_conversation(
                Some("Capability Test".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("create conversation");
        (db, conv.id)
    }

    #[tokio::test]
    async fn rejects_empty_reason_and_unknown_fields() {
        let (db, conv_id) = setup_store();
        let gate = AskGate::new();
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let empty_err = execute_request_capability_json(
            &db,
            &gate,
            Some("run-cap-0"),
            &conv_id,
            json!({ "capability": "browser", "reason": "   " }),
            None,
            sink.as_ref(),
        )
        .await
        .expect_err("empty reason must fail");
        assert!(matches!(empty_err, AppError::InvalidInput(_)));

        let unknown_err = execute_request_capability_json(
            &db,
            &gate,
            Some("run-cap-0"),
            &conv_id,
            json!({ "capability": "browser", "reason": "Read docs", "extra": true }),
            None,
            sink.as_ref(),
        )
        .await
        .expect_err("unknown field must fail");
        assert!(matches!(unknown_err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn approving_capability_persists_and_reuses_in_same_conversation_without_reprompting() {
        let (db, conv_id) = setup_store();
        let db = Arc::new(db);
        let gate = AskGate::new();
        let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let events_c = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_c.lock().expect("lock").push(ev);
        });

        // 1. First request prompts AskGate(AskKind::EnableCapability) with model reason.
        let db_c = Arc::clone(&db);
        let gate_c = gate.clone();
        let sink_c = Arc::clone(&sink);
        let conv_c = conv_id.clone();

        let task = tokio::spawn(async move {
            execute_request_capability_json(
                db_c.as_ref(),
                &gate_c,
                Some("run-cap-1"),
                &conv_c,
                json!({
                    "capability": "browser",
                    "reason": "Need to inspect live pricing page for comparison"
                }),
                None,
                sink_c.as_ref(),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let pending = gate.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, AskKind::EnableCapability);
        assert_eq!(pending[0].rule_layer, Some(RuleLayer::Default));
        assert!(pending[0]
            .why_asked
            .contains("Need to inspect live pricing page for comparison"));

        gate.resolve_with_decision(&pending[0].request_id, ApprovalDecision::ApproveOnce)
            .expect("approve capability");

        let (outcome, payload) = task.await.expect("join").expect("approved outcome");
        assert!(outcome.granted);
        assert!(!outcome.already_granted);
        assert_eq!(outcome.capability, CapabilityKind::Browser);
        assert!(payload.contains("Need to inspect live pricing page"));

        // Persisted in conversation_capabilities
        let caps = db
            .list_conversation_capabilities(&conv_id)
            .expect("list caps");
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].capability, CapabilityKind::Browser);

        // 2. Second request in same conversation reuses grant immediately without prompting.
        let (reused, _) = execute_request_capability_json(
            db.as_ref(),
            &gate,
            Some("run-cap-2"),
            &conv_id,
            json!({
                "capability": "browser",
                "reason": "Open second documentation tab"
            }),
            None,
            sink.as_ref(),
        )
        .await
        .expect("reused grant");
        assert!(reused.granted);
        assert!(reused.already_granted);
        assert!(gate.list_pending().is_empty());

        // 3. Granting Browser MUST NOT implicitly grant Ssh.
        let (cancel_tx, mut cancel_rx) = watch::channel(true);
        let _keep_tx = cancel_tx;
        let ssh_err = execute_request_capability_json(
            db.as_ref(),
            &gate,
            Some("run-cap-3"),
            &conv_id,
            json!({ "capability": "ssh", "reason": "Inspect server logs" }),
            Some(&mut cancel_rx),
            sink.as_ref(),
        )
        .await
        .expect_err("ssh is not granted and should hit AskGate (cancelled)");
        assert!(matches!(ssh_err, AppError::Cancelled(_)));
    }

    #[tokio::test]
    async fn denying_capability_never_persists_grant() {
        let (db, conv_id) = setup_store();
        let db = Arc::new(db);
        let gate = AskGate::new();
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let db_c = Arc::clone(&db);
        let gate_c = gate.clone();
        let sink_c = Arc::clone(&sink);
        let conv_c = conv_id.clone();

        let task = tokio::spawn(async move {
            execute_request_capability_json(
                db_c.as_ref(),
                &gate_c,
                Some("run-cap-deny"),
                &conv_c,
                json!({
                    "capability": "ssh",
                    "reason": "Check journalctl logs on prod"
                }),
                None,
                sink_c.as_ref(),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let pending = gate.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, AskKind::EnableCapability);
        assert_eq!(pending[0].category, RiskCategory::HighRiskSsh);

        gate.resolve_with_decision(
            &pending[0].request_id,
            ApprovalDecision::Deny {
                note: Some("Stay offline".to_string()),
            },
        )
        .expect("deny capability");

        let err = task
            .await
            .expect("join")
            .expect_err("denied capability must error");
        assert!(matches!(err, AppError::ApprovalRejected(_)));
        assert!(
            db.list_conversation_capabilities(&conv_id)
                .expect("list caps")
                .is_empty(),
            "denied capability MUST NOT be persisted"
        );
    }
}
