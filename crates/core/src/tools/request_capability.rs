//! On-demand capability request tool (`request_capability`, Section 6.4).
//!
//! When the model needs a non-default capability offered by the current shell that is not yet enabled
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
use crate::tools::browser_ssh::{ToolExecContext, ToolExecOutcome};
use kernel::{
    AppError, AppResult, AskKind, AskRequest, CapabilityKind, EventSink, RiskCategory, RuleLayer,
    RunEvent, RunPhase, Store, ToolCallRequest,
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

pub(crate) async fn computer_available(driver: Option<&dyn kernel::ComputerDriver>) -> bool {
    match driver {
        Some(driver) => driver.is_available().await,
        None => false,
    }
}

fn requestable_capabilities(allow_computer: bool) -> impl Iterator<Item = CapabilityKind> {
    [CapabilityKind::Browser, CapabilityKind::Ssh]
        .into_iter()
        .chain(allow_computer.then_some(CapabilityKind::Computer))
}

/// JSON Schema shared by both provider formats and filtered by the current shell.
pub fn request_capability_schema(allow_computer: bool) -> Value {
    json!({
        "type": "object",
        "properties": {
            "capability": {
                "type": "string",
                "enum": requestable_capabilities(allow_computer).collect::<Vec<_>>(),
                "description": "The conversation capability needed for this task."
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

/// Builds a Section 6.2 `AskRequest` (`AskKind::EnableCapability`) displaying the
/// requested capability and the model's concrete `reason`.
pub fn build_enable_capability_ask_request(
    conversation_id: &str,
    capability: CapabilityKind,
    reason: &str,
) -> AskRequest {
    let label = capability_label(capability);
    let clean_reason = reason.trim();
    let summary = format!("Enable {label} for this conversation");
    let why_asked = format!("The assistant requested {label}: {clean_reason}");

    AskRequest {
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
    allow_computer: bool,
    store: &dyn Store,
    gate: &AskGate,
    run_id: Option<&str>,
    conversation_id: &str,
    args: &RequestCapabilityArgs,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    sink: &dyn EventSink,
) -> AppResult<RequestCapabilityOutcome> {
    if !requestable_capabilities(allow_computer).any(|kind| kind == args.capability) {
        return Err(AppError::coded(
            "CMP-044",
            kernel::ErrorClass::UserFixable,
            "The requested capability is unavailable in this shell",
        ));
    }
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
    allow_computer: bool,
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
        allow_computer,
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

impl ToolExecContext<'_> {
    pub(crate) async fn run_request_capability_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        let raw_args: Value = serde_json::from_str(&tc.arguments).map_err(|e| {
            AppError::InvalidInput(format!("Invalid request_capability arguments: {e}"))
        })?;
        let waiting = self.phase_event(
            RunPhase::AwaitingApproval,
            Some("Waiting for user confirmation to enable capability".to_string()),
        );
        let forward = |event: RunEvent| {
            if matches!(&event, RunEvent::AskRequired(_)) {
                sink.emit(waiting.clone());
            }
            sink.emit(event);
        };
        match execute_request_capability_json(
            computer_available(self.computer).await,
            self.store,
            self.approvals,
            Some(self.run_id),
            self.conversation_id,
            raw_args,
            Some(self.cancel_rx),
            &forward,
        )
        .await
        {
            Ok((outcome, payload)) => Ok(ToolExecOutcome::CapabilityGranted {
                capability: outcome.capability,
                reason: outcome.reason,
                payload,
            }),
            Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use kernel::{AskDecision, RunEvent};
    use store::SqliteStore;

    use super::*;
    use crate::tests::temporary_store;

    fn chat(db: &SqliteStore) -> String {
        db.create_conversation(Some("Capability test".into()), None, None)
            .expect("create Terra conversation")
            .id
    }

    #[tokio::test]
    async fn headless_requests_cannot_create_or_reuse_a_computer_grant() {
        let (_dir, db) = temporary_store();
        let id = chat(&db);
        let gate = AskGate::new();
        let sink = |_: RunEvent| panic!("unavailable capability reached user approval");
        let args = json!({"capability":"computer", "reason":"Read a window"});
        assert_eq!(
            request_capability_schema(false)["properties"]["capability"]["enum"],
            json!(["browser", "ssh"])
        );
        assert_eq!(
            request_capability_schema(true)["properties"]["capability"]["enum"],
            json!(["browser", "ssh", "computer"])
        );
        for persisted in [false, true] {
            if persisted {
                db.grant_conversation_capability(&id, CapabilityKind::Computer)
                    .expect("existing desktop grant");
            }
            let before = db.list_conversation_capabilities(&id).expect("before");
            let error = execute_request_capability_json(
                false,
                &db,
                &gate,
                Some("web"),
                &id,
                args.clone(),
                None,
                &sink,
            )
            .await
            .expect_err("this shell cannot be authorized");
            assert_eq!(error.code(), "CMP-044");
            assert_eq!(
                db.list_conversation_capabilities(&id).expect("after"),
                before
            );
            assert!(gate.list_pending().is_empty());
        }
    }

    #[tokio::test]
    async fn rejects_empty_reason_and_unknown_fields() {
        let (_dir, db) = temporary_store();
        let id = chat(&db);
        let gate = AskGate::new();
        for args in [
            json!({"capability":"browser", "reason":"   "}),
            json!({"capability":"browser", "reason":"Read docs", "extra":true}),
        ] {
            let err = execute_request_capability_json(
                false,
                &db,
                &gate,
                Some("bad"),
                &id,
                args,
                None,
                &|_: RunEvent| panic!("invalid arguments reached user approval"),
            )
            .await
            .expect_err("invalid input");
            assert!(matches!(err, AppError::InvalidInput(_)));
        }
        assert!(db
            .list_conversation_capabilities(&id)
            .expect("grants")
            .is_empty());
        assert!(gate.list_pending().is_empty());
    }

    #[tokio::test]
    async fn approving_capability_persists_and_reuses_in_same_conversation_without_reprompting() {
        let (dir, db) = temporary_store();
        let id = chat(&db);
        let gate = AskGate::new();
        let reason = "Read the documentation page";
        let (allowed, payload) = execute_request_capability_json(
            false,
            &db,
            &gate,
            Some("first"),
            &id,
            json!({"capability":"browser", "reason":reason}),
            None,
            &|event| {
                if let RunEvent::AskRequired(ask) = event {
                    assert_eq!(ask.kind, AskKind::EnableCapability);
                    assert_eq!(ask.rule_layer, Some(RuleLayer::Default));
                    assert_eq!(ask.conversation_id, id);
                    assert!(ask.why_asked.contains(reason));
                    gate.resolve_with_decision(&ask.request_id, AskDecision::ApproveOnce)
                        .expect("approve request");
                }
            },
        )
        .await
        .expect("approved");
        assert_eq!(allowed.capability, CapabilityKind::Browser);
        assert!(allowed.granted && !allowed.already_granted);
        assert!(payload.contains(reason));
        drop(db);

        let db = SqliteStore::open_with_secret_mode(
            dir.path().join("core.db"),
            store::SecretBackendMode::File,
        )
        .expect("reopen persisted grant");
        let fresh_gate = AskGate::new();
        let grants = db
            .list_conversation_capabilities(&id)
            .expect("saved grants");
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].capability, CapabilityKind::Browser);
        let (reuse, _) = execute_request_capability_json(
            false,
            &db,
            &fresh_gate,
            Some("later"),
            &id,
            json!({"capability":"browser", "reason":"Read another page"}),
            None,
            &|_: RunEvent| panic!("same capability in the same chat prompted again"),
        )
        .await
        .expect("existing grant");
        assert!(reuse.granted && reuse.already_granted);
        let sibling = chat(&db);
        for (target, capability) in [(&id, "ssh"), (&sibling, "browser")] {
            let (_cancel, mut cancelled) = watch::channel(true);
            let err = execute_request_capability_json(
                false,
                &db,
                &fresh_gate,
                Some("independent"),
                target,
                json!({"capability":capability, "reason":"Verify distinct scope"}),
                Some(&mut cancelled),
                &|_: RunEvent| {},
            )
            .await
            .expect_err("other scope still requires an unanswered approval");
            assert!(matches!(err, AppError::Cancelled(_)));
        }
        assert!(db
            .list_conversation_capabilities(&sibling)
            .expect("sibling grants")
            .is_empty());
        assert!(fresh_gate.list_pending().is_empty());
    }

    #[tokio::test]
    async fn denying_capability_never_persists_grant() {
        let (dir, db) = temporary_store();
        let id = chat(&db);
        let gate = AskGate::new();
        let error = execute_request_capability_json(
            false,
            &db,
            &gate,
            Some("deny"),
            &id,
            json!({"capability":"ssh","reason":"Check local acceptance host"}),
            None,
            &|event| {
                if let RunEvent::AskRequired(ask) = event {
                    assert_eq!(ask.kind, AskKind::EnableCapability);
                    assert_eq!(ask.category, RiskCategory::HighRiskSsh);
                    gate.resolve_with_decision(
                        &ask.request_id,
                        AskDecision::Deny {
                            note: Some("Stay offline".into()),
                        },
                    )
                    .expect("deny request");
                }
            },
        )
        .await
        .expect_err("denied");
        assert!(
            matches!(error, AppError::ApprovalRejected(detail) if detail.contains("Stay offline"))
        );
        assert!(gate.list_pending().is_empty());
        drop(db);
        let db = SqliteStore::open_with_secret_mode(
            dir.path().join("core.db"),
            store::SecretBackendMode::File,
        )
        .expect("reopen denied grant");
        assert!(db
            .list_conversation_capabilities(&id)
            .expect("grants after restart")
            .is_empty());
    }
}
