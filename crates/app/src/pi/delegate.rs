//! 职责：基于 `PiRuntime` 的短生命周期隔离 `pi` 会话执行 `delegate` 子代理任务、直接角色委派及独立只读 `verifier` 验收回合。
//! 边界与依赖：位于 `crates/app/src/pi`，仅依赖 `PiRuntime`、`kernel` 与 `store::SqliteStore`。
//! 核心不变量/约束：子代理永远禁止递归 `delegate`；`max_tool_steps` 硬上限在桥接层机械阻断；只读角色强制 `Plan` 模式与只读工具集。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use kernel::pi::{PiBuiltinTool, PiProxyEvent};
use kernel::{
    AppResult, EventSink, GlobalConfig, ModelStreamRequest, PermissionMode, RunPhase,
    RunTraceEvent, TokenUsage,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::bridge::{bridged_tool_names, DelegateCallSpec};
use super::projector::encode_prompt_and_attachments;
use super::runtime::{EphemeralTurnSpec, PiRuntime, PreparedRootTurn, RootTerminalKind};
use super::sequencer::PiRunSequencer;
use super::side_chat::wrap_untrusted_block;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct WorkerStructuredConclusion {
    pub(crate) status: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) conclusion: Option<String>,
    #[serde(default)]
    pub(crate) evidence: Vec<Value>,
    #[serde(default)]
    pub(crate) unverified: Vec<String>,
    #[serde(default)]
    pub(crate) blockers: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VerifierVerdictJson {
    passed: Option<bool>,
    status: Option<String>,
    rework: Option<String>,
    summary: Option<String>,
}

pub(crate) fn parse_structured_conclusion(raw: &str) -> (Option<String>, String) {
    let (status, summary, _) = parse_structured_conclusion_with_evidence(raw);
    (status, summary)
}

pub(crate) fn parse_structured_conclusion_with_evidence(
    raw: &str,
) -> (Option<String>, String, Vec<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, String::new(), Vec::new());
    }
    let candidate = strip_code_fence(trimmed);
    if let Ok(parsed) = serde_json::from_str::<WorkerStructuredConclusion>(candidate) {
        if parsed.status.is_some() || parsed.summary.is_some() || parsed.conclusion.is_some() {
            let mut parts: Vec<String> = Vec::new();
            if let Some(s) = parsed
                .summary
                .or(parsed.conclusion)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
            {
                parts.push(s);
            }
            if !parsed.unverified.is_empty() {
                parts.push(format!("Unverified: {}", parsed.unverified.join(", ")));
            }
            if !parsed.blockers.is_empty() {
                parts.push(format!("Blockers: {}", parsed.blockers.join(", ")));
            }
            let evidence_ids: Vec<String> = parsed
                .evidence
                .iter()
                .filter_map(|v| {
                    v.as_str()
                        .or_else(|| v.get("refId").and_then(Value::as_str))
                        .or_else(|| v.get("id").and_then(Value::as_str))
                        .map(str::to_string)
                })
                .filter(|s| !s.trim().is_empty())
                .collect();
            return (
                parsed.status.map(|s| s.trim().to_ascii_lowercase()),
                parts.join("\n"),
                evidence_ids,
            );
        }
    }
    (None, trimmed.to_string(), Vec::new())
}

fn strip_code_fence(trimmed: &str) -> &str {
    trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|s| s.trim().trim_end_matches("```").trim())
        .unwrap_or(trimmed)
}

fn is_read_only_role(role: &str) -> bool {
    matches!(
        role.trim().to_ascii_lowercase().as_str(),
        "researcher" | "verifier" | "research_scientist"
    )
}

pub(crate) fn default_acceptance_criteria_for_role(role: &str) -> Option<&'static str> {
    match role.trim().to_ascii_lowercase().as_str() {
        "researcher" | "research_scientist" => Some(
            "Deliver a concise, evidence-grounded summary answering every part of the task with concrete file or output citations.",
        ),
        "software_engineer" | "builder" => Some(
            "Complete the requested implementation cleanly, verify compilation/tests where applicable, and report concrete evidence.",
        ),
        "operator" | "operations_specialist" => Some(
            "Inspect or execute the requested operational check safely and report exact command evidence.",
        ),
        "general" => Some(
            "Return structured JSON with summary and verifiable evidence matching the task.",
        ),
        _ => None,
    }
}

pub(crate) fn build_exclude_tools(read_only: bool) -> Vec<String> {
    let names = bridged_tool_names();
    let mut excluded = vec![names.delegate.to_string()];
    if read_only {
        excluded.extend([
            PiBuiltinTool::Write.as_str().to_string(),
            PiBuiltinTool::Edit.as_str().to_string(),
            PiBuiltinTool::Bash.as_str().to_string(),
            names.remember.to_string(),
            names.computer_act.to_string(),
        ]);
    }
    excluded
}

struct SubRunTraceGuard {
    runtime: PiRuntime,
    run_id: String,
    parent_run_id: String,
    conversation_id: String,
    model_id: String,
    role: String,
    armed: bool,
}

impl SubRunTraceGuard {
    fn start(
        runtime: &PiRuntime,
        run_id: &str,
        parent_run_id: &str,
        conversation_id: &str,
        model_id: &str,
        role: &str,
    ) -> Self {
        let _saved = runtime.store().upsert_run_state(
            run_id,
            Some(parent_run_id),
            conversation_id,
            "",
            model_id,
            RunPhase::ExecutingTool,
        );
        record_sub_trace_with_phase(
            runtime,
            run_id,
            Some(parent_run_id),
            conversation_id,
            Some(role),
            "executing_tool",
            "sub_run_start",
            &format!("parent={parent_run_id} role={role}"),
        );
        Self {
            runtime: runtime.clone(),
            run_id: run_id.to_string(),
            parent_run_id: parent_run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            model_id: model_id.to_string(),
            role: role.to_string(),
            armed: true,
        }
    }

    fn finish(&mut self, phase: RunPhase, phase_str: &str, event: &str, summary: &str) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let _saved = self.runtime.store().upsert_run_state(
            &self.run_id,
            Some(&self.parent_run_id),
            &self.conversation_id,
            "",
            &self.model_id,
            phase,
        );
        record_sub_trace_with_phase(
            &self.runtime,
            &self.run_id,
            Some(&self.parent_run_id),
            &self.conversation_id,
            Some(&self.role),
            phase_str,
            event,
            summary,
        );
    }
}

impl Drop for SubRunTraceGuard {
    fn drop(&mut self) {
        self.finish(
            RunPhase::Cancelled,
            "cancelled",
            "sub_run_cancelled",
            "sub-run aborted on parent cancellation",
        );
    }
}

fn cancelled_delegate_json(
    role: &str,
    content: &str,
    child_run_id: &str,
    rework_attempts: u32,
) -> Value {
    json!({
        "status": "cancelled",
        "role": role,
        "summary": content,
        "conclusion": content,
        "evidence": [],
        "childRunId": child_run_id,
        "reworkAttempts": rework_attempts,
        "verified": false,
    })
}

pub(crate) async fn execute_delegated_sub_run(
    runtime: &PiRuntime,
    spec: DelegateCallSpec,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> AppResult<Value> {
    let sub_run_id = format!("sub-{}", Uuid::new_v4());
    let read_only = is_read_only_role(&spec.role);
    let effective_mode = if read_only {
        PermissionMode::Plan
    } else {
        spec.parent_mode
    };
    let timeout = Duration::from_secs(spec.max_duration_secs.unwrap_or(180).clamp(5, 600));
    let effective_criteria = spec
        .acceptance_criteria
        .clone()
        .or_else(|| default_acceptance_criteria_for_role(&spec.role).map(str::to_string));

    let mut sub_guard = SubRunTraceGuard::start(
        runtime,
        &sub_run_id,
        &spec.parent_run_id,
        &spec.conversation_id,
        &spec.model_id,
        &spec.role,
    );

    let step_note = spec.max_tool_steps.map_or_else(String::new, |s| {
        format!(" Stay within at most {s} tool calls.")
    });
    let system_note = format!(
        "You are a delegated '{}' sub-agent working on a bounded task.{step_note} Do not attempt further delegation.",
        spec.role
    );
    let base_prompt = match effective_criteria.as_deref() {
        Some(criteria) => format!("Task:\n{}\n\nAcceptance Criteria:\n{}", spec.task, criteria),
        None => spec.task.clone(),
    };

    let mut current_prompt = base_prompt.clone();
    let mut final_status = "completed".to_string();
    let mut conclusion = String::new();
    let mut evidence_ids: Vec<String> = Vec::new();
    let mut bash_exit_codes: Vec<i32> = Vec::new();
    let mut verified = false;
    let mut verifier_summary: Option<String> = None;
    let mut rework_attempts: u32 = 0;

    for rework in 0..=1_u32 {
        rework_attempts = rework;
        let worker_spec = EphemeralTurnSpec {
            run_id: if rework == 0 {
                sub_run_id.clone()
            } else {
                format!("{sub_run_id}-rework-{rework}")
            },
            conversation_id: spec.conversation_id.clone(),
            model_id: spec.model_id.clone(),
            prompt: current_prompt.clone(),
            append_system_prompts: vec![system_note.clone()],
            workspace_cwd: spec.workspace_cwd.clone(),
            workspace_root: spec.workspace_root.clone(),
            mode_override: Some(effective_mode),
            exclude_tools: build_exclude_tools(read_only),
            max_tool_steps: spec.max_tool_steps,
            timeout,
            cancel_rx: cancel_rx.clone(),
        };

        let worker_out = match runtime
            .run_ephemeral_turn(worker_spec, Arc::clone(&sink))
            .await
        {
            Ok(out) => out,
            Err(_err) if *cancel_rx.borrow() => {
                sub_guard.finish(
                    RunPhase::Cancelled,
                    "cancelled",
                    "sub_run_cancelled",
                    "cancelled",
                );
                return Ok(cancelled_delegate_json(
                    &spec.role,
                    "",
                    &sub_run_id,
                    rework_attempts,
                ));
            }
            Err(err) => {
                sub_guard.finish(
                    RunPhase::Failed,
                    "failed",
                    "sub_run_failed",
                    &err.to_string(),
                );
                return Err(err);
            }
        };
        if worker_out.cancelled || *cancel_rx.borrow() {
            sub_guard.finish(
                RunPhase::Cancelled,
                "cancelled",
                "sub_run_cancelled",
                "cancelled",
            );
            return Ok(cancelled_delegate_json(
                &spec.role,
                &worker_out.content,
                &sub_run_id,
                rework_attempts,
            ));
        }

        bash_exit_codes = worker_out.bash_exit_codes;
        let (reported_status, parsed_conc, parsed_ev) =
            parse_structured_conclusion_with_evidence(&worker_out.content);
        final_status = reported_status.unwrap_or_else(|| "completed".to_string());
        conclusion = parsed_conc;
        evidence_ids = parsed_ev;

        if final_status != "completed" {
            break;
        }
        let Some(ref criteria) = effective_criteria else {
            break;
        };

        let evidence_str = if evidence_ids.is_empty() {
            "(NONE — no stored evidence references exist)".to_string()
        } else {
            evidence_ids.join(", ")
        };
        let verifier_prompt = format!(
            "Evaluate whether the worker output satisfies the acceptance criteria.\n\n\
             Task:\n{}\n\n\
             Acceptance Criteria:\n{criteria}\n\n\
             Worker Role: {}\n\
             Worker Conclusion:\n{conclusion}\n\n\
             Verified Stored Evidence Refs: {evidence_str}\n\n\
             Reply with ONLY one JSON object matching: {{\"passed\": true|false, \"criteria\": [{{\"text\": \"...\", \"result\": \"met\"|\"not_met\"|\"unknown\", \"checked\": \"ref_... or what you inspected\"}}], \"rework\": \"...\"}}",
            spec.task, spec.role
        );
        let ver_run_id = format!("ver-{}", Uuid::new_v4());
        let mut ver_guard = SubRunTraceGuard::start(
            runtime,
            &ver_run_id,
            &spec.parent_run_id,
            &spec.conversation_id,
            &spec.model_id,
            "verifier",
        );
        let ver_spec = EphemeralTurnSpec {
            run_id: ver_run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            model_id: spec.model_id.clone(),
            prompt: verifier_prompt,
            append_system_prompts: vec![
                "You are an independent read-only verifier sub-agent.".to_string()
            ],
            workspace_cwd: spec.workspace_cwd.clone(),
            workspace_root: spec.workspace_root.clone(),
            mode_override: Some(PermissionMode::Plan),
            exclude_tools: build_exclude_tools(true),
            max_tool_steps: Some(12),
            timeout: Duration::from_secs(90).min(timeout),
            cancel_rx: cancel_rx.clone(),
        };
        let ver_out = match runtime
            .run_ephemeral_turn(ver_spec, Arc::clone(&sink))
            .await
        {
            Ok(out) => out,
            Err(_) if *cancel_rx.borrow() => {
                ver_guard.finish(
                    RunPhase::Cancelled,
                    "cancelled",
                    "sub_run_cancelled",
                    "cancelled",
                );
                sub_guard.finish(
                    RunPhase::Cancelled,
                    "cancelled",
                    "sub_run_cancelled",
                    "cancelled",
                );
                return Ok(cancelled_delegate_json(
                    &spec.role,
                    "",
                    &sub_run_id,
                    rework_attempts,
                ));
            }
            Err(err) => {
                ver_guard.finish(
                    RunPhase::Failed,
                    "failed",
                    "sub_run_failed",
                    &err.to_string(),
                );
                break;
            }
        };
        if ver_out.cancelled || *cancel_rx.borrow() {
            ver_guard.finish(
                RunPhase::Cancelled,
                "cancelled",
                "sub_run_cancelled",
                "cancelled",
            );
            sub_guard.finish(
                RunPhase::Cancelled,
                "cancelled",
                "sub_run_cancelled",
                "cancelled",
            );
            return Ok(cancelled_delegate_json(
                &spec.role,
                "",
                &sub_run_id,
                rework_attempts,
            ));
        }

        let candidate = strip_code_fence(ver_out.content.trim());
        if let Ok(verdict) = serde_json::from_str::<VerifierVerdictJson>(candidate) {
            if let Some(passed) = verdict.passed {
                verified = passed;
                verifier_summary = verdict.rework.or(verdict.summary);
            } else if let Some(st) = verdict.status {
                let st_low = st.trim().to_ascii_lowercase();
                verified = st_low != "failed" && st_low != "incomplete";
                verifier_summary = verdict.summary.or(verdict.rework);
            }
        } else {
            verified = false;
            verifier_summary = Some(ver_out.content.trim().to_string());
        }

        if !verified && rework == 0 {
            let feedback = verifier_summary
                .clone()
                .unwrap_or_else(|| "Acceptance criteria were not met.".to_string());
            record_sub_trace(
                runtime,
                &ver_run_id,
                Some(&spec.parent_run_id),
                &spec.conversation_id,
                Some("verifier"),
                "verifier_rejected",
                &feedback,
            );
            ver_guard.finish(RunPhase::Completed, "completed", "sub_run_end", "rejected");
            record_sub_trace(
                runtime,
                &spec.parent_run_id,
                None,
                &spec.conversation_id,
                Some(&spec.role),
                "delegate_rework",
                &format!("role={} rework=1 feedback={feedback}", spec.role),
            );
            current_prompt = format!("{base_prompt}\n\nVerifier Rework Feedback:\n{feedback}");
            continue;
        }

        ver_guard.finish(
            RunPhase::Completed,
            "completed",
            "sub_run_end",
            &format!("passed={verified}"),
        );
        if !verified {
            final_status = "incomplete".to_string();
        }
        let has_ev = !evidence_ids.is_empty() || !conclusion.trim().is_empty();
        record_sub_trace(
            runtime,
            &spec.parent_run_id,
            None,
            &spec.conversation_id,
            Some(&spec.role),
            "delegate_verified",
            &format!(
                "role={} passed={verified} has_evidence={has_ev} rework={rework}",
                spec.role
            ),
        );
        break;
    }

    sub_guard.finish(
        RunPhase::Completed,
        "completed",
        "sub_run_end",
        &format!("status={final_status} verified={verified}"),
    );

    Ok(json!({
        "status": final_status,
        "role": spec.role,
        "summary": conclusion,
        "conclusion": conclusion,
        "evidence": evidence_ids,
        "childRunId": sub_run_id,
        "reworkAttempts": rework_attempts,
        "verified": verified,
        "verificationFeedback": verifier_summary,
        "verifierSummary": verifier_summary,
        "bashExitCodes": bash_exit_codes,
    }))
}

#[allow(clippy::too_many_arguments)]
fn record_sub_trace_with_phase(
    runtime: &PiRuntime,
    run_id: &str,
    parent_run_id: Option<&str>,
    conversation_id: &str,
    role: Option<&str>,
    phase: &str,
    event: &str,
    summary: &str,
) {
    let trace = RunTraceEvent {
        run_id: run_id.to_string(),
        parent_run_id: parent_run_id.map(str::to_string),
        conversation_id: conversation_id.to_string(),
        seq: 0,
        ts: Utc::now().to_rfc3339(),
        phase: phase.to_string(),
        turn: 1,
        attempt: 1,
        step: 0,
        role: role.map(str::to_string),
        event: event.to_string(),
        error_code: None,
        summary: summary.to_string(),
    };
    if let Err(err) = runtime.store().append_run_trace(&trace) {
        tracing::warn!(code = "TRC-002", run_id, error = %err, "Failed recording delegated sub-run trace");
    }
}

fn record_sub_trace(
    runtime: &PiRuntime,
    run_id: &str,
    parent_run_id: Option<&str>,
    conversation_id: &str,
    role: Option<&str>,
    event: &str,
    summary: &str,
) {
    record_sub_trace_with_phase(
        runtime,
        run_id,
        parent_run_id,
        conversation_id,
        role,
        "executing_tool",
        event,
        summary,
    );
}

impl PiRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_direct_delegations_turn(
        &self,
        turn: &mut PreparedRootTurn,
        cfg: &GlobalConfig,
        conv: &kernel::Conversation,
        bound_ws: Option<PathBuf>,
        sequencer: &PiRunSequencer,
        has_confirmed_steers: &mut bool,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RootTerminalKind> {
        sequencer.emit_phase(
            RunPhase::ExecutingTool,
            Some(format!(
                "Delegating directly to {} role(s)...",
                turn.direct_delegations.len()
            )),
        );
        let sem = Arc::new(Semaphore::new(3));
        let mut set: JoinSet<(usize, Value)> = JoinSet::new();
        let cwd = bound_ws
            .clone()
            .unwrap_or_else(|| self.paths().scratch_workspace_dir.clone());

        for (idx, item) in turn.direct_delegations.clone().into_iter().enumerate() {
            let sem_c = Arc::clone(&sem);
            let rt_c = self.clone();
            let sink_c = Arc::clone(&sink);
            let cancel_c = turn.cancel_rx.clone();
            let spec = DelegateCallSpec {
                parent_run_id: turn.run_id.clone(),
                conversation_id: turn.conversation_id.clone(),
                model_id: turn.model_id.clone(),
                parent_mode: conv.permission_mode,
                workspace_cwd: cwd.clone(),
                workspace_root: bound_ws.clone(),
                role: item.role_id.clone(),
                task: item.task,
                acceptance_criteria: default_acceptance_criteria_for_role(&item.role_id)
                    .map(str::to_string),
                max_tool_steps: Some(24),
                max_duration_secs: Some(180),
            };
            set.spawn(async move {
                let _permit = sem_c.acquire_owned().await;
                let res = match execute_delegated_sub_run(&rt_c, spec, sink_c, cancel_c).await {
                    Ok(val) => val,
                    Err(err) => json!({
                        "status": "failed",
                        "role": item.role_id,
                        "summary": err.to_string(),
                        "conclusion": err.to_string(),
                        "evidence": [],
                        "verified": false,
                    }),
                };
                (idx, res)
            });
        }

        let mut results: Vec<(usize, Value)> = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok(pair) = joined {
                results.push(pair);
            }
        }
        results.sort_by_key(|(idx, _)| *idx);

        if *turn.cancel_rx.borrow() {
            return self.finalize_cancelled_without_pi(turn, sequencer, *has_confirmed_steers);
        }

        let mut synthesis_cards = Vec::with_capacity(results.len());
        for (_, val) in &results {
            if let Ok(pretty) = serde_json::to_string_pretty(val) {
                sequencer.emit_delta(&format!("```json\n{pretty}\n```\n\n"));
                synthesis_cards.push(pretty);
            }
        }

        let synth_system = "You are noexp. Synthesize the completed delegated role cards below into one concise, well-structured final reply for the user. Preserve failure/incomplete statuses honestly and cite any verified evidence IDs. Do not call tools or invent unverified facts.";
        let untrusted_cards = wrap_untrusted_block(
            "untrusted_tool_output",
            r#"tool="direct_delegations""#,
            &synthesis_cards.join("\n---\n"),
        );
        let synth_user = format!(
            "Synthesize these {} delegated sub-run results into a concise final answer:\n\n{}",
            synthesis_cards.len(),
            untrusted_cards
        );
        let mut input = vec![json!({
            "role": "user",
            "content": [{ "type": "input_text", "text": synth_user }]
        })];
        let mut synth_confirm_ids = Vec::new();
        while let Ok(steered) = turn.steer_rx.try_recv() {
            if let Some(ref qid) = steered.queued_message_id {
                if let Ok(Some(claimed)) = self.store().claim_queued_message(
                    &turn.conversation_id,
                    &turn.run_id,
                    Some(qid),
                ) {
                    synth_confirm_ids.push(claimed.id);
                }
            }
            if let Some(ack) = steered.ack_tx {
                let _sent = ack.send(());
            }
            let (formatted, _) =
                encode_prompt_and_attachments(&steered.content, &steered.attachments);
            input.push(json!({
                "role": "user",
                "content": [{ "type": "input_text", "text": formatted }]
            }));
        }

        sequencer.emit_phase(RunPhase::Streaming, None);
        let mut cancel_rx = turn.cancel_rx.clone();
        let req = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: cfg,
            model: &turn.model_id,
            instructions: synth_system,
            input: input.as_slice().into(),
            tools: &[],
            reasoning_effort: turn.reasoning_effort,
            on_accepted: None,
            on_notice: None,
            prompt_cache_key: None,
        };
        let on_delta = |r: &str, t: &str| {
            sequencer.emit_reasoning(r);
            sequencer.emit_delta(t);
        };
        let out = self
            .model_client()
            .stream_turn(req, &mut cancel_rx, &on_delta)
            .await
            .map_err(|f| f.error)?;
        if out.cancelled || *turn.cancel_rx.borrow() {
            return self.finalize_cancelled_without_pi(turn, sequencer, *has_confirmed_steers);
        }
        if !synth_confirm_ids.is_empty() {
            let changed = self.store().confirm_run_inputs(
                &turn.run_id,
                &turn.assistant_message_id,
                &synth_confirm_ids,
            )?;
            *has_confirmed_steers = true;
            if changed {
                self.emit_queue_snapshot(&turn.conversation_id, sink.as_ref());
            }
        }
        sequencer.handle_proxy_event(PiProxyEvent::Usage(out.reported_usage));

        let _rewrote =
            self.commit_root_projection(turn, sequencer, *has_confirmed_steers, false)?;
        let _state_saved = self.store().upsert_run_state(
            &turn.run_id,
            None,
            &turn.conversation_id,
            &turn.assistant_message_id,
            &turn.model_id,
            RunPhase::Completed,
        );
        let usage: Option<TokenUsage> = sequencer.aggregated_token_usage();
        let budget = self.store().get_token_budget(&turn.conversation_id)?;
        sequencer.finish_completed(usage, budget, sequencer.reasoning_duration_ms());
        Ok(RootTerminalKind::Completed)
    }
}
