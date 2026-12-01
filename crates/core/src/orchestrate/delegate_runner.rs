//! Layer 3 `DelegateExecutor` implementing Section 6.3 multi-agent orchestration:
//! - Single-source contracts & versioned templates from `crate::tools::delegate` (Rule 5)
//! - Isolated sub-runs (task brief + role template + role tool allowlist, NO parent history)
//! - Strictly clamped cumulative budgets across `worker + verifier + rework`:
//!   never exceeds `parent_remaining_steps` or `parent_remaining_duration`
//! - Cascading cancellation via parent `cancel_rx`
//! - Code-enforced store-backed evidence validation (`enforce_evidence_requirement_with_store`)
//! - Code-enforced independent `verifier` sub-run + at most 1 rework cycle (`MAX_REWORK_ATTEMPTS = 1`)

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use uuid::Uuid;

use kernel::{AppResult, EventSink, RunPhase, Store};

use crate::run::delegate_port::{DelegateExecutionRequest, DelegateExecutor};
use crate::run::events::RunTraceRecorder;
use crate::run::runner::RunEngine;
use crate::run::role_resolution::resolve_agent_role;
use crate::run::sub_run::{SubRunOutcome, SubRunSpec};
use crate::run::sub_run_worktree::{apply_worktree_merge_outcome, OwnedWorktreeHandle};
use crate::tools::delegate::{
    enforce_evidence_requirement_with_store, is_valid_evidence_ref, parse_delegate_args,
    BuiltInRole, DelegateRequest, DelegateResult, DelegateStatus, DelegateToolPayload,
};

pub const MAX_REWORK_ATTEMPTS: u32 = 1;

/// Computes the clamped `(max_steps, max_duration)` for a child sub-run against the remaining
/// cumulative parent budget. Returns `None` when remaining parent steps or duration is exhausted.
pub fn compute_remaining_child_budget(
    role: BuiltInRole,
    requested_steps: Option<u32>,
    requested_duration_secs: Option<u64>,
    parent_remaining_steps: u32,
    parent_remaining_duration: Duration,
    cumulative_steps_used: u32,
    elapsed: Duration,
) -> Option<(u32, Duration)> {
    let rem_steps = parent_remaining_steps.saturating_sub(cumulative_steps_used);
    let rem_dur = parent_remaining_duration.saturating_sub(elapsed);
    if rem_steps == 0 || rem_dur.is_zero() {
        return None;
    }
    let rem_secs = rem_dur.as_secs().max(1);
    let limits = role.effective_limits(
        requested_steps,
        requested_duration_secs,
        rem_steps,
        rem_secs,
    );
    if limits.max_tool_steps == 0 || limits.max_duration_secs == 0 {
        return None;
    }
    let clamped_dur = Duration::from_secs(limits.max_duration_secs).min(rem_dur);
    if clamped_dur.is_zero() {
        return None;
    }
    Some((limits.max_tool_steps, clamped_dur))
}

/// Collects candidate evidence reference IDs from sub-run produced refs and conclusion text,
/// then verifies every single candidate against `store.get_stored_output_for_conversation`
/// via the canonical `enforce_evidence_requirement_with_store` guard so fabricated or
/// cross-conversation IDs of any prefix are rejected (P1).
pub fn collect_verified_evidence(
    store: &dyn Store,
    conversation_id: &str,
    produced_refs: &[String],
    text: &str,
) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut push_candidate = |raw: &str| {
        let clean = raw.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | ':' | '.')
        });
        if is_valid_evidence_ref(clean) && !candidates.iter().any(|v| v == clean) {
            candidates.push(clean.to_string());
        }
    };

    for r in produced_refs {
        push_candidate(r);
    }
    for token in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | '(' | '[' | ']' | '{' | '}' | ';')
    }) {
        push_candidate(token);
    }

    let checked = enforce_evidence_requirement_with_store(
        DelegateResult::new(DelegateStatus::Completed, String::new(), candidates),
        store,
        conversation_id,
    );
    checked.evidence
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VerifierCriterionResult {
    Met,
    NotMet,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct VerifierCriterionV2 {
    text: String,
    result: VerifierCriterionResult,
    checked: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct VerifierV2Payload {
    passed: bool,
    criteria: Vec<VerifierCriterionV2>,
    rework: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VerifierVerdict {
    passed: bool,
    parse_failed: bool,
    feedback: String,
    raw_output: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WorkerV2Status {
    Completed,
    Incomplete,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct WorkerV2Payload {
    status: WorkerV2Status,
    summary: String,
    evidence: Vec<String>,
    unverified: Vec<String>,
    blockers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedWorkerOutput {
    pub(crate) reported_status: Option<DelegateStatus>,
    pub(crate) conclusion: String,
    pub(crate) declared_evidence: Vec<String>,
}

pub(crate) fn parse_worker_v2_output(raw: &str) -> ParsedWorkerOutput {
    let trimmed = raw.trim();
    match serde_json::from_str::<WorkerV2Payload>(trimmed) {
        Ok(payload) => {
            let status = match payload.status {
                WorkerV2Status::Completed => DelegateStatus::Completed,
                WorkerV2Status::Incomplete => DelegateStatus::Incomplete,
                WorkerV2Status::Failed => DelegateStatus::Failed,
            };
            let mut conclusion = payload.summary.trim().to_string();
            let unverified: Vec<String> = payload
                .unverified
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let blockers: Vec<String> = payload
                .blockers
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !unverified.is_empty() {
                if !conclusion.is_empty() {
                    conclusion.push('\n');
                }
                conclusion.push_str(&format!("Unverified: {}", unverified.join("; ")));
            }
            if !blockers.is_empty() {
                if !conclusion.is_empty() {
                    conclusion.push('\n');
                }
                conclusion.push_str(&format!("Blockers: {}", blockers.join("; ")));
            }
            ParsedWorkerOutput {
                reported_status: Some(status),
                conclusion,
                declared_evidence: payload.evidence,
            }
        }
        Err(_) => ParsedWorkerOutput {
            reported_status: None,
            conclusion: trimmed.to_string(),
            declared_evidence: Vec::new(),
        },
    }
}

/// Strictly parses Verifier v2 JSON (`{ passed, criteria: [{ text, result, checked }], rework }`).
/// NEVER falls back to plain text prefix matching (`PASS` etc.). `passed` is accepted as `true`
/// ONLY when `payload.passed` is true, `criteria` is non-empty, and every criterion has
/// `result == "met"`. Any non-JSON or malformed output fails verification.
fn parse_verifier_verdict(raw: &str) -> VerifierVerdict {
    let trimmed = raw.trim();
    match serde_json::from_str::<VerifierV2Payload>(trimmed) {
        Ok(payload) => {
            let all_met = !payload.criteria.is_empty()
                && payload
                    .criteria
                    .iter()
                    .all(|c| c.result == VerifierCriterionResult::Met);
            let effective_passed = payload.passed && all_met;
            let rework_trimmed = payload.rework.trim();
            let feedback = if effective_passed {
                let checked_summary: Vec<String> = payload
                    .criteria
                    .iter()
                    .map(|c| format!("{} [{}]", c.text.trim(), c.checked.trim()))
                    .collect();
                format!("Accepted by verifier ({}).", checked_summary.join("; "))
            } else if !rework_trimmed.is_empty() {
                rework_trimmed.to_string()
            } else if payload.passed && !all_met {
                let unmet: Vec<String> = payload
                    .criteria
                    .iter()
                    .filter(|c| c.result != VerifierCriterionResult::Met)
                    .map(|c| format!("{} ({:?})", c.text.trim(), c.result))
                    .collect();
                if unmet.is_empty() {
                    "Rejected by verifier: passed=true requires at least one met criterion."
                        .to_string()
                } else {
                    format!(
                        "Rejected by verifier: passed=true contradicted by unmet criteria: {}",
                        unmet.join("; ")
                    )
                }
            } else {
                "Rejected by verifier without rework details.".to_string()
            };
            VerifierVerdict {
                passed: effective_passed,
                parse_failed: false,
                feedback,
                raw_output: trimmed.to_string(),
            }
        }
        Err(err) => VerifierVerdict {
            passed: false,
            parse_failed: true,
            feedback: format!(
                "Verifier output was not valid v2 JSON ({err}); raw output recorded in run_trace."
            ),
            raw_output: trimmed.to_string(),
        },
    }
}

/// Default Layer 3 `DelegateExecutor` backed by a cycle-free clone of `RunEngine`.
pub struct DefaultDelegateExecutor {
    sub_runner: RunEngine,
}

impl DefaultDelegateExecutor {
    pub fn new(sub_runner: RunEngine) -> Self {
        Self { sub_runner }
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_payload(
        &self,
        parent_trace: &RunTraceRecorder<'_>,
        conversation_id: &str,
        role: BuiltInRole,
        status: DelegateStatus,
        conclusion: String,
        evidence: Vec<String>,
        child_run_id: String,
        rework_attempts: u32,
        verified: Option<bool>,
        verification_feedback: Option<String>,
        cumulative_steps_used: u32,
    ) -> AppResult<String> {
        let enforced = enforce_evidence_requirement_with_store(
            DelegateResult::new(status, conclusion, evidence),
            self.sub_runner.store.as_ref(),
            conversation_id,
        );
        let payload = DelegateToolPayload {
            result: enforced,
            role,
            child_run_id,
            rework_attempts,
            verified,
            verification_feedback,
        };
        let serialized = serde_json::to_string(&payload)?;
        parent_trace.record(
            RunPhase::ExecutingTool,
            0,
            rework_attempts,
            cumulative_steps_used,
            "delegate_completed",
            None,
            serialized.clone(),
        );
        Ok(serialized)
    }

    fn parse_with_custom_role(
        &self,
        raw_arguments: &str,
    ) -> AppResult<(DelegateRequest, Option<kernel::CustomRoleConfig>)> {
        match parse_delegate_args(raw_arguments) {
            Ok(req) => Ok((req, None)),
            Err(builtin_err) => {
                let raw_val: serde_json::Value = match serde_json::from_str(raw_arguments) {
                    Ok(v) => v,
                    Err(_) => return Err(builtin_err),
                };
                let Some(raw_role) = raw_val.get("role").and_then(|v| v.as_str()) else {
                    return Err(builtin_err);
                };
                let resolved = resolve_agent_role(self.sub_runner.store.as_ref(), raw_role)?;
                let Some(custom) = resolved.custom else {
                    return Err(builtin_err);
                };
                let mut patched = raw_val.clone();
                if let Some(obj) = patched.as_object_mut() {
                    obj.insert(
                        "role".to_string(),
                        serde_json::Value::String("general".to_string()),
                    );
                }
                let mut parsed = parse_delegate_args(&patched.to_string())?;
                parsed.max_tool_steps = Some(
                    parsed
                        .max_tool_steps
                        .map(|s| s.min(custom.max_tool_steps))
                        .unwrap_or(custom.max_tool_steps),
                );
                parsed.max_duration_secs = Some(
                    parsed
                        .max_duration_secs
                        .map(|d| d.min(custom.max_duration_secs))
                        .unwrap_or(custom.max_duration_secs),
                );
                Ok((parsed, Some(custom)))
            }
        }
    }

    async fn run_delegate_inner(
        &self,
        req: DelegateExecutionRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let (parsed, custom_role) = self.parse_with_custom_role(&req.raw_arguments)?;
        let task = parsed.task;
        let role = parsed.role;
        let criteria = parsed.acceptance_criteria.or_else(|| {
            if custom_role.is_none() {
                role.default_acceptance_criteria().map(ToString::to_string)
            } else {
                None
            }
        });

        let parent_trace = RunTraceRecorder::with_parent_and_role(
            self.sub_runner.store.as_ref(),
            &req.parent_run_id,
            None,
            &req.conversation_id,
            "assistant",
        );

        let delegate_started = Instant::now();
        let mut cumulative_steps_used: u32 = 0;
        let mut rework_attempts: u32 = 0;
        let mut rework_feedback: Option<String> = None;
        let mut last_sub_run_id = String::new();
        let mut last_conclusion = String::new();
        let mut last_evidence: Vec<String> = Vec::new();
        let mut last_verified: Option<bool> = None;
        let mut last_verifier_feedback: Option<String> = None;

        loop {
            if *req.cancel_rx.borrow() {
                return self.finalize_payload(
                    &parent_trace,
                    &req.conversation_id,
                    role,
                    DelegateStatus::Cancelled,
                    last_conclusion,
                    last_evidence,
                    last_sub_run_id,
                    rework_attempts,
                    last_verified,
                    last_verifier_feedback,
                    cumulative_steps_used,
                );
            }

            let Some((worker_steps, worker_dur)) = compute_remaining_child_budget(
                role,
                parsed.max_tool_steps,
                parsed.max_duration_secs,
                req.parent_remaining_steps,
                req.parent_remaining_duration,
                cumulative_steps_used,
                delegate_started.elapsed(),
            ) else {
                let budget_note =
                    "Parent step or duration budget exhausted before delegated worker could continue."
                        .to_string();
                let feedback = match last_verifier_feedback {
                    Some(prev) => format!("{prev} ({budget_note})"),
                    None => budget_note,
                };
                return self.finalize_payload(
                    &parent_trace,
                    &req.conversation_id,
                    role,
                    DelegateStatus::Incomplete,
                    last_conclusion,
                    last_evidence,
                    last_sub_run_id,
                    rework_attempts,
                    Some(false),
                    Some(feedback),
                    cumulative_steps_used,
                );
            };

            let worker_run_id = Uuid::new_v4().to_string();
            last_sub_run_id = worker_run_id.clone();

            let worker_brief = match (&criteria, &rework_feedback) {
                (Some(crit), Some(fb)) => format!(
                    "Task:\n{task}\n\nAcceptance Criteria:\n{crit}\n\nRework Feedback (attempt {rework_attempts}/{MAX_REWORK_ATTEMPTS}):\n{fb}\n\nAddress the feedback using your tools and cite exact reference IDs."
                ),
                (Some(crit), None) => format!(
                    "Task:\n{task}\n\nAcceptance Criteria:\n{crit}\n\nUse your tools to produce verifiable stored evidence before concluding."
                ),
                (None, Some(fb)) => format!(
                    "Task:\n{task}\n\nRework Feedback (attempt {rework_attempts}/{MAX_REWORK_ATTEMPTS}):\n{fb}"
                ),
                (None, None) => task.clone(),
            };

            let worker_spec = SubRunSpec {
                run_id: worker_run_id,
                parent_run_id: req.parent_run_id.clone(),
                conversation_id: req.conversation_id.clone(),
                role,
                custom_role: custom_role.clone(),
                task_brief: worker_brief,
                model_id: req.model_id.clone(),
                enable_thinking: req.enable_thinking,
                enable_browser: req.enable_browser,
                parent_tainted_by_untrusted: req.parent_tainted_by_untrusted,
                max_steps: worker_steps,
                max_duration: worker_dur,
                cancel_rx: req.cancel_rx.clone(),
            };

            let worker_outcome: SubRunOutcome = self
                .sub_runner
                .execute_sub_run_with_worktree_control(worker_spec, Arc::clone(&sink), true, None)
                .await?;
            let mut pending_wt: Option<OwnedWorktreeHandle> = worker_outcome.owned_worktree;
            cumulative_steps_used =
                cumulative_steps_used.saturating_add(worker_outcome.tool_calls_executed);
            let parsed_worker = parse_worker_v2_output(&worker_outcome.content);
            last_conclusion = parsed_worker.conclusion;

            let mut candidate_refs = worker_outcome.produced_refs;
            candidate_refs.extend(parsed_worker.declared_evidence);
            let verified_refs = collect_verified_evidence(
                self.sub_runner.store.as_ref(),
                &req.conversation_id,
                &candidate_refs,
                &last_conclusion,
            );
            for r in verified_refs {
                if !last_evidence.contains(&r) {
                    last_evidence.push(r);
                }
            }

            if worker_outcome.cancelled {
                if let Some(wt) = pending_wt.take() {
                    let _discarded = self
                        .sub_runner
                        .finalize_deferred_sub_run_worktree(wt, false)
                        .await;
                }
                return self.finalize_payload(
                    &parent_trace,
                    &req.conversation_id,
                    role,
                    DelegateStatus::Cancelled,
                    last_conclusion,
                    last_evidence,
                    last_sub_run_id,
                    rework_attempts,
                    last_verified,
                    last_verifier_feedback,
                    cumulative_steps_used,
                );
            }

            let has_evidence = !last_evidence.is_empty();

            if let Some(ref crit) = criteria {
                let Some((v_steps, v_dur)) = compute_remaining_child_budget(
                    BuiltInRole::Verifier,
                    None,
                    None,
                    req.parent_remaining_steps,
                    req.parent_remaining_duration,
                    cumulative_steps_used,
                    delegate_started.elapsed(),
                ) else {
                    if let Some(wt) = pending_wt.take() {
                        let _discarded = self
                            .sub_runner
                            .finalize_deferred_sub_run_worktree(wt, false)
                            .await;
                    }
                    return self.finalize_payload(
                        &parent_trace,
                        &req.conversation_id,
                        role,
                        DelegateStatus::Incomplete,
                        last_conclusion,
                        last_evidence,
                        last_sub_run_id,
                        rework_attempts,
                        Some(false),
                        Some(
                            "Parent step or duration budget exhausted before independent verification could run."
                                .to_string(),
                        ),
                        cumulative_steps_used,
                    );
                };

                let verifier_run_id = Uuid::new_v4().to_string();
                let verifier_brief = format!(
                    "Evaluate whether the worker output satisfies the acceptance criteria.\n\n\
Task:\n{task}\n\n\
Acceptance Criteria:\n{crit}\n\n\
Worker Role: {}\n\
Worker Conclusion:\n{last_conclusion}\n\n\
Verified Stored Evidence Refs: {}\n\n\
Reply with ONLY one JSON object matching: {{\"passed\": true|false, \"criteria\": [{{\"text\": \"...\", \"result\": \"met\"|\"not_met\"|\"unknown\", \"checked\": \"ref_... or what you inspected\"}}], \"rework\": \"...\"}}",
                    role.as_str(),
                    if last_evidence.is_empty() {
                        "(NONE — no stored evidence references exist)".to_string()
                    } else {
                        last_evidence.join(", ")
                    }
                );
                let verifier_spec = SubRunSpec {
                    run_id: verifier_run_id.clone(),
                    parent_run_id: req.parent_run_id.clone(),
                    conversation_id: req.conversation_id.clone(),
                    role: BuiltInRole::Verifier,
                    custom_role: None,
                    task_brief: verifier_brief,
                    model_id: req.model_id.clone(),
                    enable_thinking: false,
                    enable_browser: req.enable_browser,
                    parent_tainted_by_untrusted: req.parent_tainted_by_untrusted,
                    max_steps: v_steps,
                    max_duration: v_dur,
                    cancel_rx: req.cancel_rx.clone(),
                };
                // R2: Let Verifier inspect the worker's isolated worktree while parent HEAD stays untouched.
                let verifier_wt_override = pending_wt
                    .as_ref()
                    .map(|h| h.worktree_path().to_path_buf());
                let v_res = match verifier_wt_override {
                    Some(wt_path) => {
                        self.sub_runner
                            .execute_sub_run_with_worktree_control(
                                verifier_spec,
                                Arc::clone(&sink),
                                false,
                                Some(wt_path),
                            )
                            .await
                    }
                    None => {
                        self.sub_runner
                            .execute_sub_run(verifier_spec, Arc::clone(&sink))
                            .await
                    }
                };
                let v_outcome = match v_res {
                    Ok(out) => out,
                    Err(err) => {
                        if let Some(wt) = pending_wt.take() {
                            let _discarded = self
                                .sub_runner
                                .finalize_deferred_sub_run_worktree(wt, false)
                                .await;
                        }
                        return Err(err);
                    }
                };
                cumulative_steps_used =
                    cumulative_steps_used.saturating_add(v_outcome.tool_calls_executed);

                if v_outcome.cancelled {
                    if let Some(wt) = pending_wt.take() {
                        let _discarded = self
                            .sub_runner
                            .finalize_deferred_sub_run_worktree(wt, false)
                            .await;
                    }
                    return self.finalize_payload(
                        &parent_trace,
                        &req.conversation_id,
                        role,
                        DelegateStatus::Cancelled,
                        last_conclusion,
                        last_evidence,
                        last_sub_run_id,
                        rework_attempts,
                        last_verified,
                        last_verifier_feedback,
                        cumulative_steps_used,
                    );
                }

                let verdict = parse_verifier_verdict(&v_outcome.content);
                let verifier_passed = verdict.passed && has_evidence;
                last_verified = Some(verifier_passed);
                last_verifier_feedback = Some(verdict.feedback.clone());
                if !verifier_passed {
                    let verifier_trace = RunTraceRecorder::with_parent_and_role(
                        self.sub_runner.store.as_ref(),
                        &verifier_run_id,
                        Some(&req.parent_run_id),
                        &req.conversation_id,
                        BuiltInRole::Verifier.as_str(),
                    );
                    if verdict.parse_failed {
                        let raw_preview: String = verdict.raw_output.chars().take(1200).collect();
                        verifier_trace.record(
                            RunPhase::Failed,
                            0,
                            rework_attempts,
                            cumulative_steps_used,
                            "verifier_parse_failed",
                            Some("VER-001"),
                            format!("{} raw={raw_preview}", verdict.feedback),
                        );
                    }
                    let reject_summary = if verdict.parse_failed {
                        let raw_preview: String = verdict.raw_output.chars().take(1200).collect();
                        format!("{} raw={raw_preview}", verdict.feedback)
                    } else {
                        verdict.feedback.clone()
                    };
                    verifier_trace.record(
                        RunPhase::Failed,
                        0,
                        rework_attempts,
                        cumulative_steps_used,
                        "verifier_rejected",
                        if verdict.parse_failed {
                            Some("VER-001")
                        } else {
                            None
                        },
                        reject_summary,
                    );
                }
                parent_trace.record(
                    RunPhase::ExecutingTool,
                    0,
                    rework_attempts,
                    cumulative_steps_used,
                    "delegate_verified",
                    None,
                    format!(
                        "role={} passed={} has_evidence={} rework={rework_attempts}",
                        role.as_str(),
                        verdict.passed,
                        has_evidence
                    ),
                );

                if verdict.passed && has_evidence {
                    if let Some(wt) = pending_wt.take() {
                        if let Some(merge_outcome) = self
                            .sub_runner
                            .finalize_deferred_sub_run_worktree(wt, true)
                            .await
                        {
                            let mut conflict_files = Vec::new();
                            apply_worktree_merge_outcome(
                                merge_outcome,
                                &mut last_conclusion,
                                &mut conflict_files,
                            );
                        }
                    }
                    return self.finalize_payload(
                        &parent_trace,
                        &req.conversation_id,
                        role,
                        DelegateStatus::Completed,
                        last_conclusion,
                        last_evidence,
                        last_sub_run_id,
                        rework_attempts,
                        Some(true),
                        last_verifier_feedback,
                        cumulative_steps_used,
                    );
                }

                // Verifier rejected (or missing evidence): discard worker worktree cleanly without touching parent!
                if let Some(wt) = pending_wt.take() {
                    let _discarded = self
                        .sub_runner
                        .finalize_deferred_sub_run_worktree(wt, false)
                        .await;
                }

                if rework_attempts < MAX_REWORK_ATTEMPTS {
                    let missing_note = if has_evidence {
                        verdict.feedback
                    } else {
                        format!(
                            "{} (Missing verifiable stored evidence refs; execute tools to produce stored output.)",
                            verdict.feedback
                        )
                    };
                    // Verify remaining parent budget before triggering rework pass.
                    if compute_remaining_child_budget(
                        role,
                        parsed.max_tool_steps,
                        parsed.max_duration_secs,
                        req.parent_remaining_steps,
                        req.parent_remaining_duration,
                        cumulative_steps_used,
                        delegate_started.elapsed(),
                    )
                    .is_none()
                    {
                        return self.finalize_payload(
                            &parent_trace,
                            &req.conversation_id,
                            role,
                            DelegateStatus::Incomplete,
                            last_conclusion,
                            last_evidence,
                            last_sub_run_id,
                            rework_attempts,
                            Some(false),
                            Some(format!(
                                "{missing_note} (Parent budget exhausted; skipped rework pass.)"
                            )),
                            cumulative_steps_used,
                        );
                    }
                    rework_attempts += 1;
                    rework_feedback = Some(missing_note.clone());
                    parent_trace.record(
                        RunPhase::ExecutingTool,
                        0,
                        rework_attempts,
                        cumulative_steps_used,
                        "delegate_rework",
                        None,
                        format!(
                            "role={} rework={rework_attempts} feedback={missing_note}",
                            role.as_str()
                        ),
                    );
                    continue;
                }

                // Exhausted max 1 rework -> Incomplete (never infinite loop)
                return self.finalize_payload(
                    &parent_trace,
                    &req.conversation_id,
                    role,
                    DelegateStatus::Incomplete,
                    last_conclusion,
                    last_evidence,
                    last_sub_run_id,
                    rework_attempts,
                    Some(false),
                    last_verifier_feedback,
                    cumulative_steps_used,
                );
            } else {
                // No acceptance_criteria supplied: honor worker v2 status and enforce hard
                // store-backed evidence rule (`completed` without evidence -> `incomplete`).
                let final_status = match parsed_worker.reported_status {
                    Some(DelegateStatus::Failed) => DelegateStatus::Failed,
                    Some(DelegateStatus::Incomplete) => DelegateStatus::Incomplete,
                    Some(DelegateStatus::Completed) | Some(DelegateStatus::Cancelled) | None => {
                        if has_evidence {
                            DelegateStatus::Completed
                        } else {
                            DelegateStatus::Incomplete
                        }
                    }
                };
                // Merge worktree ONLY when final_status is Completed (implies store-backed evidence).
                if let Some(wt) = pending_wt.take() {
                    let accept_merge = final_status == DelegateStatus::Completed;
                    if let Some(merge_outcome) = self
                        .sub_runner
                        .finalize_deferred_sub_run_worktree(wt, accept_merge)
                        .await
                    {
                        let mut conflict_files = Vec::new();
                        apply_worktree_merge_outcome(
                            merge_outcome,
                            &mut last_conclusion,
                            &mut conflict_files,
                        );
                    }
                }
                let feedback = if final_status == DelegateStatus::Completed {
                    None
                } else if final_status == DelegateStatus::Failed {
                    Some("Delegated worker reported status=failed.".to_string())
                } else if !has_evidence {
                    Some(
                        "No verifiable stored evidence references were produced; marked incomplete by code guardrail."
                            .to_string(),
                    )
                } else {
                    Some("Delegated worker reported status=incomplete.".to_string())
                };
                return self.finalize_payload(
                    &parent_trace,
                    &req.conversation_id,
                    role,
                    final_status,
                    last_conclusion,
                    last_evidence,
                    last_sub_run_id,
                    rework_attempts,
                    None,
                    feedback,
                    cumulative_steps_used,
                );
            }
        }
    }
}

impl DelegateExecutor for DefaultDelegateExecutor {
    fn execute_delegate<'a>(
        &'a self,
        req: DelegateExecutionRequest,
        sink: Arc<dyn EventSink>,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'a>> {
        Box::pin(async move { self.run_delegate_inner(req, sink).await })
    }
}

/// Wires the Layer 3 `DefaultDelegateExecutor` into a `RunEngine` without creating any
/// `Arc` reference cycle (the inner sub-runner has `delegate_executor: None`).
pub fn wire_orchestrator(runner: RunEngine) -> RunEngine {
    let executor = Arc::new(DefaultDelegateExecutor::new(runner.clone()));
    runner.with_delegate_executor(executor)
}
