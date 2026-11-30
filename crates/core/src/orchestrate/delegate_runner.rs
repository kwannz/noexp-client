//! Layer 3 `DelegateExecutor` implementing Section 6.3 multi-agent orchestration:
//! - Isolated sub-runs (task brief + role prompt + role tool allowlist, NO parent history)
//! - Strictly clamped budgets: `min(role_limit, requested_limit, parent_remaining)`
//! - Cascading cancellation via parent `cancel_rx`
//! - Code-enforced evidence validation (verbal-only "completed" without stored refs -> `incomplete`)
//! - Code-enforced independent `verifier` sub-run + at most 1 rework cycle (`MAX_REWORK_ATTEMPTS = 1`)

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use kernel::{AppError, AppResult, EventSink, HarnessPhase};

use crate::run::delegate_port::{DelegateExecutionRequest, DelegateExecutor};
use crate::run::events::RunTraceRecorder;
use crate::run::runner::HarnessRunner;
use crate::run::sub_run::{SubRunOutcome, SubRunSpec};

pub const MAX_REWORK_ATTEMPTS: u32 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegateInput {
    pub task: String,
    #[serde(default = "default_role_name")]
    pub role: String,
    #[serde(default, alias = "acceptance_criteria")]
    pub acceptance_criteria: Option<String>,
    #[serde(default, alias = "max_tool_steps")]
    pub max_tool_steps: Option<u32>,
    #[serde(default, alias = "max_duration_secs")]
    pub max_duration_secs: Option<u64>,
}

fn default_role_name() -> String {
    "general".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegateStatus {
    Completed,
    Incomplete,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateOutput {
    pub status: DelegateStatus,
    pub role: String,
    pub conclusion: String,
    pub evidence: Vec<String>,
    pub rework_count: u32,
    pub verifier_feedback: Option<String>,
    pub sub_run_id: String,
}

#[derive(Debug, Clone)]
struct RoleRuntimeConfig {
    name: &'static str,
    prompt: &'static str,
    allowed_tools: &'static [&'static str],
    default_max_steps: u32,
    default_max_duration_secs: u64,
}

fn resolve_role_config(raw: &str) -> AppResult<RoleRuntimeConfig> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "researcher" | "调研" => Ok(RoleRuntimeConfig {
            name: "researcher",
            prompt: "You are a focused Research sub-agent. Gather factual, verifiable evidence using your allowed read-only tools. Cite exact stored reference IDs and never fabricate observations.",
            allowed_tools: &["ego_browser_run", "fetch_ref", "retrieve"],
            default_max_steps: 6,
            default_max_duration_secs: 300,
        }),
        "operator" | "操作" => Ok(RoleRuntimeConfig {
            name: "operator",
            prompt: "You are a careful Operations sub-agent. Inspect state before mutating, respect all guardrails and approvals, and report exact verified outputs.",
            allowed_tools: &["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve"],
            default_max_steps: 8,
            default_max_duration_secs: 360,
        }),
        "builder" | "构建" => Ok(RoleRuntimeConfig {
            name: "builder",
            prompt: "You are a Builder sub-agent. Produce complete, self-contained artifacts or technical designs grounded strictly in verified references.",
            allowed_tools: &["fetch_ref", "retrieve", "remember"],
            default_max_steps: 6,
            default_max_duration_secs: 300,
        }),
        "verifier" | "验收" => Ok(RoleRuntimeConfig {
            name: "verifier",
            prompt: "You are an independent Verification sub-agent. Strictly evaluate whether the worker's conclusion and stored evidence satisfy every acceptance criterion. Output JSON: {\"passed\": true|false, \"feedback\": \"concise explanation or concrete rework instructions\"}.",
            allowed_tools: &["fetch_ref", "retrieve"],
            default_max_steps: 4,
            default_max_duration_secs: 180,
        }),
        "" | "general" | "通用" => Ok(RoleRuntimeConfig {
            name: "general",
            prompt: "You are a General-purpose sub-agent. Complete the assigned task concisely using your allowed tools and provide concrete verifiable evidence.",
            allowed_tools: &["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve", "remember"],
            default_max_steps: 8,
            default_max_duration_secs: 360,
        }),
        other => Err(AppError::InvalidInput(format!(
            "Unknown delegate role '{other}'. Supported built-in roles: researcher, operator, builder, verifier, general."
        ))),
    }
}

/// Clamps sub-run step and duration budgets strictly below the parent run's remaining limits.
pub fn clamp_sub_run_limits(
    role_steps: u32,
    role_duration_secs: u64,
    requested_steps: Option<u32>,
    requested_duration_secs: Option<u64>,
    parent_remaining_steps: u32,
    parent_remaining_duration: Duration,
) -> (u32, Duration) {
    let mut steps = role_steps.max(1);
    if let Some(req_steps) = requested_steps {
        steps = steps.min(req_steps.max(1));
    }
    steps = steps.min(parent_remaining_steps.max(1));

    let mut dur = Duration::from_secs(role_duration_secs.max(1));
    if let Some(req_secs) = requested_duration_secs {
        dur = dur.min(Duration::from_secs(req_secs.max(1)));
    }
    dur = dur.min(parent_remaining_duration.max(Duration::from_secs(1)));
    (steps, dur)
}

/// Extracts any stored output reference IDs (`ref_sub_*`, `ref_tool_*`, `ref_ssh_*`) from
/// text and keeps ONLY IDs that exist in `store` (preventing fabricated evidence claims).
pub fn collect_verified_evidence(
    store: &dyn kernel::Store,
    produced_refs: &[String],
    text: &str,
) -> Vec<String> {
    let mut verified: Vec<String> = Vec::new();
    let mut push_if_valid = |candidate: &str| {
        let clean = candidate.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric() && c != '_' && c != '-'
        });
        if clean.is_empty() || verified.iter().any(|v| v == clean) {
            return;
        }
        if store.get_offloaded_ref(clean).is_ok() {
            verified.push(clean.to_string());
        }
    };

    for r in produced_refs {
        push_if_valid(r);
    }
    for token in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | '(' | '[' | ']' | '{' | '}' | ':' | ';')
    }) {
        if token.starts_with("ref_sub_")
            || token.starts_with("ref_tool_")
            || token.starts_with("ref_ssh_")
        {
            push_if_valid(token);
        }
    }
    verified
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VerifierVerdict {
    passed: bool,
    feedback: String,
}

fn parse_verifier_verdict(raw: &str) -> VerifierVerdict {
    let trimmed = raw.trim();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(passed) = val.get("passed").and_then(|v| v.as_bool()) {
            let feedback = val
                .get("feedback")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(if passed {
                    "Accepted by verifier."
                } else {
                    "Rejected by verifier without details."
                })
                .to_string();
            return VerifierVerdict { passed, feedback };
        }
    }
    // Extract embedded JSON object if surrounded by markdown fences.
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if start < end {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&trimmed[start..=end]) {
                if let Some(passed) = val.get("passed").and_then(|v| v.as_bool()) {
                    let feedback = val
                        .get("feedback")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .unwrap_or("")
                        .to_string();
                    return VerifierVerdict { passed, feedback };
                }
            }
        }
    }
    let upper = trimmed.to_ascii_uppercase();
    let passed = upper.starts_with("PASS") && !upper.starts_with("FAIL");
    VerifierVerdict {
        passed,
        feedback: trimmed.to_string(),
    }
}

/// Default Layer 3 `DelegateExecutor` backed by a cycle-free clone of `HarnessRunner`.
pub struct DefaultDelegateExecutor {
    sub_runner: HarnessRunner,
}

impl DefaultDelegateExecutor {
    pub fn new(sub_runner: HarnessRunner) -> Self {
        Self { sub_runner }
    }

    async fn run_delegate_inner(
        &self,
        req: DelegateExecutionRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let input: DelegateInput = serde_json::from_str(&req.raw_arguments).map_err(|err| {
            AppError::InvalidInput(format!("Invalid delegate arguments: {err}"))
        })?;
        let task = input.task.trim().to_string();
        if task.is_empty() {
            return Err(AppError::InvalidInput(
                "delegate requires a non-empty task description".to_string(),
            ));
        }

        let role_cfg = resolve_role_config(&input.role)?;
        let (max_steps, max_duration) = clamp_sub_run_limits(
            role_cfg.default_max_steps,
            role_cfg.default_max_duration_secs,
            input.max_tool_steps,
            input.max_duration_secs,
            req.parent_remaining_steps,
            req.parent_remaining_duration,
        );
        let criteria = input
            .acceptance_criteria
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let parent_trace = RunTraceRecorder::with_parent_and_role(
            self.sub_runner.store.as_ref(),
            &req.parent_run_id,
            None,
            &req.conversation_id,
            "assistant",
        );

        let mut rework_count: u32 = 0;
        let mut rework_feedback: Option<String> = None;
        let mut last_sub_run_id = String::new();
        let mut last_conclusion = String::new();
        let mut last_evidence: Vec<String> = Vec::new();
        let mut last_verifier_feedback: Option<String> = None;

        loop {
            if *req.cancel_rx.borrow() {
                let out = DelegateOutput {
                    status: DelegateStatus::Cancelled,
                    role: role_cfg.name.to_string(),
                    conclusion: last_conclusion,
                    evidence: last_evidence,
                    rework_count,
                    verifier_feedback: last_verifier_feedback,
                    sub_run_id: last_sub_run_id,
                };
                return Ok(serde_json::to_string(&out)?);
            }

            let worker_run_id = Uuid::new_v4().to_string();
            last_sub_run_id = worker_run_id.clone();

            let worker_brief = match (&criteria, &rework_feedback) {
                (Some(crit), Some(fb)) => format!(
                    "Task:\n{task}\n\nAcceptance Criteria:\n{crit}\n\nRework Feedback (attempt {rework_count}/{MAX_REWORK_ATTEMPTS}):\n{fb}\n\nAddress the feedback using your tools and cite exact reference IDs."
                ),
                (Some(crit), None) => format!(
                    "Task:\n{task}\n\nAcceptance Criteria:\n{crit}\n\nUse your tools to produce verifiable stored evidence before concluding."
                ),
                (None, Some(fb)) => format!(
                    "Task:\n{task}\n\nRework Feedback (attempt {rework_count}/{MAX_REWORK_ATTEMPTS}):\n{fb}"
                ),
                (None, None) => task.clone(),
            };

            let worker_spec = SubRunSpec {
                run_id: worker_run_id.clone(),
                parent_run_id: req.parent_run_id.clone(),
                conversation_id: req.conversation_id.clone(),
                role: role_cfg.name.to_string(),
                role_prompt: role_cfg.prompt.to_string(),
                task_brief: worker_brief,
                model_id: req.model_id.clone(),
                enable_thinking: req.enable_thinking,
                enable_browser: req.enable_browser,
                allowed_tools: role_cfg
                    .allowed_tools
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                max_steps,
                max_duration,
                cancel_rx: req.cancel_rx.clone(),
            };

            let worker_outcome: SubRunOutcome = self
                .sub_runner
                .execute_sub_run(worker_spec, Arc::clone(&sink))
                .await?;
            last_conclusion = worker_outcome.content.trim().to_string();
            let verified_refs = collect_verified_evidence(
                self.sub_runner.store.as_ref(),
                &worker_outcome.produced_refs,
                &last_conclusion,
            );
            for r in verified_refs {
                if !last_evidence.contains(&r) {
                    last_evidence.push(r);
                }
            }

            if worker_outcome.cancelled {
                let out = DelegateOutput {
                    status: DelegateStatus::Cancelled,
                    role: role_cfg.name.to_string(),
                    conclusion: last_conclusion,
                    evidence: last_evidence,
                    rework_count,
                    verifier_feedback: last_verifier_feedback,
                    sub_run_id: last_sub_run_id,
                };
                return Ok(serde_json::to_string(&out)?);
            }

            // Hard code rule (Section 6.3): NO verifiable stored evidence => NEVER Completed!
            let has_evidence = !last_evidence.is_empty();

            if let Some(ref crit) = criteria {
                let verifier_cfg = resolve_role_config("verifier")?;
                let (v_steps, v_dur) = clamp_sub_run_limits(
                    verifier_cfg.default_max_steps,
                    verifier_cfg.default_max_duration_secs,
                    None,
                    None,
                    req.parent_remaining_steps,
                    req.parent_remaining_duration,
                );
                let verifier_run_id = Uuid::new_v4().to_string();
                let verifier_brief = format!(
                    "Evaluate whether the worker output satisfies the acceptance criteria.\n\n\
Task:\n{task}\n\n\
Acceptance Criteria:\n{crit}\n\n\
Worker Role: {}\n\
Worker Conclusion:\n{last_conclusion}\n\n\
Verified Stored Evidence Refs: {}\n\n\
Respond ONLY with JSON: {{\"passed\": true|false, \"feedback\": \"...\"}}",
                    role_cfg.name,
                    if last_evidence.is_empty() {
                        "(NONE — no stored evidence references exist)".to_string()
                    } else {
                        last_evidence.join(", ")
                    }
                );
                let verifier_spec = SubRunSpec {
                    run_id: verifier_run_id,
                    parent_run_id: req.parent_run_id.clone(),
                    conversation_id: req.conversation_id.clone(),
                    role: "verifier".to_string(),
                    role_prompt: verifier_cfg.prompt.to_string(),
                    task_brief: verifier_brief,
                    model_id: req.model_id.clone(),
                    enable_thinking: false,
                    enable_browser: false,
                    allowed_tools: verifier_cfg
                        .allowed_tools
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                    max_steps: v_steps,
                    max_duration: v_dur,
                    cancel_rx: req.cancel_rx.clone(),
                };
                let v_outcome = self
                    .sub_runner
                    .execute_sub_run(verifier_spec, Arc::clone(&sink))
                    .await?;
                if v_outcome.cancelled {
                    let out = DelegateOutput {
                        status: DelegateStatus::Cancelled,
                        role: role_cfg.name.to_string(),
                        conclusion: last_conclusion,
                        evidence: last_evidence,
                        rework_count,
                        verifier_feedback: last_verifier_feedback,
                        sub_run_id: last_sub_run_id,
                    };
                    return Ok(serde_json::to_string(&out)?);
                }

                let verdict = parse_verifier_verdict(&v_outcome.content);
                last_verifier_feedback = Some(verdict.feedback.clone());
                parent_trace.record(
                    HarnessPhase::ExecutingTool,
                    0,
                    rework_count,
                    0,
                    "delegate_verified",
                    None,
                    format!(
                        "role={} passed={} has_evidence={} rework={rework_count}",
                        role_cfg.name, verdict.passed, has_evidence
                    ),
                );

                if verdict.passed && has_evidence {
                    let out = DelegateOutput {
                        status: DelegateStatus::Completed,
                        role: role_cfg.name.to_string(),
                        conclusion: last_conclusion,
                        evidence: last_evidence,
                        rework_count,
                        verifier_feedback: last_verifier_feedback,
                        sub_run_id: last_sub_run_id,
                    };
                    return Ok(serde_json::to_string(&out)?);
                }

                if rework_count < MAX_REWORK_ATTEMPTS {
                    rework_count += 1;
                    let missing_note = if has_evidence {
                        verdict.feedback
                    } else {
                        format!(
                            "{} (Missing verifiable stored evidence refs; execute tools to produce stored output.)",
                            verdict.feedback
                        )
                    };
                    rework_feedback = Some(missing_note.clone());
                    parent_trace.record(
                        HarnessPhase::ExecutingTool,
                        0,
                        rework_count,
                        0,
                        "delegate_rework",
                        None,
                        format!("role={} rework={rework_count} feedback={missing_note}", role_cfg.name),
                    );
                    continue;
                }

                // Exhausted max 1 rework -> Incomplete (never infinite loop)
                let out = DelegateOutput {
                    status: DelegateStatus::Incomplete,
                    role: role_cfg.name.to_string(),
                    conclusion: last_conclusion,
                    evidence: last_evidence,
                    rework_count,
                    verifier_feedback: last_verifier_feedback,
                    sub_run_id: last_sub_run_id,
                };
                return Ok(serde_json::to_string(&out)?);
            } else {
                // No acceptance_criteria supplied: still enforce hard evidence rule!
                let status = if has_evidence {
                    DelegateStatus::Completed
                } else {
                    last_verifier_feedback = Some(
                        "No verifiable stored evidence references were produced; marked incomplete by code guardrail."
                            .to_string(),
                    );
                    DelegateStatus::Incomplete
                };
                let out = DelegateOutput {
                    status,
                    role: role_cfg.name.to_string(),
                    conclusion: last_conclusion,
                    evidence: last_evidence,
                    rework_count,
                    verifier_feedback: last_verifier_feedback,
                    sub_run_id: last_sub_run_id,
                };
                return Ok(serde_json::to_string(&out)?);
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

/// Wires the Layer 3 `DefaultDelegateExecutor` into a `HarnessRunner` without creating any
/// `Arc` reference cycle (the inner sub-runner has `delegate_executor: None`).
pub fn wire_orchestrator(runner: HarnessRunner) -> HarnessRunner {
    let executor = Arc::new(DefaultDelegateExecutor::new(runner.clone()));
    runner.with_delegate_executor(executor)
}
