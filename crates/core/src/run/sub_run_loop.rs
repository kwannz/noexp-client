//! The isolated sub-run turn loop (Section 6.3 / 6.7 L494): stream the sub-agent's turns, run its
//! allowed tools inside its own worktree and resources, and stop on completion, cancellation or
//! its step and duration budget. Spec, outcome and setup/cleanup are in `sub_run.rs`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Instant;

use chrono::Utc;
use serde_json::json;
use tracing::Instrument;

use kernel::{
    tool_span, turn_span, AppError, AppResult, EventSink, MessageNode, MessageRole,
    ReasoningEffort, RunPhase, Skill,
};

use crate::prompt::custom_roles::format_custom_role_l3_prompt;
use crate::run::concurrency::{batch_key_scoped, run_indexed_batch_resilient, ResourceLockScope};
use crate::run::events::{emit_phase, ReasoningTimer, RunTraceRecorder};
use crate::run::limits::{DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, MAX_SELF_HEAL_RETRIES};
use crate::run::loop_guard::LoopGuard;
use crate::run::memory_recall::{
    compute_active_tool_flags, has_prior_untrusted_tool_output, is_untrusted_tool,
    load_mounted_palace_context, snapshot_untrusted_sources,
};
use crate::run::protocol_helpers::response_input;
use crate::run::runner::{PreparedRun, RunEngine};
use crate::run::sub_run::{SubRunOutcome, SubRunSpec};
use crate::run::sub_run_resources::{
    apply_sub_run_tool_batch_results, ensure_sub_run_page_for_batch, persist_sub_run_evidence_ref,
    OwnedPageHandle,
};
use crate::run::tool_dispatch::{RunScope, ToolCallScope};
use crate::run::workspace_hooks::{
    lookup_or_create_run_ledger, prepare_sub_run_prompt_and_sources,
    workspace_specs_for_conversation,
};
use crate::tools::browser_ssh::{offload_tool_output, ToolExecOutcome};
use crate::tools::delegate::BuiltInRole;
use crate::tools::registry::{self, EGO_BROWSER_RUN_TOOL_NAME, FETCH_REF_TOOL_NAME};
use crate::tools::spec::{active_tool_specs_for_run, response_tools};
use kernel::estimate_response_items_tokens;

/// Whether a delegated child run may call `tool_name`: the registry must allow child runs to call
/// it, and the custom role's list (or else the built-in role) must name it.
fn sub_run_may_call(
    tool_name: &str,
    role: BuiltInRole,
    custom_allowlist: Option<&[String]>,
) -> bool {
    if registry::lookup(tool_name).is_some_and(|tool| !tool.child_runs_may_call()) {
        return false;
    }
    match custom_allowlist {
        Some(list) => list.iter().any(|allowed| allowed == tool_name),
        None => role.allows_tool(tool_name),
    }
}

impl RunEngine {
    pub(super) async fn execute_sub_run_inner(
        &self,
        spec: SubRunSpec,
        sub_sink: Arc<dyn EventSink>,
        owned_page_slot: Arc<StdMutex<Option<OwnedPageHandle>>>,
        worktree_override: Option<PathBuf>,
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
        let custom_allowlist: Option<Vec<String>> =
            spec.custom_role.as_ref().map(|c| c.allowed_tools.clone());
        let allows_tool_name = |tool_name: &str| -> bool {
            sub_run_may_call(tool_name, spec.role, custom_allowlist.as_deref())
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
            return Ok(SubRunOutcome::finished(
                spec.run_id,
                spec.role,
                String::new(),
                true,
                Vec::new(),
                0,
                started,
            ));
        }

        let config = self.store.get_config()?;
        if config.api_key.trim().is_empty() {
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

        let catalog_started = Instant::now();
        let mut catalog_cancel = spec.cancel_rx.clone();
        let model_spec = tokio::select! {
            result = self.model_client.model_spec(&config, &spec.model_id, false) => result?,
            Ok(_) = catalog_cancel.wait_for(|cancel| *cancel) => {
                trace.record(RunPhase::Cancelled, 0, 0, 0, "sub_run_cancelled", None, "Cancelled while verifying model availability");
                return Ok(SubRunOutcome::finished(spec.run_id, spec.role, String::new(), true, Vec::new(), 0, started));
            }
        };
        let directory_wait = catalog_started.elapsed();
        let context_window = crate::context::model_context_window(&model_spec)?;

        let mounted_palace_ids =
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
            bot_id: None,
            content: spec.task_brief.clone(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 0,
            attachments: Vec::new(),
            token_usage: None,
            created_at: Utc::now().to_rfc3339(),
        };

        let sub_effort = ReasoningEffort::for_thinking(spec.enable_thinking);
        let (bound_conv, compiled, sub_untrusted_sources) = prepare_sub_run_prompt_and_sources(
            self.store.as_ref(),
            self.workspace_host.as_deref(),
            &config,
            &spec.conversation_id,
            &spec.model_id,
            &model_spec,
            &role_preset,
            brief_node,
            stored_outputs_count,
            context_window,
            spec.enable_thinking,
            spec.enable_browser && allows_tool_name(EGO_BROWSER_RUN_TOOL_NAME),
            sub_effort,
        )
        .await;

        let base_flags = compute_active_tool_flags(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.ssh.as_ref(),
            &spec.conversation_id,
            None,
            spec.enable_browser && allows_tool_name(EGO_BROWSER_RUN_TOOL_NAME),
            stored_outputs_count > 0 || allows_tool_name(FETCH_REF_TOOL_NAME),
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
        let (plugin_snapshot, plugin_guard_policy) =
            crate::tools::plugin_tool::load_run_plugin_context(self.store.as_ref())?;
        let mut tools = response_tools(&filtered_specs);
        if self.plugin_host.is_some() && custom_allowlist.is_some() && !plugin_snapshot.is_empty() {
            for pspec in plugin_snapshot.to_specs() {
                if allows_tool_name(&pspec.name) {
                    tools.push(pspec.response_tool());
                }
            }
        }
        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);

        // CTX-TRIG-01 (ADR-018 G): a sub-run sees only its brief and cannot compact it, so a brief
        // already past the model's compaction threshold is refused before any request.
        let brief_threshold = config.compaction.threshold(&spec.model_id, context_window);
        if compiled.budget.total_context_tokens > brief_threshold {
            let err = AppError::coded(
                "CTX-015",
                kernel::ErrorClass::UserFixable,
                format!(
                    "The task brief for this sub-agent needs {} tokens with its instructions, more than the {brief_threshold} tokens model {} may use before compacting ({context_window}-token window). Shorten the brief or split the task.",
                    compiled.budget.total_context_tokens, spec.model_id
                ),
            );
            trace.record(
                RunPhase::Failed,
                0,
                0,
                0,
                "sub_run_brief_over_budget",
                Some(err.code()),
                err.to_string(),
            );
            return Err(err);
        }

        let mut input = response_input(&compiled);
        let prompt_len = input.len();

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
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
            should_refine_title: false,
            cancel_rx: spec.cancel_rx.clone(),
            enqueued_at: Instant::now(),
            context_epoch: None,
            directory_wait,
            pending_user_inputs: Vec::new(),
            bot_turn: None,
        };
        let mut reasoning_timer = ReasoningTimer::default();
        let mut total_content = String::new();
        let mut reported_usage = kernel::GatewayReportedUsage::ZERO;
        let mut produced_refs: Vec<String> = Vec::new();
        let mut tool_calls_executed: u32 = 0;
        let mut tainted_by_untrusted = spec.parent_tainted_by_untrusted
            || has_prior_untrusted_tool_output(
                self.store.as_ref(),
                &self.untrusted_corpus,
                &spec.conversation_id,
            );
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
                return Ok(SubRunOutcome::finished(
                    spec.run_id,
                    spec.role,
                    total_content,
                    true,
                    produced_refs,
                    tool_calls_executed,
                    started,
                ));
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
                    &config,
                    model_spec.context_window,
                    &compiled.system_prompt,
                    &input,
                    &tools,
                    max_retries,
                    false,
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

            reported_usage.accumulate(output.reported_usage);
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
                return Ok(SubRunOutcome::finished(
                    spec.run_id,
                    spec.role,
                    total_content,
                    true,
                    produced_refs,
                    tool_calls_executed,
                    started,
                )
                .with_usage(reported_usage));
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
                return Ok(SubRunOutcome::finished(
                    spec.run_id,
                    spec.role,
                    total_content,
                    false,
                    produced_refs,
                    tool_calls_executed,
                    started,
                )
                .with_usage(reported_usage));
            }

            // Record assistant tool_calls turn
            input.extend(output.responses_output);
            let items_since_request = input.len();

            // Allocate a dedicated browser page (`newPage()`) on first browser tool call in this sub-run.
            let batch_uses_browser = output
                .tool_calls
                .iter()
                .any(|tc| tc.name == EGO_BROWSER_RUN_TOOL_NAME && allows_tool_name(&tc.name));
            let (page_space_id, page_label_opt) = ensure_sub_run_page_for_batch(
                batch_uses_browser,
                &owned_page_slot,
                self.store.as_ref(),
                self.browser.as_ref(),
                &self.resources,
                &spec.run_id,
                &spec.conversation_id,
                sub_sink.as_ref(),
            )
            .await?;
            let default_palace_id = mounted_palace_ids.first().map(String::as_str);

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
                    self.wrap_up_sub_run(
                        &wrap_msg,
                        &output.tool_calls,
                        &mut input,
                        turn,
                        &config,
                        model_spec.context_window,
                        &compiled.system_prompt,
                        &mut prepared,
                        &mut reasoning_timer,
                        &trace,
                        sub_sink.as_ref(),
                        &mut total_content,
                        &mut reported_usage,
                    )
                    .await;
                    return Ok(SubRunOutcome::finished(
                        spec.run_id,
                        spec.role,
                        total_content,
                        false,
                        produced_refs,
                        tool_calls_executed,
                        started,
                    )
                    .with_usage(reported_usage));
                }
                let lock_key = batch_key_scoped(
                    tc,
                    &ResourceLockScope {
                        conversation_id: &spec.conversation_id,
                        browser_space_id: page_space_id.as_deref(),
                        browser_page_label: page_label_opt.as_deref(),
                        workspace_write_root: None,
                        default_palace_id,
                    },
                );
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
            let page_space_arc = Arc::new(page_space_id.clone());
            let page_label_arc = Arc::new(page_label_opt.clone());
            let wt_override_arc = Arc::new(worktree_override.clone());
            let cancel_rx_proto = spec.cancel_rx.clone();
            let sink_c = Arc::clone(&sub_sink);

            let scheduled_meta: Vec<(u32, kernel::ToolCallRequest)> = scheduled
                .iter()
                .map(|(_, (step, tc))| (*step, tc.clone()))
                .collect();

            let raw_batch_results = run_indexed_batch_resilient(
                scheduled,
                self.concurrency
                    .current_cap_for_gateway(&config.gateway_base_url),
                Arc::clone(&self.resource_locks),
                Some(spec.run_id.clone()),
                move |_idx, (step, tc)| {
                    let runner = runner_c.clone();
                    let mounted = Arc::clone(&mounted_arc);
                    let untrusted = Arc::clone(&untrusted_arc);
                    let plugin_snap = Arc::clone(&plugin_snap_arc);
                    let plugin_policy = Arc::clone(&plugin_policy_arc);
                    let ledger_ref = Arc::clone(&ledger_arc);
                    let custom_allow = Arc::clone(&custom_allow_arc);
                    let role_label = Arc::clone(&role_name_arc);
                    let run_id = Arc::clone(&sub_run_id_arc);
                    let conv_id = Arc::clone(&conv_id_arc);
                    let msg_id = Arc::clone(&msg_id_arc);
                    let page_space = Arc::clone(&page_space_arc);
                    let page_label = Arc::clone(&page_label_arc);
                    let wt_override_c = Arc::clone(&wt_override_arc);
                    let cancel_rx = cancel_rx_proto.clone();
                    let sink_ref = Arc::clone(&sink_c);
                    async move {
                        if !sub_run_may_call(&tc.name, role, custom_allow.as_ref().as_deref()) {
                            return (
                                tc.id,
                                tc.name.clone(),
                                step,
                                Ok(ToolExecOutcome::Output(format!(
                                    "Tool '{}' is not permitted for sub-agent role '{}'.",
                                    tc.name, role_label
                                ))),
                                None,
                            );
                        }
                        let tl_span = tool_span(&run_id, turn, step, &tc.name);
                        let scope = ToolCallScope {
                            run_id: &run_id,
                            conversation_id: &conv_id,
                            message_id: &msg_id,
                            mounted_palace_ids: mounted.as_slice(),
                            tainted_by_untrusted: effective_tainted,
                            untrusted_sources: untrusted.as_slice(),
                            plugin_snapshot: plugin_snap.as_ref(),
                            plugin_guard_policy: plugin_policy.as_ref(),
                            grounding_ledger: &ledger_ref,
                            sink: sink_ref,
                            run: RunScope::Sub {
                                browser_space: page_space.as_deref(),
                                browser_page_label: page_label.as_deref(),
                                worktree: wt_override_c.as_deref(),
                            },
                        };
                        let raw_res = runner
                            .dispatch_tool_call(&tc, &scope, cancel_rx)
                            .instrument(tl_span)
                            .await;
                        let (res, stored_ref_id) = match raw_res {
                            Ok(ToolExecOutcome::Output(raw)) => {
                                let evidence_ref = persist_sub_run_evidence_ref(
                                    runner.store.as_ref(),
                                    &conv_id,
                                    &run_id,
                                    &tc.name,
                                    &raw,
                                );
                                // M14: sub-run tool outputs also pass through StoredOutput offloading.
                                let offloaded = offload_tool_output(
                                    runner.store.as_ref(),
                                    &conv_id,
                                    &tc.name,
                                    raw,
                                )
                                .map(ToolExecOutcome::Output);
                                (offloaded, evidence_ref)
                            }
                            other => (other, None),
                        };
                        (tc.id, tc.name, step, res, stored_ref_id)
                    }
                },
            )
            .await;

            if apply_sub_run_tool_batch_results(
                raw_batch_results,
                scheduled_meta,
                &spec.run_id,
                &spec.conversation_id,
                turn,
                &self.untrusted_corpus,
                &trace,
                &mut produced_refs,
                &mut tool_calls_executed,
                &mut input,
            ) {
                return Ok(SubRunOutcome::finished(
                    spec.run_id,
                    spec.role,
                    total_content,
                    true,
                    produced_refs,
                    tool_calls_executed,
                    started,
                )
                .with_usage(reported_usage));
            }
            // CTX-TRIG-01: the same check as the root run after every batch of tool results. A
            // sub-run's context is its brief and its own tool items, none of them stored, so there
            // is nothing older to summarise: past the threshold it stops calling tools and reports.
            let context_tokens = output
                .request_usages
                .last()
                .and_then(kernel::GatewayReportedUsage::context_tokens)
                .map(|reported| {
                    reported.saturating_add(estimate_response_items_tokens(
                        &input[items_since_request..],
                    ))
                })
                .unwrap_or_else(|| {
                    compiled
                        .budget
                        .total_context_tokens
                        .saturating_add(estimate_response_items_tokens(&input[prompt_len..]))
                });
            if kernel::should_compact(
                context_tokens,
                context_window,
                &config.compaction,
                &spec.model_id,
            ) {
                let threshold = config.compaction.threshold(&spec.model_id, context_window);
                let notice = format!(
                    "Sub-agent ({role_display}) reached {context_tokens} of the {threshold} tokens its model may use before compacting; it stops calling tools and reports what it found."
                );
                tracing::warn!(
                    code = "CTX-017",
                    run_id = %spec.run_id,
                    context_tokens,
                    threshold,
                    "Sub-run passed the compaction threshold; wrapping up without tools"
                );
                trace.record(
                    RunPhase::Completed,
                    turn,
                    0,
                    loop_guard.step,
                    "sub_run_compaction_threshold",
                    Some("CTX-017"),
                    notice.clone(),
                );
                // A sub-run's error events stay inside it; its phases reach the parent's view.
                emit_phase(
                    sub_sink.as_ref(),
                    &prepared,
                    RunPhase::Streaming,
                    Some(notice.clone()),
                );
                let wrap_msg = format!(
                    "[{notice} Summarize your verified findings and cite exact reference IDs now without calling more tools.]"
                );
                self.wrap_up_sub_run(
                    &wrap_msg,
                    &[],
                    &mut input,
                    turn,
                    &config,
                    model_spec.context_window,
                    &compiled.system_prompt,
                    &mut prepared,
                    &mut reasoning_timer,
                    &trace,
                    sub_sink.as_ref(),
                    &mut total_content,
                    &mut reported_usage,
                )
                .await;
                return Ok(SubRunOutcome::finished(
                    spec.run_id,
                    spec.role,
                    total_content,
                    false,
                    produced_refs,
                    tool_calls_executed,
                    started,
                )
                .with_usage(reported_usage));
            }
            // Refresh cancel receiver snapshot
            let _has_changed = spec.cancel_rx.has_changed();
        }
    }

    /// One last request without tools that asks the sub-agent to report what it found, after a
    /// limit stopped it. `pending` calls get the notice as their output first. A failed request
    /// leaves the content gathered so far plus a statement that the report failed (`CTX-018`),
    /// also shown to the user as a phase and logged.
    #[allow(clippy::too_many_arguments)]
    async fn wrap_up_sub_run(
        &self,
        wrap_msg: &str,
        pending: &[kernel::ToolCallRequest],
        input: &mut Vec<serde_json::Value>,
        turn: u32,
        config: &kernel::GlobalConfig,
        model_context_window: Option<u32>,
        system_prompt: &str,
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
        total_content: &mut String,
        reported_usage: &mut kernel::GatewayReportedUsage,
    ) {
        for call in pending {
            // A sub-run's items are not stored: it starts from its brief (CTX-ITEMS-01).
            input.push(
                kernel::RunItem::FunctionCallOutput {
                    call_id: call.id.clone(),
                    output: wrap_msg.to_owned(),
                }
                .response_item(),
            );
        }
        input.push(json!({ "role": "user", "content": wrap_msg }));
        let wrap_out = self
            .stream_turn_with_retry(
                turn.saturating_add(1),
                config,
                model_context_window,
                system_prompt,
                input,
                &[],
                0,
                false,
                prepared,
                reasoning_timer,
                trace,
                sink,
            )
            .await;
        match wrap_out {
            Ok(final_out) => {
                reported_usage.accumulate(final_out.reported_usage);
                if !final_out.content.is_empty() {
                    if !total_content.is_empty() {
                        total_content.push('\n');
                    }
                    total_content.push_str(&final_out.content);
                }
            }
            Err((err, _, _)) => {
                // Never a silently weaker result: the parent's model reads the statement in the
                // outcome, the user sees it as a phase in the parent's view, and it is logged.
                let notice = format!(
                    "The sub-agent's final report failed ({err}); only the content it produced before stopping is returned."
                );
                tracing::warn!(
                    code = "CTX-018",
                    run_id = %prepared.run_id,
                    error = %err,
                    "Sub-run wrap-up request failed; reporting the content gathered so far"
                );
                trace.record(
                    RunPhase::Completed,
                    turn,
                    0,
                    0,
                    "sub_run_wrap_up_failed",
                    Some("CTX-018"),
                    notice.clone(),
                );
                emit_phase(sink, prepared, RunPhase::Streaming, Some(notice.clone()));
                if !total_content.is_empty() {
                    total_content.push('\n');
                }
                total_content.push_str(&format!("[{notice}]"));
            }
        }
    }
}
