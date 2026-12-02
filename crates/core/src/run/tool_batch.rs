//! Same-turn concurrent tool batch execution for `RunEngine` (Section 6.3).
//!
//! Runs independent tool calls in a single model turn concurrently up to `AdaptiveConcurrency`
//! (default 3, auto-decremented on HTTP 429 down to 1), serializes calls targeting the same
//! `BrowserSpace` or `SshHost` via `KeyedResourceLocks`, and ALWAYS returns results in exact
//! model emission order (`0..tool_calls.len()`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::Instrument;

use kernel::{tool_span, AppError, AppResult, EventSink, RunPhase, ToolCallRequest};

use crate::guard::grounding::RunGroundingLedger;
use crate::guard::GuardPolicy;

use crate::run::concurrency::{
    batch_key_scoped, run_indexed_batch_resilient, BatchKey, ResourceLockScope,
};
use crate::run::delegate_port::DelegateExecutionRequest;
use crate::run::events::{emit_phase, record_run_tool_state, RunTraceRecorder};
use crate::run::loop_guard::LoopGuard;
use crate::run::memory_recall::is_untrusted_tool;
use crate::run::runner::{PreparedRun, RunEngine};
use crate::run::workspace_execution::execute_workspace_agent_tool_in;
use crate::run::workspace_hooks::{
    execute_plan_agent_tool, execute_skill_agent_tool, is_workspace_tool_name,
};
use crate::tools::browser_ssh::{ToolExecContext, ToolExecOutcome};
use crate::tools::computer_control::ComputerCallContext;
use crate::tools::computer_tools::{execute_computer_agent_tool, is_computer_tool_name};
use crate::tools::plugin_tool::PluginToolSnapshot;

pub(crate) struct ExecutedToolCall {
    pub(crate) tc: ToolCallRequest,
    pub(crate) step: u32,
    pub(crate) elapsed_ms: u64,
    pub(crate) outcome: AppResult<ToolExecOutcome>,
}

pub(crate) enum TurnBatchSchedule {
    /// One of the calls in the turn exceeded `LoopGuard` at `exceeded_idx`.
    LoopLimit {
        err: AppError,
        exceeded_idx: usize,
        executed_prefix: Vec<ExecutedToolCall>,
    },
    /// Every call in the turn executed and results are ordered by original `0..tool_calls.len()`.
    Executed {
        results: Vec<ExecutedToolCall>,
        batch_tainted: bool,
    },
}

impl RunEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn execute_turn_tool_batch(
        &self,
        turn: u32,
        tool_calls: &[ToolCallRequest],
        loop_guard: &mut LoopGuard,
        prepared: &PreparedRun,
        mounted_palace_ids: &[String],
        plugin_snapshot: Arc<PluginToolSnapshot>,
        plugin_guard_policy: Arc<GuardPolicy>,
        grounding_ledger: Arc<Mutex<RunGroundingLedger>>,
        tainted_by_untrusted: bool,
        untrusted_sources: &[String],
        trace: &RunTraceRecorder<'_>,
        sink: Arc<dyn EventSink>,
    ) -> TurnBatchSchedule {
        let mut scheduled: Vec<(BatchKey, (u32, ToolCallRequest))> =
            Vec::with_capacity(tool_calls.len());
        let mut exceeded: Option<(AppError, usize)> = None;

        let (conv_space_id, conv_mode) = match self
            .store
            .get_conversation(&prepared.conversation_id)
        {
            Ok(conv) => (conv.browser_space_id, Some(conv.permission_mode)),
            Err(err) => {
                tracing::warn!(code = "RUN-027", error = %err, "Could not read the current browser space for tool scheduling");
                (None, None)
            }
        };
        let default_palace_id = mounted_palace_ids.first().map(String::as_str);

        for (idx, tc) in tool_calls.iter().enumerate() {
            match loop_guard.record_step(&tc.name, &tc.arguments) {
                Ok(()) => {
                    let step = loop_guard.step;
                    trace.record(
                        RunPhase::ExecutingTool,
                        turn,
                        0,
                        step,
                        "tool_start",
                        None,
                        format!("tool={}", tc.name),
                    );
                    record_run_tool_state(
                        self.store.as_ref(),
                        &prepared.run_id,
                        &tc.name,
                        "in_progress",
                    );
                    let lock_key = batch_key_scoped(
                        tc,
                        &ResourceLockScope {
                            conversation_id: &prepared.conversation_id,
                            browser_space_id: conv_space_id.as_deref(),
                            browser_page_label: None,
                            workspace_write_root: None,
                            default_palace_id,
                        },
                    );
                    scheduled.push((lock_key, (step, tc.clone())));
                }
                Err(loop_err) => {
                    exceeded = Some((loop_err, idx));
                    break;
                }
            }
        }

        if scheduled.is_empty() {
            if let Some((err, exceeded_idx)) = exceeded {
                return TurnBatchSchedule::LoopLimit {
                    err,
                    exceeded_idx,
                    executed_prefix: Vec::new(),
                };
            }
            return TurnBatchSchedule::Executed {
                results: Vec::new(),
                batch_tainted: false,
            };
        }

        let batch_has_untrusted = scheduled
            .iter()
            .any(|(_, (_, tc))| is_untrusted_tool(&tc.name) || tc.name == "delegate");
        let effective_tainted = tainted_by_untrusted || batch_has_untrusted;

        emit_phase(
            sink.as_ref(),
            prepared,
            RunPhase::ExecutingTool,
            Some(if scheduled.len() == 1 {
                format!("Executing tool {}", scheduled[0].1 .1.name)
            } else {
                format!("Executing {} tools", scheduled.len())
            }),
        );

        let runner_c = self.clone();
        let mounted_arc = Arc::new(mounted_palace_ids.to_vec());
        let untrusted_arc = Arc::new(untrusted_sources.to_vec());
        let run_id_arc = Arc::new(prepared.run_id.clone());
        let conv_id_arc = Arc::new(prepared.conversation_id.clone());
        let msg_id_arc = Arc::new(prepared.assistant_message_id.clone());
        let model_id_arc = Arc::new(prepared.model_id.clone());
        let enable_thinking = prepared.enable_thinking;
        let enable_browser = prepared.enable_browser;
        // GC-02: a member may only run the tools it was offered, even if the model calls others.
        let member_turn = Arc::new(prepared.bot_turn.clone());
        let cancel_rx_proto = prepared.cancel_rx.clone();
        let remaining_steps = loop_guard.remaining_steps();
        let remaining_duration: Duration = loop_guard.remaining_duration();
        let sink_c = Arc::clone(&sink);

        let concurrency_cap = match self.store.get_config() {
            Ok(cfg) => self
                .concurrency
                .current_cap_for_gateway(&cfg.gateway_base_url),
            Err(err) => {
                tracing::warn!(
                    code = err.code(),
                    error = %err,
                    "Failed to read gateway URL for per-gateway concurrency cap; using active cap"
                );
                self.concurrency.current_cap()
            }
        };

        let scheduled_meta: Vec<(u32, ToolCallRequest)> = scheduled
            .iter()
            .map(|(_, (step, tc))| (*step, tc.clone()))
            .collect();

        let raw_results = run_indexed_batch_resilient(
            scheduled,
            concurrency_cap,
            Arc::clone(&self.resource_locks),
            Some(prepared.run_id.clone()),
            move |_idx, (step, tc)| {
                let runner = runner_c.clone();
                let mounted = Arc::clone(&mounted_arc);
                let untrusted = Arc::clone(&untrusted_arc);
                let plugin_snap = Arc::clone(&plugin_snapshot);
                let plugin_policy = Arc::clone(&plugin_guard_policy);
                let ledger_ref = Arc::clone(&grounding_ledger);
                let run_id = Arc::clone(&run_id_arc);
                let conv_id = Arc::clone(&conv_id_arc);
                let msg_id = Arc::clone(&msg_id_arc);
                let model_id = Arc::clone(&model_id_arc);
                let mut cancel_rx = cancel_rx_proto.clone();
                let sink_ref = Arc::clone(&sink_c);
                let member_turn = Arc::clone(&member_turn);
                async move {
                    let tl_span = tool_span(&run_id, turn, step, &tc.name);
                    let started = Instant::now();
                    let refusal = member_turn.as_ref().as_ref().and_then(|member| member.refusal(&tc.name));
                    let outcome = if let Some(refusal) = refusal {
                        tracing::warn!(code = "RUN-084", tool = %tc.name, run_id = %run_id, "Group member tool call refused");
                        Ok(ToolExecOutcome::Output(refusal))
                    } else if tc.name == "delegate" {
                        if *cancel_rx.borrow() {
                            Ok(ToolExecOutcome::Cancelled(None))
                        } else if let Some(ref exec) = runner.delegate_executor {
                            let req = DelegateExecutionRequest {
                                parent_run_id: (*run_id).clone(),
                                conversation_id: (*conv_id).clone(),
                                message_id: (*msg_id).clone(),
                                model_id: (*model_id).clone(),
                                enable_thinking,
                                enable_browser,
                                parent_tainted_by_untrusted: effective_tainted,
                                raw_arguments: tc.arguments.clone(),
                                parent_remaining_steps: remaining_steps,
                                parent_remaining_duration: remaining_duration,
                                cancel_rx: cancel_rx.clone(),
                            };
                            match exec.execute_delegate(req, sink_ref).instrument(tl_span.clone()).await {
                                Ok(json_out) => Ok(ToolExecOutcome::Output(json_out)),
                                Err(AppError::Cancelled(msg)) => {
                                    Ok(ToolExecOutcome::Cancelled(Some(msg)))
                                }
                                Err(err) => Err(err),
                            }
                        } else {
                            Err(AppError::InvalidInput(
                                "delegate executor is not configured for this runner".to_string(),
                            ))
                        }
                    } else if tc.name == crate::prompt::skill_loader::LOAD_SKILL_TOOL_NAME {
                        execute_skill_agent_tool(
                            &tc,
                            &runner,
                            &conv_id,
                            &run_id,
                            Arc::clone(&sink_ref),
                            cancel_rx.clone(),
                        )
                        .instrument(tl_span.clone())
                        .await
                    } else if crate::tools::plan_tools::is_plan_tool_name(&tc.name) {
                        if *cancel_rx.borrow() {
                            Ok(ToolExecOutcome::Cancelled(None))
                        } else {
                            execute_plan_agent_tool(
                                &tc,
                                runner.store.as_ref(),
                                &conv_id,
                                sink_ref.as_ref(),
                            )
                        }
                    } else if is_computer_tool_name(&tc.name) {
                        match (runner.computer.as_deref(), conv_mode) {
                            (None, _) => Err(AppError::coded(
                                "CMP-052",
                                kernel::ErrorClass::UserFixable,
                                "Computer Use driver is not configured in this runtime",
                            )),
                            // Without the conversation's mode the Plan rule cannot be applied.
                            (Some(_), None) => Err(AppError::coded(
                                "RUN-027",
                                kernel::ErrorClass::Transient,
                                "Could not read the conversation's permission mode for desktop control",
                            )),
                            (Some(driver), Some(permission_mode)) => {
                                let ctx = ComputerCallContext {
                                    driver,
                                    approvals: runner.approvals.as_ref(),
                                    control: runner.computer_control.as_ref(),
                                    store: Some(runner.store.as_ref()),
                                    run_id: Some(&run_id),
                                    conversation_id: &conv_id,
                                    message_id: Some(&msg_id),
                                    mode: permission_mode,
                                    sink: sink_ref.as_ref(),
                                };
                                execute_computer_agent_tool(&tc, &ctx, &mut cancel_rx)
                                    .instrument(tl_span.clone())
                                    .await
                            }
                        }
                    } else if is_workspace_tool_name(&tc.name) {
                        execute_workspace_agent_tool_in(
                            &tc,
                            &runner,
                            None,
                            &ledger_ref,
                            &conv_id,
                            &run_id,
                            Arc::clone(&sink_ref),
                            cancel_rx.clone(),
                        )
                        .instrument(tl_span.clone())
                        .await
                    } else {
                        let mut tool_ctx = ToolExecContext {
                            store: runner.store.as_ref(),
                            browser: runner.browser.as_ref(),
                            computer: runner.computer_driver(),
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
                            browser_space_override: None,
                            browser_page_label: None,
                            cancel_rx: &mut cancel_rx,
                        };
                        let raw_res = tool_ctx
                            .execute_agent_tool(&tc, sink_ref.as_ref())
                            .instrument(tl_span.clone())
                            .await;
                        match raw_res {
                            Ok(ToolExecOutcome::Output(raw)) => tool_ctx
                                .maybe_offload_tool_output(&tc.name, raw)
                                .map(ToolExecOutcome::Output),
                            other => other,
                        }
                    };
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    tl_span.record("duration_ms", elapsed_ms);
                    ExecutedToolCall {
                        tc,
                        step,
                        elapsed_ms,
                        outcome,
                    }
                }
            },
        )
        .await;

        let results: Vec<ExecutedToolCall> = raw_results
            .into_iter()
            .zip(scheduled_meta)
            .map(|(res, (step, tc))| match res {
                Ok(executed) => executed,
                Err(panic_reason) => ExecutedToolCall {
                    tc,
                    step,
                    elapsed_ms: 0,
                    outcome: Err(AppError::bug(
                        "RUN-901",
                        format!("Tool worker panicked without taking down sibling calls: {panic_reason}"),
                        file!(),
                        line!(),
                    )),
                },
            })
            .collect();

        if let Some((err, exceeded_idx)) = exceeded {
            TurnBatchSchedule::LoopLimit {
                err,
                exceeded_idx,
                executed_prefix: results,
            }
        } else {
            TurnBatchSchedule::Executed {
                results,
                batch_tainted: batch_has_untrusted,
            }
        }
    }
}
