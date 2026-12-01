//! Isolated sub-run execution engine (Section 6.3 / 6.7 L494).
//!
//! A sub-run:
//! - Receives ONLY its task brief + specified role template & tool allowlist (NO parent chat history).
//! - Inherits the parent's `cancel_rx` for <1s cascading cancellation.
//! - Enforces its clamped `(max_steps, max_duration)` budget.
//! - Records every lifecycle event to `run_trace` with `parent_run_id` and `role`.
//! - NEVER invokes `finish_space` on parent conversation browser spaces (Section 6.7 L494).
//! - NEVER overwrites the parent assistant message node in SQLite.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::watch;
use tracing::Instrument;
use uuid::Uuid;

use kernel::{
    is_loopback_gateway_url, run_span, should_use_native_claude_api, tool_span, turn_span,
    AppError, AppResult, CustomRoleConfig, EventSink, MessageNode, MessageRole, ReasoningEffort,
    RunPhase, Skill, StoredOutput, DEFAULT_CONTEXT_WINDOW,
};

use crate::guard::user_rules::load_guard_policy_for_target;
use crate::guard::GuardPolicy;
use crate::prompt::custom_roles::format_custom_role_l3_prompt;
use crate::run::concurrency::{extract_resource_lock_key, run_indexed_batch};
use crate::run::events::{emit_phase, log_app_error, ReasoningTimer, RunTraceRecorder};
use crate::run::limits::{DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, MAX_SELF_HEAL_RETRIES};
use crate::run::loop_guard::LoopGuard;
use crate::run::protocol_helpers::{
    build_initial_claude_messages, build_initial_openai_messages,
};
use crate::run::runner::{ActiveRunGuard, RunEngine, PreparedRun};
use crate::run::memory_recall::{
    compute_active_tool_flags, has_prior_untrusted_tool_trace_without_corpus, is_untrusted_tool,
    load_mounted_palace_context, record_untrusted_snippet, snapshot_untrusted_sources,
};
use crate::run::workspace_hooks::{
    execute_workspace_agent_tool, is_workspace_tool_allowed_for_role, is_workspace_tool_name,
    lookup_or_create_run_ledger, prepare_sub_run_prompt_and_sources,
    workspace_specs_for_conversation,
};
use crate::tools::browser_ssh::{ToolExecContext, ToolExecOutcome};
use crate::tools::delegate::BuiltInRole;
use crate::tools::spec::{active_tool_specs_for_run, to_claude_tools, to_openai_tools};

/// Isolated sub-run specification constructed by Layer 3 `orchestrate`.
/// Role template & tool allowlist come strictly from canonical `BuiltInRole` (Rule 5).
#[derive(Clone)]
pub struct SubRunSpec {
    pub run_id: String,
    pub parent_run_id: String,
    pub conversation_id: String,
    pub role: BuiltInRole,
    pub custom_role: Option<CustomRoleConfig>,
    pub task_brief: String,
    pub model_id: String,
    pub enable_thinking: bool,
    pub enable_browser: bool,
    pub max_steps: u32,
    pub max_duration: Duration,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Result of an isolated sub-run returned to the Layer 3 `DelegateExecutor`.
#[derive(Debug, Clone)]
pub struct SubRunOutcome {
    pub run_id: String,
    pub role: BuiltInRole,
    pub content: String,
    pub cancelled: bool,
    /// Verifiable `StoredOutput` / stored output reference IDs produced during this sub-run.
    pub produced_refs: Vec<String>,
    pub tool_calls_executed: u32,
    pub duration_ms: u64,
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn emit_sub_phase(
    sink: &dyn EventSink,
    run_id: &str,
    conversation_id: &str,
    phase: RunPhase,
    detail: Option<String>,
) {
    sink.emit(kernel::RunEvent::Phase(kernel::RunPhasePayload {
        run_id: run_id.to_string(),
        conversation_id: conversation_id.to_string(),
        message_id: format!("sub-msg-{run_id}"),
        phase,
        detail,
        seq: None,
        terminal: phase.is_terminal(),
    }));
}

impl RunEngine {
    /// Executes an isolated sub-run without parent conversation history and without touching
    /// parent browser lifecycle (`finish_space`) or parent assistant messages.
    pub async fn execute_sub_run(
        &self,
        mut spec: SubRunSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SubRunOutcome> {
        let started = Instant::now();
        let role_display: String = spec
            .custom_role
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| spec.role.display_name().to_string());
        let run_id = spec.run_id.clone();
        let conversation_id = spec.conversation_id.clone();

        // Register sub-run in `active_runs` so `runner.cancel_run(&sub_run_id)` cancels it in <1s.
        let own_cancel_rx = self.register_run(&run_id)?;
        let _active_guard = ActiveRunGuard {
            active_runs: Arc::clone(&self.active_runs),
            run_id: run_id.clone(),
        };
        let parent_cancel_rx = spec.cancel_rx.clone();
        let initially_cancelled = *parent_cancel_rx.borrow() || *own_cancel_rx.borrow();
        let (merged_tx, merged_rx) = watch::channel(initially_cancelled);
        let _cancel_bridge = AbortOnDrop(tokio::spawn(async move {
            let mut p_rx = parent_cancel_rx;
            let mut o_rx = own_cancel_rx;
            loop {
                if *p_rx.borrow() || *o_rx.borrow() {
                    let _sent = merged_tx.send(true);
                    break;
                }
                tokio::select! {
                    res = p_rx.changed() => {
                        if res.is_err() || *p_rx.borrow() {
                            let _sent = merged_tx.send(true);
                            break;
                        }
                    }
                    res = o_rx.changed() => {
                        if res.is_err() || *o_rx.borrow() {
                            let _sent = merged_tx.send(true);
                            break;
                        }
                    }
                }
            }
        }));
        spec.cancel_rx = merged_rx;

        // Sub-runs use a forwarding sink that suppresses streaming deltas while forwarding
        // approvals, phase lifecycle (for BackgroundTaskKind::SubAgent), and space updates.
        let sub_sink: Arc<dyn EventSink> = Arc::new(SubRunForwardingSink {
            inner: Arc::clone(&sink),
        });
        emit_sub_phase(
            sub_sink.as_ref(),
            &run_id,
            &conversation_id,
            RunPhase::CompilingPrompt,
            Some(format!("Sub-agent ({role_display}) started")),
        );

        let span = run_span(&run_id, Some(&spec.parent_run_id), &conversation_id);
        let res = self
            .execute_sub_run_inner(spec, Arc::clone(&sub_sink), started)
            .instrument(span)
            .await;

        match &res {
            Ok(out) if out.cancelled => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Cancelled,
                Some(format!("Sub-agent ({role_display}) cancelled")),
            ),
            Ok(out) => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Completed,
                Some(format!(
                    "Sub-agent ({role_display}) completed ({} tool calls)",
                    out.tool_calls_executed
                )),
            ),
            Err(err) => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Failed,
                Some(format!("Sub-agent ({role_display}) failed: {err}")),
            ),
        }
        res
    }

    async fn execute_sub_run_inner(
        &self,
        spec: SubRunSpec,
        sub_sink: Arc<dyn EventSink>,
        started: Instant,
    ) -> AppResult<SubRunOutcome> {
        let role_name: String = spec
            .custom_role
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_else(|| spec.role.as_str().to_string());
        let role_display: String = spec
            .custom_role
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| spec.role.display_name().to_string());
        let role_prompt_text: String = spec
            .custom_role
            .as_ref()
            .map(format_custom_role_l3_prompt)
            .unwrap_or_else(|| spec.role.prompt_template().to_string());
        let custom_allowlist: Option<Vec<String>> = spec
            .custom_role
            .as_ref()
            .map(|c| c.allowed_tools.clone());
        let allows_tool_name = |tool_name: &str| -> bool {
            if tool_name == "delegate" || tool_name == "request_capability" {
                return false;
            }
            match &custom_allowlist {
                Some(list) => list.iter().any(|allowed| allowed == tool_name),
                None => spec.role.allows_tool(tool_name),
            }
        };

        let trace = RunTraceRecorder::with_parent_and_role(
            self.store.as_ref(),
            &spec.run_id,
            Some(&spec.parent_run_id),
            &spec.conversation_id,
            &role_name,
        );
        trace.record(
            RunPhase::CompilingPrompt,
            0,
            0,
            0,
            "sub_run_start",
            None,
            format!(
                "role={} model={} max_steps={} max_duration_s={}",
                role_name,
                spec.model_id,
                spec.max_steps,
                spec.max_duration.as_secs()
            ),
        );

        if *spec.cancel_rx.borrow() {
            trace.record(
                RunPhase::Cancelled,
                0,
                0,
                0,
                "sub_run_cancelled",
                None,
                "Cancelled before sub-run started",
            );
            return Ok(SubRunOutcome {
                run_id: spec.run_id,
                role: spec.role,
                content: String::new(),
                cancelled: true,
                produced_refs: Vec::new(),
                tool_calls_executed: 0,
                duration_ms: started.elapsed().as_millis() as u64,
            });
        }

        let config = self.store.get_config()?;
        if config.gateway_base_url.trim().is_empty()
            || (config.api_key.trim().is_empty()
                && !is_loopback_gateway_url(&config.gateway_base_url))
        {
            let err = AppError::Gateway(
                "Gateway API key is not configured for sub-run execution.".to_string(),
            );
            trace.record(
                RunPhase::Failed,
                0,
                0,
                0,
                "sub_run_failed",
                Some(err.code()),
                err.to_string(),
            );
            return Err(err);
        }

        let model_spec = self
            .model_client
            .find_model(&spec.model_id)
            .unwrap_or_else(|| self.model_client.synthesize_model_spec(&spec.model_id));
        let context_window = if model_spec.context_window > 0 {
            model_spec.context_window
        } else {
            DEFAULT_CONTEXT_WINDOW
        };

        let (mounted_palace_ids, keyword_only_palaces) =
            load_mounted_palace_context(self.store.as_ref(), &spec.conversation_id);
        let stored_outputs_count = self
            .store
            .count_stored_outputs_for_conversation(&spec.conversation_id)?;

        // Role template sits strictly at L3 (AFTER immutable L1 & L2 user rules, Section 6.4).
        let role_preset = Skill {
            id: format!("role:{role_name}"),
            title: format!("Role: {role_display}"),
            subtitle: "Delegated sub-agent role".to_string(),
            icon: "bot".to_string(),
            system_prompt: role_prompt_text,
            enabled_tools: Vec::new(),
            default_model: spec.model_id.clone(),
            category: kernel::SkillCategory::General,
            tags: Vec::new(),
            version: "1.0.0".to_string(),
            recommended_role: Some(role_name.to_string()),
            allowed_tools: Vec::new(),
            checklist: Vec::new(),
            usage_count: 0,
            updated_at: String::new(),
        };

        // Strictly isolated context: ONLY the single task brief message — ZERO parent history.
        let brief_node = MessageNode {
            id: format!("sub-brief-{}", spec.run_id),
            conversation_id: spec.conversation_id.clone(),
            parent_id: None,
            children_ids: Vec::new(),
            active_child_id: None,
            role: MessageRole::User,
            model: None,
            content: spec.task_brief.clone(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 0,
            attachments: Vec::new(),
            token_usage: None,
            created_at: Utc::now().to_rfc3339(),
        };

        let sub_effort = if spec.enable_thinking { ReasoningEffort::Medium } else { ReasoningEffort::Default };
        let (bound_conv, compiled, sub_untrusted_sources) = prepare_sub_run_prompt_and_sources(
            self.store.as_ref(), self.workspace_host.as_deref(), &config, &spec.conversation_id,
            &spec.model_id, &model_spec, &role_preset, brief_node, stored_outputs_count,
            context_window, spec.enable_thinking,
            spec.enable_browser && allows_tool_name("ego_browser_run"), sub_effort,
        )
        .await;

        let base_flags = compute_active_tool_flags(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.ssh.as_ref(),
            &spec.conversation_id,
            None,
            spec.enable_browser && allows_tool_name("ego_browser_run"),
            stored_outputs_count > 0 || allows_tool_name("fetch_ref"),
            &mounted_palace_ids,
            self.memory_store.is_some(),
        )
        .await;
        let mut filtered_specs: Vec<_> = if custom_allowlist.is_some() {
            active_tool_specs_for_run(base_flags, false, None)
                .into_iter()
                .filter(|s| allows_tool_name(s.name))
                .collect()
        } else {
            active_tool_specs_for_run(base_flags, false, Some(spec.role))
        };
        if let Some(ref conv) = bound_conv {
            let ws_specs = if custom_allowlist.is_some() {
                workspace_specs_for_conversation(conv, None)
                    .into_iter()
                    .filter(|s| allows_tool_name(s.name))
                    .collect::<Vec<_>>()
            } else {
                workspace_specs_for_conversation(conv, Some(spec.role))
            };
            filtered_specs.extend(ws_specs);
        }
        let plugin_snapshot = self.plugin_snapshot_cache.get_or_load(self.store.as_ref())?;
        let plugin_guard_policy = Arc::new(if plugin_snapshot.is_empty() {
            GuardPolicy::default()
        } else {
            load_guard_policy_for_target(self.store.as_ref(), "plugin")
        });
        let mut openai_tools = to_openai_tools(&filtered_specs);
        let mut claude_tools = to_claude_tools(&filtered_specs);
        if self.plugin_host.is_some() && custom_allowlist.is_some() && !plugin_snapshot.is_empty() {
            for pspec in plugin_snapshot.to_specs() {
                if allows_tool_name(&pspec.name) {
                    openai_tools.push(pspec.to_openai_value());
                    claude_tools.push(pspec.to_claude_value());
                }
            }
        }

        let is_claude = should_use_native_claude_api(
            &config.gateway_base_url,
            Some(&model_spec),
            &spec.model_id,
        );
        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);

        let mut openai_messages = build_initial_openai_messages(&compiled);
        let (claude_system, mut claude_messages) = build_initial_claude_messages(&compiled);

        let mut loop_guard = LoopGuard::with_duration(
            spec.max_steps.max(1),
            DEFAULT_LOOP_MAX_REPEAT_SIGNATURE,
            spec.max_duration,
        );
        let mut prepared = PreparedRun {
            run_id: spec.run_id.clone(),
            parent_run_id: Some(spec.parent_run_id.clone()),
            role: Some(role_name.to_string()),
            conversation_id: spec.conversation_id.clone(),
            assistant_message_id: format!("sub-msg-{}", spec.run_id),
            model_id: spec.model_id.clone(),
            skill_id: None,
            enable_thinking: spec.enable_thinking,
            reasoning_effort: sub_effort,
            enable_browser: spec.enable_browser,
            cancel_rx: spec.cancel_rx.clone(),
            enqueued_at: Instant::now(),
        };
        let mut reasoning_timer = ReasoningTimer::default();
        let mut total_content = String::new();
        let mut produced_refs: Vec<String> = Vec::new();
        let mut tool_calls_executed: u32 = 0;
        let mut tainted_by_untrusted = has_prior_untrusted_tool_trace_without_corpus(self.store.as_ref(), &self.untrusted_corpus, &spec.conversation_id);
        let mut turn: u32 = 0;
        let grounding_ledger = lookup_or_create_run_ledger(&self.run_ledgers, &spec.parent_run_id);

        loop {
            if *spec.cancel_rx.borrow() {
                trace.record(
                    RunPhase::Cancelled,
                    turn,
                    0,
                    loop_guard.step,
                    "sub_run_cancelled",
                    None,
                    "Cancelled by parent run",
                );
                return Ok(SubRunOutcome {
                    run_id: spec.run_id,
                    role: spec.role,
                    content: total_content,
                    cancelled: true,
                    produced_refs,
                    tool_calls_executed,
                    duration_ms: started.elapsed().as_millis() as u64,
                });
            }
            if let Err(dur_err) = loop_guard.check_duration() {
                trace.record(
                    RunPhase::Failed,
                    turn,
                    0,
                    loop_guard.step,
                    "sub_run_duration_limit",
                    Some(dur_err.code()),
                    dur_err.to_string(),
                );
                return Err(dur_err);
            }

            turn = turn.saturating_add(1);
            let t_span = turn_span(&spec.run_id, turn);
            let output = match self
                .stream_turn_with_retry(
                    turn,
                    is_claude,
                    &config,
                    &openai_messages,
                    &openai_tools,
                    &claude_system,
                    &claude_messages,
                    &claude_tools,
                    max_retries,
                    &mut prepared,
                    &mut reasoning_timer,
                    &trace,
                    sub_sink.as_ref(),
                )
                .instrument(t_span)
                .await
            {
                Ok(out) => out,
                Err((err, _, _)) => {
                    trace.record(
                        RunPhase::Failed,
                        turn,
                        0,
                        loop_guard.step,
                        "sub_run_stream_error",
                        Some(err.code()),
                        err.to_string(),
                    );
                    return Err(err);
                }
            };

            if !output.content.is_empty() {
                total_content.push_str(&output.content);
            }
            if output.cancelled || *spec.cancel_rx.borrow() {
                trace.record(
                    RunPhase::Cancelled,
                    turn,
                    0,
                    loop_guard.step,
                    "sub_run_cancelled",
                    None,
                    "Cancelled mid-stream",
                );
                return Ok(SubRunOutcome {
                    run_id: spec.run_id,
                    role: spec.role,
                    content: total_content,
                    cancelled: true,
                    produced_refs,
                    tool_calls_executed,
                    duration_ms: started.elapsed().as_millis() as u64,
                });
            }

            if output.tool_calls.is_empty() {
                // Section 6.7 L494: Sub-runs NEVER call finish_space on parent browser spaces!
                trace.record(
                    RunPhase::Completed,
                    turn,
                    0,
                    loop_guard.step,
                    "sub_run_done",
                    None,
                    format!(
                        "role={} tool_calls={} refs={}",
                        role_name,
                        tool_calls_executed,
                        produced_refs.len()
                    ),
                );
                return Ok(SubRunOutcome {
                    run_id: spec.run_id,
                    role: spec.role,
                    content: total_content,
                    cancelled: false,
                    produced_refs,
                    tool_calls_executed,
                    duration_ms: started.elapsed().as_millis() as u64,
                });
            }

            // Record assistant tool_calls turn
            append_assistant_tool_calls(is_claude, &output.content, &output.tool_calls, &mut openai_messages, &mut claude_messages);

            // Check loop limits for each tool call before executing batch
            let mut scheduled = Vec::with_capacity(output.tool_calls.len());
            for tc in &output.tool_calls {
                if let Err(loop_err) = loop_guard.record_step(&tc.name, &tc.arguments) {
                    trace.record(
                        RunPhase::Failed,
                        turn,
                        0,
                        loop_guard.step,
                        "sub_run_loop_limit",
                        Some(loop_err.code()),
                        loop_err.to_string(),
                    );
                    // Graceful wrap-up without tools so sub-run can still report partial evidence.
                    let wrap_msg = format!(
                        "[Sub-run limit reached: {loop_err}. Summarize your verified findings and cite exact reference IDs now without calling more tools.]"
                    );
                    if is_claude {
                        claude_messages.push(json!({ "role": "user", "content": wrap_msg }));
                    } else {
                        openai_messages.push(json!({ "role": "user", "content": wrap_msg }));
                    }
                    let wrap_out = self
                        .stream_turn_with_retry(
                            turn.saturating_add(1),
                            is_claude,
                            &config,
                            &openai_messages,
                            &[],
                            &claude_system,
                            &claude_messages,
                            &[],
                            0,
                            &mut prepared,
                            &mut reasoning_timer,
                            &trace,
                            sub_sink.as_ref(),
                        )
                        .await;
                    if let Ok(final_out) = wrap_out {
                        if !final_out.content.is_empty() {
                            if !total_content.is_empty() {
                                total_content.push('\n');
                            }
                            total_content.push_str(&final_out.content);
                        }
                    }
                    return Ok(SubRunOutcome {
                        run_id: spec.run_id,
                        role: spec.role,
                        content: total_content,
                        cancelled: false,
                        produced_refs,
                        tool_calls_executed,
                        duration_ms: started.elapsed().as_millis() as u64,
                    });
                }
                let lock_key = extract_resource_lock_key(tc, &spec.conversation_id);
                scheduled.push((lock_key, (loop_guard.step, tc.clone())));
            }

            let batch_has_untrusted = output
                .tool_calls
                .iter()
                .any(|tc| is_untrusted_tool(&tc.name));
            let effective_tainted = tainted_by_untrusted || batch_has_untrusted;
            if batch_has_untrusted {
                tainted_by_untrusted = true;
            }

            emit_phase(
                sub_sink.as_ref(),
                &prepared,
                RunPhase::ExecutingTool,
                Some(format!(
                    "Sub-agent ({role_display}) executing {} tool(s)",
                    scheduled.len()
                )),
            );

            let runner_c = self.clone();
            let mounted_arc = Arc::new(mounted_palace_ids.clone());
            let kw_arc = Arc::new(keyword_only_palaces.clone());
            let untrusted_arc = Arc::new(snapshot_untrusted_sources(
                &self.untrusted_corpus,
                &spec.conversation_id,
                sub_untrusted_sources.first().map(String::as_str),
                &[],
            ));
            let plugin_snap_arc = Arc::clone(&plugin_snapshot);
            let plugin_policy_arc = Arc::clone(&plugin_guard_policy);
            let ledger_arc = Arc::clone(&grounding_ledger);
            let role = spec.role;
            let custom_allow_arc = Arc::new(custom_allowlist.clone());
            let role_name_arc = Arc::new(role_name.clone());
            let sub_run_id_arc = Arc::new(spec.run_id.clone());
            let conv_id_arc = Arc::new(spec.conversation_id.clone());
            let msg_id_arc = Arc::new(prepared.assistant_message_id.clone());
            let cancel_rx_proto = spec.cancel_rx.clone();
            let sink_c = Arc::clone(&sub_sink);

            let batch_results = run_indexed_batch(
                scheduled,
                self.concurrency
                    .current_cap_for_gateway(&config.gateway_base_url),
                Arc::clone(&self.resource_locks),
                move |_idx, (step, tc)| {
                    let runner = runner_c.clone();
                    let mounted = Arc::clone(&mounted_arc);
                    let kw = Arc::clone(&kw_arc);
                    let untrusted = Arc::clone(&untrusted_arc);
                    let plugin_snap = Arc::clone(&plugin_snap_arc);
                    let plugin_policy = Arc::clone(&plugin_policy_arc);
                    let ledger_ref = Arc::clone(&ledger_arc);
                    let custom_allow = Arc::clone(&custom_allow_arc);
                    let role_label = Arc::clone(&role_name_arc);
                    let run_id = Arc::clone(&sub_run_id_arc);
                    let conv_id = Arc::clone(&conv_id_arc);
                    let msg_id = Arc::clone(&msg_id_arc);
                    let mut cancel_rx = cancel_rx_proto.clone();
                    let sink_ref = Arc::clone(&sink_c);
                    async move {
                        let permitted = if tc.name == "delegate" || tc.name == "request_capability" {
                            false
                        } else if let Some(ref list) = *custom_allow {
                            list.iter().any(|n| n == &tc.name)
                        } else if is_workspace_tool_name(&tc.name) {
                            is_workspace_tool_allowed_for_role(role, &tc.name)
                        } else {
                            role.allows_tool(&tc.name)
                        };
                        if !permitted {
                            return (
                                tc.id,
                                tc.name.clone(),
                                step,
                                Ok(ToolExecOutcome::Output(format!(
                                    "Tool '{}' is not permitted for sub-agent role '{}'.",
                                    tc.name,
                                    role_label
                                ))),
                                None,
                            );
                        }
                        let tl_span = tool_span(&run_id, turn, step, &tc.name);
                        let res = if is_workspace_tool_name(&tc.name) {
                            execute_workspace_agent_tool(
                                &tc,
                                runner.store.as_ref(),
                                runner.approvals.as_ref(),
                                runner.workspace_host.as_deref(),
                                runner.data_dir.as_deref(),
                                &ledger_ref,
                                &conv_id,
                                &run_id,
                                Arc::clone(&sink_ref),
                                cancel_rx.clone(),
                            )
                            .instrument(tl_span)
                            .await
                        } else {
                            let mut ctx = ToolExecContext {
                                store: runner.store.as_ref(),
                                browser: runner.browser.as_ref(),
                                approvals: runner.approvals.as_ref(),
                                ssh: runner.ssh.as_ref(),
                                memory_store: runner.memory_store.as_deref(),
                                embedder: runner.embedder.as_deref(),
                                plugin_host: runner.plugin_host.as_deref(),
                                plugin_snapshot: Some(plugin_snap.as_ref()),
                                plugin_guard_policy: Some(plugin_policy.as_ref()),
                                mounted_palace_ids: mounted.as_slice(),
                                keyword_only_palaces: kw.as_ref(),
                                tainted_by_untrusted: effective_tainted,
                                untrusted_sources: untrusted.as_slice(),
                                run_id: &run_id,
                                conversation_id: &conv_id,
                                message_id: &msg_id,
                                cancel_rx: &mut cancel_rx,
                            };
                            let out = ctx
                                .execute_agent_tool(&tc, sink_ref.as_ref())
                                .instrument(tl_span)
                                .await;
                            if let Err(ref err) = out {
                                if err.code() == "PLG-010" || err.code() == "PLG-011" {
                                    runner.invalidate_plugin_snapshot();
                                }
                            }
                            out
                        };
                        let stored_ref_id = if let Ok(ToolExecOutcome::Output(ref raw)) = res {
                            persist_sub_run_evidence_ref(
                                runner.store.as_ref(),
                                &conv_id,
                                &run_id,
                                &tc.name,
                                raw,
                            )
                        } else {
                            None
                        };
                        (tc.id, tc.name, step, res, stored_ref_id)
                    }
                },
            )
            .await;

            let mut claude_tool_results = Vec::new();
            for (tc_id, tc_name, step, res, stored_ref_id) in batch_results {
                tool_calls_executed = tool_calls_executed.saturating_add(1);
                let ref_tag = match stored_ref_id {
                    Some(ref_id) => {
                        if !produced_refs.contains(&ref_id) {
                            produced_refs.push(ref_id.clone());
                        }
                        Some(ref_id)
                    }
                    None => None,
                };
                let tool_text = match res {
                    Ok(ToolExecOutcome::Cancelled(_)) => {
                        return Ok(SubRunOutcome {
                            run_id: spec.run_id,
                            role: spec.role,
                            content: total_content,
                            cancelled: true,
                            produced_refs,
                            tool_calls_executed,
                            duration_ms: started.elapsed().as_millis() as u64,
                        });
                    }
                    Ok(ToolExecOutcome::HandedOff(info)) => {
                        format!(
                            "Browser handed off to user ({}): {}",
                            info.reason, info.instructions
                        )
                    }
                    Ok(ToolExecOutcome::PlanSubmitted(summary)) => summary,
                    Ok(ToolExecOutcome::CapabilityGranted { payload, .. }) => payload,
                    Ok(ToolExecOutcome::Output(raw)) => {
                        if is_untrusted_tool(&tc_name) {
                            record_untrusted_snippet(&self.untrusted_corpus, &spec.conversation_id, &raw);
                        }
                        let summary = match ref_tag {
                            Some(ref rid) => format!("tool={tc_name} ref={rid}"),
                            None => format!("tool={tc_name}"),
                        };
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "sub_tool_done",
                            None,
                            summary,
                        );
                        raw
                    }
                    Err(err) => {
                        log_app_error(&spec.run_id, &spec.conversation_id, "sub_tool_error", &err);
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "sub_tool_error",
                            Some(err.code()),
                            format!("tool={tc_name} error={}", err.detail()),
                        );
                        format!("Tool '{tc_name}' failed: {err}")
                    }
                };
                if is_claude {
                    claude_tool_results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": tc_id,
                        "content": tool_text,
                    }));
                } else {
                    openai_messages.push(json!({
                        "role": "tool",
                        "tool_call_id": tc_id,
                        "content": tool_text,
                    }));
                }
            }
            if is_claude {
                claude_messages.push(json!({
                    "role": "user",
                    "content": claude_tool_results,
                }));
            }
            // Refresh cancel receiver snapshot
            let _has_changed = spec.cancel_rx.has_changed();
        }
    }
}

/// Persists a sub-run's tool output as a verifiable `StoredOutput` (`ref_sub_...`) so
/// evidence verification can prove every claimed finding came from stored tool output.
fn persist_sub_run_evidence_ref(
    store: &dyn kernel::Store,
    conversation_id: &str,
    sub_run_id: &str,
    tool_name: &str,
    raw: &str,
) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
    let ref_id = format!("ref_sub_{short_id}");
    let preview: String = raw.chars().take(240).collect();
    let entry = StoredOutput {
        ref_id: ref_id.clone(),
        source: format!("sub_run:{sub_run_id}:{tool_name}"),
        preview,
        content: raw.to_string(),
        total_chars: raw.chars().count(),
        created_at: Utc::now().to_rfc3339(),
    };
    match store.save_stored_output_for_conversation(Some(conversation_id), &entry) {
        Ok(_saved) => Some(ref_id),
        Err(err) => {
            tracing::warn!(
                code = "RUN-016",
                sub_run_id = %sub_run_id,
                tool = %tool_name,
                error = %err,
                "Failed to persist sub-run tool evidence reference"
            );
            None
        }
    }
}

fn append_assistant_tool_calls(
    is_claude: bool,
    content: &str,
    tool_calls: &[kernel::ToolCallRequest],
    openai_messages: &mut Vec<Value>,
    claude_messages: &mut Vec<Value>,
) {
    if is_claude {
        let mut assistant_blocks: Vec<Value> = Vec::new();
        if !content.is_empty() {
            assistant_blocks.push(json!({ "type": "text", "text": content }));
        }
        for tc in tool_calls {
            let input_val: Value = serde_json::from_str(&tc.arguments).unwrap_or_else(|_| json!({}));
            assistant_blocks.push(json!({
                "type": "tool_use",
                "id": tc.id,
                "name": tc.name,
                "input": input_val,
            }));
        }
        claude_messages.push(json!({ "role": "assistant", "content": assistant_blocks }));
    } else {
        let tc_json: Vec<Value> = tool_calls
            .iter()
            .map(|tc| {
                json!({
                    "id": tc.id,
                    "type": "function",
                    "function": { "name": tc.name, "arguments": tc.arguments }
                })
            })
            .collect();
        let content_val = if content.is_empty() {
            Value::Null
        } else {
            Value::String(content.to_string())
        };
        openai_messages.push(json!({
            "role": "assistant",
            "content": content_val,
            "tool_calls": tc_json,
        }));
    }
}

/// Forwards user-actionable events (approvals, sub-run phase lifecycle for
/// `BackgroundTaskKind::SubAgent`, background task updates, browser/SSH updates,
/// remembered memories) from sub-runs to the parent sink while suppressing sub-run
/// streaming deltas/done/error so the parent conversation bubble remains clean.
struct SubRunForwardingSink {
    inner: Arc<dyn EventSink>,
}

impl EventSink for SubRunForwardingSink {
    fn emit(&self, event: kernel::RunEvent) {
        match event {
            kernel::RunEvent::Phase(_)
            | kernel::RunEvent::BackgroundTaskUpdated(_)
            | kernel::RunEvent::AskRequired(_)
            | kernel::RunEvent::AskResolved(_)
            | kernel::RunEvent::BrowserSpaceUpdated(_)
            | kernel::RunEvent::SshStatusUpdated(_)
            | kernel::RunEvent::MemoryRemembered(_) => self.inner.emit(event),
            _ => {}
        }
    }
}
