//! 职责：基于 `PiRuntime` 的短生命周期隔离 `pi` 会话执行 `delegate` 子代理任务、直接角色委派及独立只读 `verifier` 验收回合。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `PiRuntime`、`super::runner`、`kernel` 与 `store::SqliteStore`。
//! 核心不变量/约束：子代理永远禁止递归 `delegate`；`max_tool_steps` 硬上限在桥接层机械阻断；只读角色强制 `Plan` 模式与只读工具集；隔离 worktree 仅在 `completed` 时合入且异常/取消由 RAII 回收。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use core::tools::delegate::BuiltInRole;
use kernel::pi::{PiBuiltinTool, PiProxyEvent};
use kernel::{
    AppResult, EventSink, GlobalConfig, PermissionMode, RunPhase, RunTraceEvent,
    WorktreeMergeOutcome,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use super::bridge::{bridged_tool_names, DelegateCallSpec};
use super::projector::encode_prompt_and_attachments;
use super::runner::{run_bounded_indexed, stream_aux_turn};
use super::runtime::{EphemeralTurnSpec, PiRuntime, PreparedRootTurn, RootTerminalKind};
use super::sequencer::PiRunSequencer;
use super::side_chat::wrap_untrusted_block;
use super::turn_sub::EphemeralTurnOutcome;

#[derive(Debug, Default, Deserialize)]
struct WorkerStructuredConclusion {
    status: Option<String>,
    summary: Option<String>,
    conclusion: Option<String>,
    #[serde(default)]
    evidence: Vec<Value>,
    #[serde(default)]
    unverified: Vec<String>,
    #[serde(default)]
    blockers: Vec<String>,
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

fn parse_structured_conclusion_with_evidence(raw: &str) -> (Option<String>, String, Vec<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, String::new(), Vec::new());
    }
    if let Ok(p) = serde_json::from_str::<WorkerStructuredConclusion>(strip_code_fence(trimmed)) {
        if p.status.is_some() || p.summary.is_some() || p.conclusion.is_some() {
            let mut parts = Vec::new();
            if let Some(s) = p
                .summary
                .or(p.conclusion)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
            {
                parts.push(s);
            }
            if !p.unverified.is_empty() {
                parts.push(format!("Unverified: {}", p.unverified.join(", ")));
            }
            if !p.blockers.is_empty() {
                parts.push(format!("Blockers: {}", p.blockers.join(", ")));
            }
            let ev_ids = p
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
                p.status.map(|s| s.trim().to_ascii_lowercase()),
                parts.join("\n"),
                ev_ids,
            );
        }
    }
    (None, trimmed.to_string(), Vec::new())
}

fn strip_code_fence(trimmed: &str) -> &str {
    trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map_or(trimmed, |s| s.trim().trim_end_matches("```").trim())
}

fn is_read_only_role(role: &str) -> bool {
    matches!(
        role.trim().to_ascii_lowercase().as_str(),
        "researcher" | "verifier" | "research_scientist"
    )
}

fn default_acceptance_criteria_for_role(role: &str) -> Option<&'static str> {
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
        "general" => Some("Return structured JSON with summary and verifiable evidence matching the task."),
        _ => None,
    }
}

pub(crate) fn build_exclude_tools(read_only: bool) -> Vec<String> {
    let n = bridged_tool_names();
    let mut out = vec![n.delegate.to_string()];
    if read_only {
        out.extend(
            [
                PiBuiltinTool::Write.as_str(),
                PiBuiltinTool::Edit.as_str(),
                PiBuiltinTool::Bash.as_str(),
                n.remember,
                n.computer_act,
            ]
            .into_iter()
            .map(str::to_string),
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_sub_trace(
    runtime: &PiRuntime,
    run_id: &str,
    parent_run_id: Option<&str>,
    conversation_id: &str,
    role: &str,
    phase: &str,
    event: &str,
    error_code: Option<&str>,
    summary: &str,
) {
    if let Err(err) = runtime.store().append_run_trace(&RunTraceEvent {
        run_id: run_id.to_string(),
        parent_run_id: parent_run_id.map(str::to_string),
        conversation_id: conversation_id.to_string(),
        seq: 0,
        ts: Utc::now().to_rfc3339(),
        phase: phase.to_string(),
        turn: 1,
        attempt: 1,
        step: 0,
        role: Some(role.to_string()),
        event: event.to_string(),
        error_code: error_code.map(str::to_string),
        summary: summary.to_string(),
    }) {
        tracing::warn!(code = "TRC-002", run_id, error = %err, "Failed recording delegated sub-run trace");
    }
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
    fn start(runtime: &PiRuntime, run_id: &str, spec: &DelegateCallSpec, role: &str) -> Self {
        let g = Self {
            runtime: runtime.clone(),
            run_id: run_id.to_string(),
            parent_run_id: spec.parent_run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            model_id: spec.model_id.clone(),
            role: role.to_string(),
            armed: true,
        };
        g.save_state(RunPhase::ExecutingTool);
        g.record(
            "executing_tool",
            "sub_run_start",
            None,
            &format!("parent={} role={role}", spec.parent_run_id),
        );
        g
    }

    fn save_state(&self, phase: RunPhase) {
        let _saved = self.runtime.store().upsert_run_state(
            &self.run_id,
            Some(&self.parent_run_id),
            &self.conversation_id,
            "",
            &self.model_id,
            phase,
        );
    }

    fn record(&self, phase: &str, event: &str, code: Option<&str>, summary: &str) {
        emit_sub_trace(
            &self.runtime,
            &self.run_id,
            Some(&self.parent_run_id),
            &self.conversation_id,
            &self.role,
            phase,
            event,
            code,
            summary,
        );
    }

    fn finish(&mut self, phase: RunPhase, phase_str: &str, event: &str, summary: &str) {
        if std::mem::replace(&mut self.armed, false) {
            self.save_state(phase);
            self.record(phase_str, event, None, summary);
        }
    }

    fn cancel(&mut self) {
        self.finish(
            RunPhase::Cancelled,
            "cancelled",
            "sub_run_cancelled",
            "cancelled",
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

fn cancelled_delegate_json(role: &str, content: &str, child_run_id: &str, rework: u32) -> Value {
    json!({
        "status": "cancelled", "role": role, "summary": content, "conclusion": content,
        "evidence": [], "childRunId": child_run_id, "reworkAttempts": rework, "verified": false,
    })
}

enum GuardedSubTurn {
    Completed(EphemeralTurnOutcome),
    Cancelled(String),
}

async fn run_guarded_ephemeral(
    runtime: &PiRuntime,
    sink: &Arc<dyn EventSink>,
    cancel_rx: &watch::Receiver<bool>,
    guard: &mut SubRunTraceGuard,
    spec: EphemeralTurnSpec,
) -> AppResult<GuardedSubTurn> {
    match runtime.run_ephemeral_turn(spec, Arc::clone(sink)).await {
        Ok(out) if !out.cancelled && !*cancel_rx.borrow() => Ok(GuardedSubTurn::Completed(out)),
        Ok(out) => {
            guard.cancel();
            Ok(GuardedSubTurn::Cancelled(out.content))
        }
        Err(_) if *cancel_rx.borrow() => {
            guard.cancel();
            Ok(GuardedSubTurn::Cancelled(String::new()))
        }
        Err(err) => {
            guard.finish(
                RunPhase::Failed,
                "failed",
                "sub_run_failed",
                &err.to_string(),
            );
            Err(err)
        }
    }
}

struct SubRunWorktreeGuard {
    runtime: PiRuntime,
    repo_root: String,
    wt_path: String,
    branch_name: String,
    base_sha: String,
    armed: bool,
}

impl Drop for SubRunWorktreeGuard {
    fn drop(&mut self) {
        if !std::mem::replace(&mut self.armed, false) {
            return;
        }
        let (rt, repo, path, br) = (
            self.runtime.clone(),
            self.repo_root.clone(),
            self.wt_path.clone(),
            self.branch_name.clone(),
        );
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Some(host) = rt.workspace_host() {
                    let _guard = rt.lock_repo(&repo).await;
                    let _rm = host.remove_worktree(&repo, &path, Some(&br)).await;
                }
            });
        }
    }
}

async fn allocate_subrun_worktree(
    runtime: &PiRuntime,
    conversation_id: &str,
    sub_run_id: &str,
    read_only: bool,
    workspace_root: Option<&PathBuf>,
) -> AppResult<Option<SubRunWorktreeGuard>> {
    if read_only {
        return Ok(None);
    }
    let (Some(host), Some(ws_root)) = (runtime.workspace_host(), workspace_root) else {
        return Ok(None);
    };
    let repo_root = ws_root.to_string_lossy().into_owned();
    if !host.inspect_workspace(&repo_root, None).await?.is_git_repo {
        return Ok(None);
    }
    let wt_parent = runtime
        .paths()
        .data_dir
        .join("worktrees")
        .to_string_lossy()
        .into_owned();
    let _guard = runtime.lock_repo(&repo_root).await;
    let base_cp = host
        .create_checkpoint(conversation_id, &repo_root, &format!("subrun-{sub_run_id}"))
        .await?;
    let (wt_path, branch_name) = host
        .create_worktree_in(
            &repo_root,
            &format!("noexp/subrun/{sub_run_id}"),
            Some(&wt_parent),
            Some(&base_cp.snapshot_ref),
        )
        .await?;
    Ok(Some(SubRunWorktreeGuard {
        runtime: runtime.clone(),
        repo_root,
        wt_path,
        branch_name,
        base_sha: base_cp.snapshot_ref,
        armed: true,
    }))
}

async fn finalize_subrun_worktree(
    runtime: &PiRuntime,
    mut g: SubRunWorktreeGuard,
    should_merge: bool,
) -> Option<(&'static str, String)> {
    g.armed = false;
    let host = runtime.workspace_host()?;
    let _lock = runtime.lock_repo(&g.repo_root).await;
    if should_merge && std::path::Path::new(&g.wt_path).is_dir() {
        let loc = format!(
            "(unmerged worktree preserved at {} on {})",
            g.wt_path, g.branch_name
        );
        match host
            .git_diff_range(&g.wt_path, &g.base_sha, Some(&g.branch_name))
            .await
        {
            Ok((_, changed)) if !changed.is_empty() => {
                match host
                    .merge_worktree_branch(&g.repo_root, &g.branch_name)
                    .await
                {
                    Ok(WorktreeMergeOutcome::Merged) => {}
                    Ok(WorktreeMergeOutcome::Conflict { files }) => {
                        let _rm = host
                            .remove_worktree(&g.repo_root, &g.wt_path, Some(&g.branch_name))
                            .await;
                        return Some((
                            "conflict",
                            format!(
                                "[Worktree Merge Conflict] Conflicting concurrent edits on: {}",
                                files.join(", ")
                            ),
                        ));
                    }
                    Ok(WorktreeMergeOutcome::Failed { reason }) => {
                        return Some((
                            "failed",
                            format!(
                                "[Worktree Merge Failed] merge failed {loc}: {}",
                                reason.trim()
                            ),
                        ));
                    }
                    Err(err) => {
                        return Some((
                            "failed",
                            format!("[Worktree Merge Failed] merge error {loc}: {err}"),
                        ));
                    }
                }
            }
            Ok(_) => {}
            Err(err) => {
                return Some((
                    "failed",
                    format!("[Worktree Merge Failed] diff inspection failed {loc}: {err}"),
                ));
            }
        }
    }
    let _rm = host
        .remove_worktree(&g.repo_root, &g.wt_path, Some(&g.branch_name))
        .await;
    None
}

pub(crate) async fn execute_delegated_sub_run(
    runtime: &PiRuntime,
    mut spec: DelegateCallSpec,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> AppResult<Value> {
    let sub_run_id = format!("sub-{}", Uuid::new_v4());
    let read_only = is_read_only_role(&spec.role);
    let isolation_started = std::time::Instant::now();
    let allocated_wt = allocate_subrun_worktree(
        runtime,
        &spec.conversation_id,
        &sub_run_id,
        read_only,
        spec.workspace_root.as_ref(),
    )
    .await.inspect_err(|err| {
        tracing::warn!(code = err.code(), run_id = %sub_run_id,
            conversation_id = %spec.conversation_id, transport = "git",
            elapsed_ms = isolation_started.elapsed().as_millis() as u64,
            reason = %kernel::redact(&err.to_string()), "Delegated workspace isolation failed; refusing sub-run");
    })?;
    if let Some(ref g) = allocated_wt {
        let p = PathBuf::from(&g.wt_path);
        (spec.workspace_cwd, spec.workspace_root) = (p.clone(), Some(p));
    }
    let res =
        execute_delegated_sub_run_inner(runtime, spec, &sub_run_id, read_only, sink, &cancel_rx)
            .await;
    if let Some(wt_guard) = allocated_wt {
        let should_merge = !*cancel_rx.borrow()
            && res
                .as_ref()
                .is_ok_and(|v| v.get("status").and_then(Value::as_str) == Some("completed"));
        if let Some((status, note)) =
            finalize_subrun_worktree(runtime, wt_guard, should_merge).await
        {
            if let Ok(mut val) = res {
                let prev = val
                    .get("conclusion")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let text = if prev.is_empty() {
                    note
                } else {
                    format!("{prev}\n{note}")
                };
                val["status"] = json!(status);
                val["verified"] = json!(false);
                val["summary"] = json!(&text);
                val["conclusion"] = json!(text);
                return Ok(val);
            }
        }
    }
    res
}

async fn execute_delegated_sub_run_inner(
    runtime: &PiRuntime,
    spec: DelegateCallSpec,
    sub_run_id: &str,
    read_only: bool,
    sink: Arc<dyn EventSink>,
    cancel_rx: &watch::Receiver<bool>,
) -> AppResult<Value> {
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

    let mut sub_guard = SubRunTraceGuard::start(runtime, sub_run_id, &spec, &spec.role);
    let step_note = spec.max_tool_steps.map_or_else(String::new, |s| {
        format!(" Stay within at most {s} tool calls.")
    });
    let mut worker_prompts = Vec::new();
    if let Some(builtin) = BuiltInRole::from_str_name(&spec.role) {
        worker_prompts.push(builtin.prompt_template().to_string());
    } else if let Ok(customs) = runtime.store().list_custom_roles() {
        if let Some(c) = customs
            .into_iter()
            .find(|r| r.id.eq_ignore_ascii_case(&spec.role) && !r.system_prompt.trim().is_empty())
        {
            worker_prompts.push(c.system_prompt);
        }
    }
    worker_prompts.push(format!(
        "You are a delegated '{}' sub-agent working on a bounded task.{step_note} Do not attempt further delegation.",
        spec.role
    ));

    let base_prompt = match effective_criteria.as_deref() {
        Some(criteria) => format!("Task:\n{}\n\nAcceptance Criteria:\n{criteria}", spec.task),
        None => spec.task.clone(),
    };

    let mut current_prompt = base_prompt.clone();
    let (mut final_status, mut conclusion, mut evidence_ids) =
        ("completed".to_string(), String::new(), Vec::new());
    let (mut bash_exit_codes, mut verified, mut verifier_summary, mut rework_attempts) =
        (Vec::new(), false, None, 0_u32);

    let make_eph = |run_id: String,
                    prompt: String,
                    prompts: Vec<String>,
                    mode: PermissionMode,
                    ro: bool,
                    steps: Option<u32>,
                    t_out: Duration| {
        EphemeralTurnSpec {
            run_id,
            conversation_id: spec.conversation_id.clone(),
            model_id: spec.model_id.clone(),
            prompt,
            append_system_prompts: prompts,
            workspace_cwd: spec.workspace_cwd.clone(),
            workspace_root: spec.workspace_root.clone(),
            mode_override: Some(mode),
            exclude_tools: build_exclude_tools(ro),
            max_tool_steps: steps,
            timeout: t_out,
            cancel_rx: cancel_rx.clone(),
        }
    };

    let mut total_input: u64 = 0;
    let mut total_output: u64 = 0;
    let mut total_cached: u64 = 0;
    for rework in 0..=1_u32 {
        rework_attempts = rework;
        let wid = if rework == 0 {
            sub_run_id.to_string()
        } else {
            format!("{sub_run_id}-rework-{rework}")
        };
        let worker_spec = make_eph(
            wid,
            current_prompt.clone(),
            worker_prompts.clone(),
            effective_mode,
            read_only,
            spec.max_tool_steps,
            timeout,
        );
        let worker_out =
            match run_guarded_ephemeral(runtime, &sink, cancel_rx, &mut sub_guard, worker_spec)
                .await?
            {
                GuardedSubTurn::Completed(out) => out,
                GuardedSubTurn::Cancelled(text) => {
                    return Ok(cancelled_delegate_json(
                        &spec.role,
                        &text,
                        sub_run_id,
                        rework_attempts,
                    ));
                }
            };

        total_input = total_input.saturating_add(u64::from(
            worker_out.reported_usage.prompt_tokens.unwrap_or(0),
        ));
        total_output = total_output.saturating_add(u64::from(
            worker_out.reported_usage.completion_tokens.unwrap_or(0),
        ));
        total_cached = total_cached.saturating_add(u64::from(
            worker_out.reported_usage.cached_tokens.unwrap_or(0),
        ));
        bash_exit_codes = worker_out.bash_exit_codes;
        let (rep_st, parsed_conc, parsed_ev) =
            parse_structured_conclusion_with_evidence(&worker_out.content);
        final_status = rep_st.unwrap_or_else(|| "completed".to_string());
        (conclusion, evidence_ids) = (parsed_conc, parsed_ev);
        let Some(ref criteria) = effective_criteria
            .as_ref()
            .filter(|_| final_status == "completed")
        else {
            break;
        };

        let ev_str = if evidence_ids.is_empty() {
            "(NONE — no stored evidence references exist)".to_string()
        } else {
            evidence_ids.join(", ")
        };
        let ver_prompt = format!(
            "Evaluate whether the worker output satisfies the acceptance criteria.\n\n\
             Task:\n{}\n\nAcceptance Criteria:\n{criteria}\n\nWorker Role: {}\nWorker Conclusion:\n{conclusion}\n\n\
             Verified Stored Evidence Refs: {ev_str}\n\n\
             Reply with ONLY one JSON object matching: {{\"passed\": true|false, \"criteria\": [{{\"text\": \"...\", \"result\": \"met\"|\"not_met\"|\"unknown\", \"checked\": \"ref_... or what you inspected\"}}], \"rework\": \"...\"}}",
            spec.task, spec.role
        );
        let ver_run_id = format!("ver-{}", Uuid::new_v4());
        let mut ver_guard = SubRunTraceGuard::start(runtime, &ver_run_id, &spec, "verifier");
        let ver_spec = make_eph(
            ver_run_id,
            ver_prompt,
            vec![
                BuiltInRole::Verifier.prompt_template().to_string(),
                "You are an independent read-only verifier sub-agent.".into(),
            ],
            PermissionMode::Plan,
            true,
            Some(12),
            Duration::from_secs(90).min(timeout),
        );
        let ver_out = match run_guarded_ephemeral(
            runtime,
            &sink,
            cancel_rx,
            &mut ver_guard,
            ver_spec,
        )
        .await
        {
            Ok(GuardedSubTurn::Completed(out)) => {
                total_input = total_input
                    .saturating_add(u64::from(out.reported_usage.prompt_tokens.unwrap_or(0)));
                total_output = total_output
                    .saturating_add(u64::from(out.reported_usage.completion_tokens.unwrap_or(0)));
                total_cached = total_cached
                    .saturating_add(u64::from(out.reported_usage.cached_tokens.unwrap_or(0)));
                out
            }
            Ok(GuardedSubTurn::Cancelled(_)) => {
                sub_guard.cancel();
                return Ok(cancelled_delegate_json(
                    &spec.role,
                    "",
                    sub_run_id,
                    rework_attempts,
                ));
            }
            Err(_) => break,
        };

        if let Ok(verdict) =
            serde_json::from_str::<VerifierVerdictJson>(strip_code_fence(ver_out.content.trim()))
        {
            if let Some(passed) = verdict.passed {
                verified = passed;
                verifier_summary = verdict.rework.or(verdict.summary);
            } else if let Some(st) = verdict.status {
                verified = !matches!(
                    st.trim().to_ascii_lowercase().as_str(),
                    "failed" | "incomplete"
                );
                verifier_summary = verdict.summary.or(verdict.rework);
            }
        } else {
            let raw_trimmed = ver_out.content.trim().to_string();
            ver_guard.record(
                "executing_tool",
                "verifier_parse_failed",
                Some("VER-001"),
                &raw_trimmed,
            );
            verifier_summary = Some(raw_trimmed);
        }

        if !verified && rework == 0 {
            let feedback = verifier_summary
                .clone()
                .unwrap_or_else(|| "Acceptance criteria were not met.".into());
            ver_guard.record("executing_tool", "verifier_rejected", None, &feedback);
            ver_guard.finish(RunPhase::Completed, "completed", "sub_run_end", "rejected");
            emit_sub_trace(
                runtime,
                &spec.parent_run_id,
                None,
                &spec.conversation_id,
                &spec.role,
                "executing_tool",
                "delegate_rework",
                None,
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
            final_status = "incomplete".into();
        }
        let has_ev = !evidence_ids.is_empty() || !conclusion.trim().is_empty();
        emit_sub_trace(
            runtime,
            &spec.parent_run_id,
            None,
            &spec.conversation_id,
            &spec.role,
            "executing_tool",
            "delegate_verified",
            None,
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
    let mut out = json!({
        "status": final_status, "role": spec.role, "summary": conclusion, "conclusion": conclusion,
        "evidence": evidence_ids, "childRunId": sub_run_id, "reworkAttempts": rework_attempts,
        "verified": verified, "verificationFeedback": verifier_summary,
        "verifierSummary": verifier_summary, "bashExitCodes": bash_exit_codes,
    });
    if total_input > 0 || total_output > 0 {
        out["usage"] = json!({
            "model": spec.model_id,
            "inputTokens": total_input,
            "outputTokens": total_output,
            "cachedTokens": total_cached,
        });
    }
    Ok(out)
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
        let cwd = bound_ws
            .clone()
            .unwrap_or_else(|| self.paths().scratch_workspace_dir.clone());
        let results = run_bounded_indexed(3, turn.direct_delegations.clone(), |_, item| {
            let (rt_c, sink_c, cancel_c) =
                (self.clone(), Arc::clone(&sink), turn.cancel_rx.clone());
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
            async move { execute_delegated_sub_run(&rt_c, spec, sink_c, cancel_c).await }
        })
        .await;

        if *turn.cancel_rx.borrow() {
            return self.finalize_cancelled_without_pi(turn, sequencer, *has_confirmed_steers);
        }

        let mut cards = Vec::with_capacity(results.len());
        for (index, result) in results {
            let val = result.unwrap_or_else(|err| {
                let message = err.to_string();
                json!({ "status": "failed", "role": turn.direct_delegations[index].role_id,
                    "summary": message, "conclusion": message, "evidence": [], "verified": false })
            });
            if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                sequencer.emit_delta(&format!("```json\n{pretty}\n```\n\n"));
                cards.push(pretty);
            }
        }

        let synth_system = "You are noexp. Synthesize the completed delegated role cards below into one concise, well-structured final reply for the user. Preserve failure/incomplete statuses honestly and cite any verified evidence IDs. Do not call tools or invent unverified facts.";
        let untrusted_cards = wrap_untrusted_block(
            "untrusted_tool_output",
            r#"tool="direct_delegations""#,
            &cards.join("\n---\n"),
        );
        let mut user_texts = vec![format!("Synthesize these {} delegated sub-run results into a concise final answer:\n\n{untrusted_cards}", cards.len())];
        let mut synth_confirm_ids = Vec::new();
        while let Ok(steered) = turn.steer_rx.try_recv() {
            if let Some(ref qid) = steered.queued_message_id {
                if let Ok(Some(c)) = self.store().claim_queued_message(
                    &turn.conversation_id,
                    &turn.run_id,
                    Some(qid),
                ) {
                    synth_confirm_ids.push(c.id);
                }
            }
            if let Some(ack) = steered.ack_tx {
                let _acked = ack.send(());
            }
            user_texts
                .push(encode_prompt_and_attachments(&steered.content, &steered.attachments).0);
        }

        sequencer.emit_phase(RunPhase::Streaming, None);
        let mut cancel_rx = turn.cancel_rx.clone();
        let out = stream_aux_turn(
            self,
            cfg,
            &turn.model_id,
            turn.reasoning_effort,
            synth_system,
            &user_texts,
            &mut cancel_rx,
            &|r, t| {
                sequencer.emit_reasoning(r);
                sequencer.emit_delta(t);
            },
        )
        .await?;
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
        self.save_root_run_phase(turn, RunPhase::Completed);
        let budget = self.store().get_token_budget(&turn.conversation_id)?;
        sequencer.finish_completed(
            sequencer.aggregated_token_usage(),
            budget,
            sequencer.reasoning_duration_ms(),
        );
        Ok(RootTerminalKind::Completed)
    }
}
