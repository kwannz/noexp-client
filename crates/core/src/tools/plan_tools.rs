//! Decision-Complete Plan Mode Tools (`crates/core/src/tools/plan_tools.rs`, Layer 1 / M5 / M8 / M20 §2).
//!
//! - `submit_plan`: Registered ONLY in `PermissionMode::Plan`. Persists structured `WorkflowState`
//!   at `WorkflowStage::AwaitingApproval` and returns `ToolExecOutcome::PlanSubmitted` so the
//!   active run ends cleanly without issuing further tool calls.
//! - `update_plan_step`: Registered ONLY in `WorkflowStage::Execute | Dispatched | Verify`. Updates step
//!   progress and enforces non-empty verifiable `evidence` whenever marking a step `done`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass,
    EventSink, PermissionMode, RunEvent, Store, WorkflowPlanStep, WorkflowStage, WorkflowState,
};

use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::registry::{
    SUBMIT_PLAN, SUBMIT_PLAN_TOOL_NAME, UPDATE_PLAN_STEP, UPDATE_PLAN_STEP_TOOL_NAME,
};
use crate::tools::spec::{ActiveToolFlags, ToolSpec};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SubmitPlanStepArgs {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    pub risk: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SubmitPlanArgs {
    pub goal: String,
    pub steps: Vec<SubmitPlanStepArgs>,
    #[serde(default)]
    pub verification: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct UpdatePlanStepArgs {
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlanStepOutput {
    pub id: String,
    pub status: String,
    pub done: bool,
    pub evidence: Option<String>,
    pub completed_steps: usize,
    pub total_steps: usize,
}

pub fn submit_plan_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "goal": {
                "type": "string",
                "description": "One-sentence target outcome for the plan."
            },
            "steps": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "description": "Short unique step identifier (e.g. step-1)."
                        },
                        "title": {
                            "type": "string",
                            "description": "Concise imperative step title."
                        },
                        "detail": {
                            "type": "string",
                            "description": "Exact implementation details for this step."
                        },
                        "files": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Exact workspace file paths touched in this step."
                        },
                        "commands": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Exact commands to run or verify this step."
                        },
                        "risk": {
                            "type": "string",
                            "enum": ["low", "medium", "high"],
                            "description": "Risk level for this step."
                        }
                    },
                    "required": ["id", "title", "detail", "files", "commands", "risk"],
                    "additionalProperties": false
                }
            },
            "verification": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Exact commands and checks proving completion."
            },
            "open_questions": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Non-blocking residual notes (or empty array)."
            }
        },
        "required": ["goal", "steps", "verification", "open_questions"],
        "additionalProperties": false
    })
}

pub fn update_plan_step_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "id": {
                "type": "string",
                "description": "Step ID from the active approved plan."
            },
            "status": {
                "type": "string",
                "enum": ["pending", "in_progress", "done", "blocked"],
                "description": "Updated step status."
            },
            "evidence": {
                "type": "string",
                "description": "Concrete verifiable evidence (required non-empty when status is 'done')."
            }
        },
        "required": ["id", "status"],
        "additionalProperties": false
    })
}

/// Returns plan lifecycle `ToolSpec` declarations gated strictly by `PermissionMode` and `WorkflowStage`:
/// - `submit_plan`: ONLY in `PermissionMode::Plan`.
/// - `update_plan_step`: ONLY in `WorkflowStage::Execute | Dispatched | Verify` (and never in `Plan` mode).
pub fn plan_tool_specs(mode: PermissionMode, workflow: Option<&WorkflowState>) -> Vec<ToolSpec> {
    let mut specs = Vec::new();
    if mode == PermissionMode::Plan {
        specs.push(SUBMIT_PLAN.spec(&ActiveToolFlags::default()));
    } else if let Some(wf) = workflow {
        if matches!(
            wf.stage,
            WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
        ) {
            specs.push(UPDATE_PLAN_STEP.spec(&ActiveToolFlags::default()));
        }
    }
    specs
}

pub(crate) fn submit_plan_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: SUBMIT_PLAN_TOOL_NAME,
        description: "Submit a decision-complete structured plan for user approval and stop immediately (Plan Mode only).",
        parameters: submit_plan_schema(),
    }
}

pub(crate) fn update_plan_step_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: UPDATE_PLAN_STEP_TOOL_NAME,
        description: "Update progress on an approved plan step. Marking a step 'done' requires non-empty verifiable evidence.",
        parameters: update_plan_step_schema(),
    }
}

fn format_submitted_plan_markdown(state: &WorkflowState) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "### Plan Submitted for Approval\n\n**Goal:** {}",
        state.summary
    ));
    if !state.steps.is_empty() {
        lines.push("\n**Steps:**".to_string());
        for (idx, step) in state.steps.iter().enumerate() {
            let mut item = format!(
                "{}. `{}` — **{}** (risk: {})",
                idx + 1,
                step.id,
                step.title,
                step.risk
            );
            if !step.detail.trim().is_empty() {
                item.push_str(&format!("\n   - {}", step.detail.trim()));
            }
            if !step.files.is_empty() {
                item.push_str(&format!("\n   - Files: {}", step.files.join(", ")));
            }
            if !step.commands.is_empty() {
                item.push_str(&format!("\n   - Commands: {}", step.commands.join("; ")));
            }
            lines.push(item);
        }
    }
    if !state.verification.is_empty() {
        lines.push("\n**Verification:**".to_string());
        for v in &state.verification {
            lines.push(format!("- {v}"));
        }
    }
    if !state.open_questions.is_empty() {
        lines.push("\n**Notes / Open Questions:**".to_string());
        for q in &state.open_questions {
            lines.push(format!("- {q}"));
        }
    }
    lines.join("\n")
}

/// Executes `submit_plan` or `update_plan_step` against `Store`, enforcing mode & stage invariants.
pub(crate) fn execute_plan_tool(
    tool_name: &str,
    raw_arguments: &str,
    store: &dyn Store,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<ToolExecOutcome> {
    match tool_name {
        SUBMIT_PLAN_TOOL_NAME => execute_submit_plan(raw_arguments, store, conversation_id, sink),
        UPDATE_PLAN_STEP_TOOL_NAME => {
            execute_update_plan_step(raw_arguments, store, conversation_id, sink)
        }
        other => Err(AppError::InvalidInput(format!(
            "Unknown plan tool '{other}'"
        ))),
    }
}

fn execute_submit_plan(
    raw_arguments: &str,
    store: &dyn Store,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<ToolExecOutcome> {
    let conv = store.get_conversation(conversation_id)?;
    if conv.permission_mode != PermissionMode::Plan {
        return Err(AppError::coded(
            "WFL-020",
            ErrorClass::UserFixable,
            "submit_plan is only available in Plan mode.",
        ));
    }
    let args: SubmitPlanArgs = serde_json::from_str(raw_arguments)
        .map_err(|err| AppError::InvalidInput(format!("Invalid submit_plan arguments: {err}")))?;

    let goal = args.goal.trim();
    if goal.is_empty() {
        return Err(AppError::InvalidInput(
            "submit_plan requires a non-empty 'goal'".to_string(),
        ));
    }
    if args.steps.is_empty() {
        return Err(AppError::InvalidInput(
            "submit_plan requires at least one step".to_string(),
        ));
    }

    let mut seen_ids = HashSet::new();
    let mut steps = Vec::with_capacity(args.steps.len());
    for raw_step in args.steps {
        let id = raw_step.id.trim().to_string();
        let title = raw_step.title.trim().to_string();
        if id.is_empty() || title.is_empty() {
            return Err(AppError::InvalidInput(
                "Each plan step must have a non-empty 'id' and 'title'".to_string(),
            ));
        }
        if !seen_ids.insert(id.clone()) {
            return Err(AppError::InvalidInput(format!(
                "Duplicate plan step id '{id}'"
            )));
        }
        let risk = raw_step.risk.trim().to_ascii_lowercase();
        if !matches!(risk.as_str(), "low" | "medium" | "high") {
            return Err(AppError::InvalidInput(format!(
                "Invalid risk level '{}' for step '{}'; expected low, medium, or high",
                raw_step.risk, id
            )));
        }
        let files: Vec<String> = raw_step
            .files
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let commands: Vec<String> = raw_step
            .commands
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let verify_cmd = commands.first().cloned();
        steps.push(WorkflowPlanStep {
            id,
            title,
            done: false,
            verify_cmd,
            detail: raw_step.detail.trim().to_string(),
            files,
            commands,
            risk,
            evidence: None,
        });
    }

    let verification: Vec<String> = args
        .verification
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let open_questions: Vec<String> = args
        .open_questions
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let existing = store.get_workflow_state(conversation_id)?;
    let (grounding_warnings, read_files, verified_commands) = match existing {
        Some(prev) => (
            prev.grounding_warnings,
            prev.read_files,
            prev.verified_commands,
        ),
        None => (Vec::new(), Vec::new(), Vec::new()),
    };

    let state = WorkflowState {
        conversation_id: conversation_id.to_string(),
        stage: WorkflowStage::AwaitingApproval,
        summary: goal.to_string(),
        steps,
        verification,
        open_questions,
        grounding_warnings,
        read_files,
        verified_commands,
        updated_at: String::new(),
    };
    let saved = store.save_workflow_state(&state)?;

    sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
        task_id: format!("wf:{conversation_id}"),
        kind: BackgroundTaskKind::Workflow,
        title: saved.summary.clone(),
        status: BackgroundTaskStatus::AwaitingApproval,
        conversation_id: Some(conversation_id.to_string()),
        run_id: None,
        progress_pct: Some(0),
        stage: Some("awaiting_approval".to_string()),
        log_summary: format!("{} step(s) awaiting approval", saved.steps.len()),
        started_at: saved.updated_at.clone(),
        updated_at: saved.updated_at.clone(),
        cancellable: true,
    }));

    Ok(ToolExecOutcome::PlanSubmitted(
        format_submitted_plan_markdown(&saved),
    ))
}

fn execute_update_plan_step(
    raw_arguments: &str,
    store: &dyn Store,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<ToolExecOutcome> {
    let args: UpdatePlanStepArgs = serde_json::from_str(raw_arguments).map_err(|err| {
        AppError::InvalidInput(format!("Invalid update_plan_step arguments: {err}"))
    })?;
    let step_id = args.id.trim();
    if step_id.is_empty() {
        return Err(AppError::InvalidInput(
            "update_plan_step requires a non-empty 'id'".to_string(),
        ));
    }
    let status = args.status.trim().to_ascii_lowercase();
    if !matches!(
        status.as_str(),
        "pending" | "in_progress" | "done" | "blocked"
    ) {
        return Err(AppError::InvalidInput(format!(
            "Invalid status '{}' for update_plan_step; expected pending, in_progress, done, or blocked",
            args.status
        )));
    }
    let clean_evidence = args
        .evidence
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    if status == "done" && clean_evidence.is_none() {
        return Err(AppError::coded(
            "WFL-022",
            ErrorClass::UserFixable,
            "Marking a plan step 'done' requires non-empty verifiable evidence.",
        ));
    }

    let mut wf = store.get_workflow_state(conversation_id)?.ok_or_else(|| {
        AppError::coded(
            "WFL-021",
            ErrorClass::UserFixable,
            "No active workflow plan exists for this conversation.",
        )
    })?;
    if !matches!(
        wf.stage,
        WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
    ) {
        return Err(AppError::coded(
            "WFL-021",
            ErrorClass::UserFixable,
            format!(
                "update_plan_step is only available in Execute or Verify stage (current: {:?}).",
                wf.stage
            ),
        ));
    }

    let Some(target) = wf.steps.iter_mut().find(|s| s.id == step_id) else {
        return Err(AppError::NotFound(format!(
            "Plan step '{step_id}' not found in active workflow"
        )));
    };
    target.done = status == "done";
    if let Some(ref ev) = clean_evidence {
        target.evidence = Some(ev.clone());
    }
    let updated_done = target.done;
    let updated_evidence = target.evidence.clone();

    let saved = store.save_workflow_state(&wf)?;
    let completed_steps = saved.steps.iter().filter(|s| s.done).count();
    let total_steps = saved.steps.len();
    let pct = if total_steps > 0 {
        ((completed_steps * 100) / total_steps).min(100) as u8
    } else {
        0
    };
    sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
        task_id: format!("wf:{conversation_id}"),
        kind: BackgroundTaskKind::Workflow,
        title: saved.summary.clone(),
        status: BackgroundTaskStatus::Running,
        conversation_id: Some(conversation_id.to_string()),
        run_id: None,
        progress_pct: Some(pct),
        stage: Some(
            match saved.stage {
                WorkflowStage::Plan => "plan",
                WorkflowStage::AwaitingApproval => "awaiting_approval",
                WorkflowStage::Execute => "execute",
                WorkflowStage::Dispatched => "dispatched",
                WorkflowStage::Verify => "verify",
                WorkflowStage::Completed => "completed",
                WorkflowStage::Cancelled => "cancelled",
            }
            .to_string(),
        ),
        log_summary: format!("{completed_steps}/{total_steps} step(s) done"),
        started_at: saved.updated_at.clone(),
        updated_at: saved.updated_at.clone(),
        cancellable: true,
    }));

    let out = UpdatePlanStepOutput {
        id: step_id.to_string(),
        status,
        done: updated_done,
        evidence: updated_evidence,
        completed_steps,
        total_steps,
    };
    Ok(ToolExecOutcome::Output(serde_json::to_string(&out)?))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use crate::tests::temporary_store;

    use super::*;

    struct CaptureSink(Mutex<Vec<RunEvent>>);
    impl EventSink for CaptureSink {
        fn emit(&self, event: RunEvent) {
            self.0.lock().expect("lock").push(event);
        }
    }

    #[test]
    fn submit_plan_persists_awaiting_approval_and_update_plan_step_requires_evidence() {
        let (dir, store) = temporary_store();
        let conv = store
            .create_conversation(Some("Plan".to_string()), None, None)
            .expect("conv");
        let sink = CaptureSink(Mutex::new(Vec::new()));

        // Outside Plan mode -> WFL-020
        let args = json!({
            "goal": "Refactor prompt",
            "steps": [{
                "id": "s1",
                "title": "Add v2 template",
                "detail": "Create l1_protocol_v2.md",
                "files": ["crates/core/src/prompt/templates/l1_protocol_v2.md"],
                "commands": ["cargo test -p core"],
                "risk": "low"
            }],
            "verification": ["pnpm check"],
            "open_questions": []
        })
        .to_string();
        let err = execute_plan_tool(SUBMIT_PLAN_TOOL_NAME, &args, &store, &conv.id, &sink)
            .err()
            .expect("submit_plan outside Plan must fail");
        assert_eq!(err.code(), "WFL-020");

        // Switch to Plan mode -> succeeds & returns PlanSubmitted
        store
            .update_conversation_permission(&conv.id, PermissionMode::Plan)
            .expect("plan mode");
        let outcome = execute_plan_tool(SUBMIT_PLAN_TOOL_NAME, &args, &store, &conv.id, &sink)
            .expect("submit_plan succeeds");
        assert!(matches!(outcome, ToolExecOutcome::PlanSubmitted(_)));
        let wf = store
            .get_workflow_state(&conv.id)
            .expect("get wf")
            .expect("wf saved");
        assert_eq!(wf.stage, WorkflowStage::AwaitingApproval);
        assert_eq!(wf.summary, "Refactor prompt");
        assert_eq!(wf.steps.len(), 1);
        assert_eq!(wf.verification, vec!["pnpm check".to_string()]);

        // update_plan_step in AwaitingApproval -> WFL-021
        let done_no_ev = json!({ "id": "s1", "status": "done" }).to_string();
        let stage_err = execute_plan_tool(
            UPDATE_PLAN_STEP_TOOL_NAME,
            &json!({ "id": "s1", "status": "in_progress" }).to_string(),
            &store,
            &conv.id,
            &sink,
        )
        .err()
        .expect("update_plan_step before Execute must fail");
        assert_eq!(stage_err.code(), "WFL-021");

        // Enter Execute stage -> done without evidence fails with WFL-022
        let mut wf_exec = wf;
        wf_exec.stage = WorkflowStage::Execute;
        store.save_workflow_state(&wf_exec).expect("save exec");
        let ev_err = execute_plan_tool(
            UPDATE_PLAN_STEP_TOOL_NAME,
            &done_no_ev,
            &store,
            &conv.id,
            &sink,
        )
        .err()
        .expect("done without evidence must fail");
        assert_eq!(ev_err.code(), "WFL-022");

        // Done WITH evidence succeeds & persists evidence
        let report = dir.path().join("verification.txt");
        std::fs::write(&report, "Verified the plan fixture").expect("create verification artifact");
        let evidence = std::fs::read_to_string(&report).expect("read evidence");
        let done_with_ev = json!({
            "id": "s1",
            "status": "done",
            "evidence": evidence
        })
        .to_string();
        let ok = execute_plan_tool(
            UPDATE_PLAN_STEP_TOOL_NAME,
            &done_with_ev,
            &store,
            &conv.id,
            &sink,
        )
        .expect("done with evidence succeeds");
        assert!(matches!(ok, ToolExecOutcome::Output(_)));
        drop(store);
        let reopened = store::SqliteStore::open_with_secret_mode(
            dir.path().join("core.db"),
            store::SecretBackendMode::File,
        )
        .expect("reopen plan database");
        let wf_after = reopened
            .get_workflow_state(&conv.id)
            .expect("get wf after")
            .expect("wf exists");
        assert!(wf_after.steps[0].done);
        assert_eq!(
            wf_after.steps[0].evidence.as_deref(),
            Some(evidence.as_str())
        );
    }
}
