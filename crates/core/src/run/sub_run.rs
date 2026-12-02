//! Isolated sub-run execution engine (Section 6.3 / 6.7 L494).
//!
//! A sub-run:
//! - Receives ONLY its task brief + specified role template & tool allowlist (NO parent chat history).
//! - Inherits the parent's `cancel_rx` for <1s cascading cancellation.
//! - Enforces its clamped `(max_steps, max_duration)` budget.
//! - Records every lifecycle event to `run_trace` with `parent_run_id` and `role`.
//! - NEVER invokes `finish_space` on parent conversation browser spaces (Section 6.7 L494).
//! - NEVER overwrites the parent assistant message node in SQLite.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::json;
use tokio::sync::watch;
use tracing::Instrument;

use kernel::{
    run_span, tool_span, turn_span, AppError, AppResult, CustomRoleConfig, EventSink, MessageNode,
    MessageRole, ReasoningEffort, RunPhase, Skill,
};

use crate::prompt::custom_roles::format_custom_role_l3_prompt;
use crate::run::concurrency::{batch_key_scoped, run_indexed_batch_resilient, ResourceLockScope};
use crate::run::events::{emit_phase, ReasoningTimer, RunTraceRecorder};
use crate::run::finalize::CatchUnwindFuture;
use crate::run::limits::{DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, MAX_SELF_HEAL_RETRIES};
use crate::run::loop_guard::LoopGuard;
use crate::run::memory_recall::{
    compute_active_tool_flags, has_prior_untrusted_tool_output, is_untrusted_tool,
    load_mounted_palace_context, snapshot_untrusted_sources,
};
use crate::run::protocol_helpers::response_input;
use crate::run::runner::{ActiveRunGuard, PreparedRun, RunEngine};
use crate::run::sub_run_resources::{
    acquire_sub_run_slot, apply_sub_run_tool_batch_results, emit_sub_phase,
    ensure_sub_run_page_for_batch, persist_sub_run_evidence_ref, release_sub_run_page, AbortOnDrop,
    OwnedPageHandle, SubRunForwardingSink,
};
use crate::run::sub_run_worktree::{
    apply_worktree_merge_outcome, finalize_sub_run_worktree, prepare_sub_run_worktree,
    OwnedWorktreeHandle,
};
use crate::run::workspace_execution::execute_workspace_agent_tool_in;
use crate::run::workspace_hooks::{
    is_workspace_tool_allowed_for_role, is_workspace_tool_name, lookup_or_create_run_ledger,
    prepare_sub_run_prompt_and_sources, workspace_specs_for_conversation,
};
use crate::tools::browser_ssh::{ToolExecContext, ToolExecOutcome};
use crate::tools::delegate::BuiltInRole;
use crate::tools::spec::{active_tool_specs_for_run, response_tools};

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
    pub parent_tainted_by_untrusted: bool,
    pub max_steps: u32,
    pub max_duration: Duration,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Result of an isolated sub-run returned to the Layer 3 `DelegateExecutor`.
#[derive(Debug)]
pub struct SubRunOutcome {
    pub run_id: String,
    pub role: BuiltInRole,
    pub content: String,
    pub cancelled: bool,
    /// Verifiable `StoredOutput` / stored output reference IDs produced during this sub-run.
    pub produced_refs: Vec<String>,
    pub merge_conflict_files: Vec<String>,
    pub owned_worktree: Option<OwnedWorktreeHandle>,
    pub tool_calls_executed: u32,
    /// Usage exactly as the gateway reported it; `None` fields were not reported.
    pub reported_usage: kernel::GatewayReportedUsage,
    pub duration_ms: u64,
}

impl SubRunOutcome {
    fn finished(
        run_id: String,
        role: BuiltInRole,
        content: String,
        cancelled: bool,
        produced_refs: Vec<String>,
        tool_calls_executed: u32,
        started: Instant,
    ) -> Self {
        Self {
            run_id,
            role,
            content,
            cancelled,
            produced_refs,
            merge_conflict_files: Vec::new(),
            owned_worktree: None,
            tool_calls_executed,
            reported_usage: kernel::GatewayReportedUsage::default(),
            duration_ms: started.elapsed().as_millis() as u64,
        }
    }
    fn with_usage(mut self, usage: kernel::GatewayReportedUsage) -> Self {
        self.reported_usage = usage;
        self
    }
}

impl RunEngine {
    /// Executes an isolated sub-run without parent conversation history and without touching
    /// parent browser lifecycle (`finish_space`) or parent assistant messages.
    pub async fn execute_sub_run(
        &self,
        spec: SubRunSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SubRunOutcome> {
        self.execute_sub_run_with_worktree_control(spec, sink, false, None)
            .await
    }

    /// Executes an isolated sub-run with explicit worktree lifecycle control (R2):
    /// - When `defer_worktree_finalize == true` (used by `DefaultDelegateExecutor`), a completed
    ///   non-cancelled worker returns its `OwnedWorktreeHandle` on `SubRunOutcome.owned_worktree`
    ///   without merging into the parent repo yet, allowing `Verifier` to inspect it before
    ///   accepting/merging or discarding.
    /// - When `external_worktree_override == Some(path)` (used by `Verifier`), tools inspect the
    ///   worker's isolated worktree while the parent repository remains untouched.
    pub(crate) async fn execute_sub_run_with_worktree_control(
        &self,
        mut spec: SubRunSpec,
        sink: Arc<dyn EventSink>,
        defer_worktree_finalize: bool,
        external_worktree_override: Option<PathBuf>,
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

        // Acquire a dedicated sub-run slot (separate from tool-call slots) to avoid parent/child deadlock.
        let _sub_run_permit =
            match acquire_sub_run_slot(&self.sub_run_slots, &mut spec.cancel_rx).await? {
                Some(permit) => permit,
                None => {
                    emit_sub_phase(
                        sub_sink.as_ref(),
                        &run_id,
                        &conversation_id,
                        RunPhase::Cancelled,
                        Some(format!(
                            "Sub-agent ({role_display}) cancelled while waiting for slot"
                        )),
                    );
                    return Ok(SubRunOutcome::finished(
                        run_id,
                        spec.role,
                        String::new(),
                        true,
                        Vec::new(),
                        0,
                        started,
                    ));
                }
            };

        let custom_allow_ref: Option<Vec<String>> =
            spec.custom_role.as_ref().map(|c| c.allowed_tools.clone());
        let owned_worktree = if external_worktree_override.is_some() {
            None
        } else {
            prepare_sub_run_worktree(
                self.store.as_ref(),
                self.workspace_host.as_deref(),
                self.data_dir.as_deref(),
                &self.resource_locks,
                &self.resources,
                &run_id,
                &conversation_id,
                spec.role,
                custom_allow_ref.as_deref(),
                sub_sink.as_ref(),
            )
            .await?
        };
        let wt_override: Option<PathBuf> = external_worktree_override.or_else(|| {
            owned_worktree
                .as_ref()
                .map(|h| h.worktree_path().to_path_buf())
        });

        let owned_page_slot: Arc<StdMutex<Option<OwnedPageHandle>>> = Arc::new(StdMutex::new(None));
        let span = run_span(&run_id, Some(&spec.parent_run_id), &conversation_id);
        let guarded = CatchUnwindFuture::new(
            self.execute_sub_run_inner(
                spec,
                Arc::clone(&sub_sink),
                Arc::clone(&owned_page_slot),
                wt_override,
                started,
            )
            .instrument(span),
        )
        .await;
        let mut res = match guarded {
            Ok(inner) => inner,
            Err(panic_msg) => Err(AppError::bug(
                "RUN-901",
                format!("Sub-run panicked without affecting sibling runs: {panic_msg}"),
                file!(),
                line!(),
            )
            .with_run_id(&run_id)),
        };

        // Deterministically close the sub-run's owned browser page first.
        let taken_page = match owned_page_slot.lock() {
            Ok(mut g) => g.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(handle) = taken_page {
            release_sub_run_page(handle, self.browser.as_ref(), &self.resources).await;
        }

        // R2: When `defer_worktree_finalize` is set on a non-cancelled completed worker, hand
        // ownership of the worktree to `DefaultDelegateExecutor` so Verifier inspects it before
        // merge/discard. Otherwise finalize immediately and assert owned_resources(run_id) == 0.
        let mut deferred_wt_handed_off = false;
        if let Some(wt_handle) = owned_worktree {
            if defer_worktree_finalize && matches!(&res, Ok(out) if !out.cancelled) {
                if let Ok(ref mut out) = res {
                    out.owned_worktree = Some(wt_handle);
                    deferred_wt_handed_off = true;
                }
            } else {
                let accepted =
                    !defer_worktree_finalize && matches!(&res, Ok(out) if !out.cancelled);
                if let Some(merge_outcome) = finalize_sub_run_worktree(
                    wt_handle,
                    accepted,
                    self.workspace_host.as_deref(),
                    &self.resource_locks,
                    &self.resources,
                )
                .await
                {
                    if let Ok(ref mut out) = res {
                        apply_worktree_merge_outcome(
                            merge_outcome,
                            &mut out.content,
                            &mut out.merge_conflict_files,
                        );
                    }
                }
            }
        }
        if !deferred_wt_handed_off {
            let _leaked = self
                .resources
                .assert_and_cleanup_run_resources(
                    &run_id,
                    self.browser.as_ref(),
                    self.workspace_host.as_deref(),
                )
                .await;
        }
        let held_at_exit = self.resource_locks.held_locks_count(&run_id);
        if held_at_exit > 0 {
            tracing::error!(
                module = "RUN",
                code = "RUN-079",
                run_id = %run_id,
                held_at_exit,
                "Sub-run exited while still holding resource locks"
            );
        }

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
            spec.enable_browser && allows_tool_name("ego_browser_run"),
            sub_effort,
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

        let mut input = response_input(&compiled);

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

            // Allocate a dedicated browser page (`newPage()`) on first browser tool call in this sub-run.
            let batch_uses_browser = output
                .tool_calls
                .iter()
                .any(|tc| tc.name == "ego_browser_run" && allows_tool_name(&tc.name));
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
                    for pending in &output.tool_calls {
                        input.push(json!({"type":"function_call_output","call_id":pending.id,"output":wrap_msg}));
                    }
                    input.push(json!({ "role": "user", "content": wrap_msg }));
                    let wrap_out = self
                        .stream_turn_with_retry(
                            turn.saturating_add(1),
                            &config,
                            model_spec.context_window,
                            &compiled.system_prompt,
                            &input,
                            &[],
                            0,
                            &mut prepared,
                            &mut reasoning_timer,
                            &trace,
                            sub_sink.as_ref(),
                        )
                        .await;
                    if let Ok(final_out) = wrap_out {
                        reported_usage.accumulate(final_out.reported_usage);
                        if !final_out.content.is_empty() {
                            if !total_content.is_empty() {
                                total_content.push('\n');
                            }
                            total_content.push_str(&final_out.content);
                        }
                    }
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
                    let mut cancel_rx = cancel_rx_proto.clone();
                    let sink_ref = Arc::clone(&sink_c);
                    async move {
                        let permitted = if tc.name == "delegate" || tc.name == "request_capability"
                        {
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
                                    tc.name, role_label
                                ))),
                                None,
                            );
                        }
                        let tl_span = tool_span(&run_id, turn, step, &tc.name);
                        let mut ctx = ToolExecContext {
                            store: runner.store.as_ref(),
                            browser: runner.browser.as_ref(),
                            computer: None,
                            approvals: runner.approvals.as_ref(),
                            ssh: runner.ssh.as_ref(),
                            memory_store: runner.memory_store.as_deref(),
                            plugin_host: runner.plugin_host.as_deref(),
                            plugin_snapshot: Some(plugin_snap.as_ref()),
                            plugin_guard_policy: Some(plugin_policy.as_ref()),
                            mounted_palace_ids: mounted.as_slice(),
                            tainted_by_untrusted: effective_tainted,
                            untrusted_sources: untrusted.as_slice(),
                            run_id: &run_id,
                            conversation_id: &conv_id,
                            message_id: &msg_id,
                            browser_space_override: page_space.as_deref(),
                            browser_page_label: page_label.as_deref(),
                            cancel_rx: &mut cancel_rx,
                        };
                        let raw_res = if is_workspace_tool_name(&tc.name) {
                            execute_workspace_agent_tool_in(
                                &tc,
                                &runner,
                                wt_override_c.as_deref(),
                                &ledger_ref,
                                &conv_id,
                                &run_id,
                                Arc::clone(&sink_ref),
                                ctx.cancel_rx.clone(),
                            )
                            .instrument(tl_span)
                            .await
                        } else {
                            ctx.execute_agent_tool(&tc, sink_ref.as_ref())
                                .instrument(tl_span)
                                .await
                        };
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
                                let offloaded = ctx
                                    .maybe_offload_tool_output(&tc.name, raw)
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
            // Refresh cancel receiver snapshot
            let _has_changed = spec.cancel_rx.has_changed();
        }
    }
}
