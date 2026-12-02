//! The agent loop of one root run (M12 #3, CTX-TRIG-01): `Streaming -> ExecutingTool ->
//! AwaitingApproval` until the model answers without tools, with the compaction check after every
//! batch of tool results (pi `_compactBeforeNextAssistantResponse`) and after the run. The setup
//! before the first request (history, prompt, pre-request context) is `turn_loop.rs`.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use tracing::Instrument;

use kernel::{
    estimate_response_items_tokens, turn_span, AppError, AppResult, Conversation, EventSink,
    GatewayReportedUsage, GlobalConfig, MemorySearchHit, MessageNode, RunItemsByMessage, RunPhase,
    Skill,
};

use crate::context::compact_context;
use crate::guard::grounding::RunGroundingLedger;
use crate::guard::GuardPolicy;
use crate::prompt::compiler::{
    compile_prompt_with_base_system, compile_side_reference, BaseSystemPrompt, CompiledPrompt,
};
use crate::run::context_gather::{
    maybe_schedule_post_turn_compaction, PostTurnCompactionJob, COMPACTING_STATUS_DETAIL,
};
use crate::run::events::{
    combine_turn_text, emit_error, emit_phase, log_app_error, record_run_tool_state,
    ReasoningTimer, RunTraceRecorder, TerminalTrackingSink,
};
use crate::run::finalize::PartialOutputBuffer;
use crate::run::limits::{DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS};
use crate::run::loop_guard::LoopGuard;
use crate::run::memory_recall::{
    maybe_auto_distill_level4_after_compaction, record_tool_untrusted_if_needed,
};
use crate::run::overflow_recovery::{OverflowRecovery, OverflowState};
use crate::run::protocol_helpers::response_input;
use crate::run::queue_dispatcher::drain_injected_into_messages;
use crate::run::runner::{PreparedRun, RunEngine, RunOutcome};
use crate::run::streaming::SILENT_OVERFLOW_CODE;
use crate::run::tool_batch::TurnBatchSchedule;
use crate::run::workspace_hooks::{
    append_plan_markdown, finish_or_retry_grounding, maybe_run_post_turn_hooks,
    refresh_response_tools, register_run_ledger,
};
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::plugin_tool::PluginToolSnapshot;

/// What the prompt was compiled from, kept so a compaction inside the loop can compile it again.
pub(super) struct PromptSources<'a> {
    pub base_system: &'a BaseSystemPrompt,
    /// The side chat's reference messages (empty outside a side chat).
    pub reference_nodes: &'a [MessageNode],
    /// The history the prompt shows (a group member's speaker view, else `history_nodes`).
    pub prompt_nodes: &'a [MessageNode],
    /// The true history, which compaction summarises.
    pub history_nodes: &'a [MessageNode],
    pub recalled_memories: &'a [MemorySearchHit],
    pub project_context_block: Option<&'a str>,
    pub stored_outputs_count: usize,
    /// The model's whole window, which the compiled prompt is budgeted against.
    pub context_window: u32,
    /// The window left to this conversation's own history once a side chat's reference is
    /// subtracted; the compaction trigger compares against it.
    pub local_window: u32,
    pub reference_reserve: u32,
    pub window_is_estimated: bool,
    /// The history replies' stored function calls and tool outputs (CTX-ITEMS-01).
    pub run_items: &'a RunItemsByMessage,
    /// History replies sent without their run items, which alone pass the window (CTX-023).
    pub run_items_left_out: &'a [String],
}

/// Everything the agent loop needs from the run's setup.
pub(super) struct AgentLoop<'a> {
    pub prepared: PreparedRun,
    pub tracked_sink: Arc<TerminalTrackingSink>,
    pub raw_sink: Arc<dyn EventSink>,
    pub partial_buf: PartialOutputBuffer,
    pub trace: &'a RunTraceRecorder<'a>,
    pub config: &'a GlobalConfig,
    pub conversation: &'a Conversation,
    pub preset: Option<&'a Skill>,
    pub mounted_palace_ids: Vec<String>,
    /// The model's window as the directory reports it, for the streaming request.
    pub model_context_window: Option<u32>,
    pub sources: PromptSources<'a>,
    pub compiled: CompiledPrompt,
    pub input: Vec<Value>,
    pub tools: Vec<Value>,
    pub max_retries: u32,
    pub has_bound_workspace: bool,
    pub has_offloaded_refs: bool,
    pub allow_delegate: bool,
    pub plugin_snapshot: Arc<PluginToolSnapshot>,
    pub plugin_guard_policy: Arc<GuardPolicy>,
    pub tainted_by_untrusted: bool,
    pub untrusted_sources: Vec<String>,
    /// Set once an automatic compaction of this run failed; the run does not try again.
    pub compaction_failed: bool,
}

/// How the check after a batch of tool results ended.
enum MidRunCompaction {
    Continue,
    Cancelled,
}

/// How a compaction inside the run ended.
pub(super) enum RunCompaction {
    /// Older history was summarised and the prompt compiled again.
    Compacted,
    Cancelled,
    /// Nothing was summarised; the warning says why.
    NotReduced(String),
}

impl RunEngine {
    pub(super) async fn run_agent_loop(&self, agent: AgentLoop<'_>) -> AppResult<RunOutcome> {
        let AgentLoop {
            mut prepared,
            tracked_sink,
            raw_sink,
            partial_buf,
            trace,
            config,
            conversation,
            preset,
            mounted_palace_ids,
            model_context_window,
            sources,
            mut compiled,
            mut input,
            mut tools,
            max_retries,
            has_bound_workspace,
            has_offloaded_refs,
            allow_delegate,
            plugin_snapshot,
            plugin_guard_policy,
            mut tainted_by_untrusted,
            mut untrusted_sources,
            mut compaction_failed,
        } = agent;
        let sink: Arc<dyn EventSink> = tracked_sink.clone();
        // The compiled prompt's items; everything after them is this run's own.
        let mut prompt_len = input.len();
        let mut loop_guard = LoopGuard::with_duration(
            DEFAULT_LOOP_MAX_STEPS,
            DEFAULT_LOOP_MAX_REPEAT_SIGNATURE,
            self.max_run_duration,
        );
        let mut total_content = String::new();
        let mut total_reasoning = String::new();
        let mut total_reported_usage = GatewayReportedUsage::ZERO;
        let mut reasoning_timer = ReasoningTimer::default();
        let mut turn: u32 = 0;
        let grounding_ledger = Arc::new(Mutex::new(RunGroundingLedger::new()));
        let _ledger_guard =
            register_run_ledger(&self.run_ledgers, &prepared.run_id, &grounding_ledger);
        let mut strict_grounding_retried = false;
        let mut overflow_retried = false;
        // Desktop screenshots are single-use model input: replaced after the turn that saw them.
        let mut shown_images: Vec<usize> = Vec::new();

        loop {
            turn = turn.saturating_add(1);
            let t_span = turn_span(&prepared.run_id, turn);
            let turn_started_at = Instant::now();
            let turn_output = self
                .stream_turn_with_retry(
                    turn,
                    config,
                    model_context_window,
                    &compiled.system_prompt,
                    &input,
                    &tools,
                    max_retries,
                    true,
                    &mut prepared,
                    &mut reasoning_timer,
                    trace,
                    sink.as_ref(),
                )
                .instrument(t_span.clone())
                .await;
            t_span.record("duration_ms", turn_started_at.elapsed().as_millis() as u64);

            let output = match turn_output {
                Ok(out) => out,
                // An overflow the streaming loop handed back unreported (no output yet).
                Err((err, partial_content, partial_reasoning))
                    if err.code() == kernel::CONTEXT_OVERFLOW_CODE
                        && partial_content.is_empty()
                        && partial_reasoning.is_empty() =>
                {
                    t_span.record("error_code", err.code());
                    let recovered = self
                        .recover_from_overflow(
                            err,
                            OverflowState {
                                sources: &sources,
                                config,
                                prompt_len: &mut prompt_len,
                                input: &mut input,
                                shown_images: &mut shown_images,
                                compiled: &mut compiled,
                                mounted_palace_ids: &mounted_palace_ids,
                                overflow_retried: &mut overflow_retried,
                                compaction_failed: &mut compaction_failed,
                            },
                            &mut prepared,
                            turn,
                            trace,
                            sink.as_ref(),
                        )
                        .await;
                    match recovered {
                        Ok(OverflowRecovery::Retry) => continue,
                        Ok(OverflowRecovery::Cancelled) => {
                            let dur = reasoning_timer.finish();
                            return self.finalize_cancelled(
                                &prepared,
                                &total_content,
                                &total_reasoning,
                                dur,
                                None,
                                trace,
                                tracked_sink.as_ref(),
                            );
                        }
                        Err(err) => {
                            partial_buf.set(&total_content, &total_reasoning);
                            self.persist_partial_output(
                                &prepared.run_id,
                                &prepared.assistant_message_id,
                                &total_content,
                                &total_reasoning,
                                "context_overflow",
                            );
                            return Err(err);
                        }
                    }
                }
                Err((err, partial_content, partial_reasoning)) => {
                    t_span.record("error_code", err.code());
                    let combined_content = combine_turn_text(&total_content, &partial_content);
                    let combined_reasoning =
                        combine_turn_text(&total_reasoning, &partial_reasoning);
                    partial_buf.set(&combined_content, &combined_reasoning);
                    self.persist_partial_output(
                        &prepared.run_id,
                        &prepared.assistant_message_id,
                        &combined_content,
                        &combined_reasoning,
                        "streaming_error",
                    );
                    return Err(err);
                }
            };
            // The model answered this request, so it saw this turn's screenshots. A request
            // refused for overflow before any output keeps them for its one retry.
            for idx in shown_images.drain(..) {
                input[idx] = json!({"role": "user", "content": [{"type": "input_text",
                    "text": "[A desktop screenshot was shown for one turn here and then discarded.]"}]});
            }

            // pi: a reply that did not end in an error or a length stop ends the overflow
            // recovery, so the next overflow gets its own compact-and-retry.
            if !output.output_limited {
                overflow_retried = false;
            }
            total_reported_usage.accumulate(output.reported_usage);
            if !output.reasoning.is_empty() {
                total_reasoning.push_str(&output.reasoning);
            }
            if !output.content.is_empty() {
                total_content.push_str(&output.content);
            }
            partial_buf.set(&total_content, &total_reasoning);

            if output.cancelled {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    None,
                    trace,
                    tracked_sink.as_ref(),
                );
            }

            if output.tool_calls.is_empty() {
                if drain_injected_into_messages(
                    self,
                    sink.as_ref(),
                    &mut prepared,
                    turn,
                    Some(&output.content),
                    &mut input,
                    &mut tainted_by_untrusted,
                    &mut untrusted_sources,
                    trace,
                )? {
                    continue;
                }
                let Some(grounding_warnings) = finish_or_retry_grounding(
                    self.store.as_ref(),
                    &prepared,
                    has_bound_workspace,
                    turn,
                    &grounding_ledger,
                    config.strict_grounding,
                    &mut strict_grounding_retried,
                    &mut input,
                    &mut total_content,
                    &total_reasoning,
                    &partial_buf,
                    trace,
                    sink.as_ref(),
                ) else {
                    continue;
                };
                if prepared.is_root_run() {
                    // M14 (Card 4.1): browsing space persists across replies; do NOT close on normal end.
                    maybe_run_post_turn_hooks(
                        self,
                        conversation,
                        config,
                        &prepared,
                        has_bound_workspace,
                        &sink,
                    )
                    .await;
                }
                let dur = reasoning_timer.finish();
                let outcome = self.finalize_completed_with_grounding(
                    &prepared,
                    &compiled,
                    total_content,
                    total_reasoning,
                    dur,
                    total_reported_usage,
                    grounding_warnings,
                    trace,
                    tracked_sink.as_ref(),
                )?;
                // The last request's reported context includes this run's function calls and tool
                // outputs, which are stored with the reply and sent again (CTX-ITEMS-01).
                let left_behind = output
                    .request_usages
                    .last()
                    .and_then(GatewayReportedUsage::context_tokens)
                    .unwrap_or_else(|| {
                        compiled
                            .budget
                            .total_context_tokens
                            .saturating_add(kernel::estimate_tokens(&outcome.content))
                    })
                    .saturating_sub(sources.reference_reserve);
                if maybe_schedule_post_turn_compaction(
                    left_behind,
                    compaction_failed,
                    output.context_overflow,
                    PostTurnCompactionJob {
                        store: Arc::clone(&self.store),
                        model_client: Arc::clone(&self.model_client),
                        memory_store: self.memory_store.clone(),
                        registry: Arc::clone(&self.compacting_conversations),
                        config: config.clone(),
                        base_system_prompt: sources.base_system.system_prompt.clone(),
                        prepared: prepared.clone(),
                        reference_end_id: conversation.context_end_message_id.clone(),
                        mounted_palace_ids,
                        stored_outputs_count: sources.stored_outputs_count,
                        context_window: sources.local_window,
                        window_is_estimated: sources.window_is_estimated,
                        run_items_left_out: sources.run_items_left_out.to_vec(),
                        notice_sink: raw_sink,
                    },
                ) && output.context_overflow
                {
                    trace.record(
                        RunPhase::CompilingPrompt,
                        turn,
                        0,
                        0,
                        "compaction_after_silent_overflow",
                        Some(SILENT_OVERFLOW_CODE),
                        format!("context_tokens={left_behind}"),
                    );
                }
                return Ok(outcome);
            }

            reasoning_timer.on_content_or_tool_after_reasoning();

            // Record assistant tool-call turn in provider message history.
            input.extend(output.responses_output);
            self.record_tool_calls(&prepared, turn, &output.tool_calls, sink.as_ref());
            // Everything after here is new since the request the gateway measured.
            let items_since_request = input.len();

            if *prepared.cancel_rx.borrow() {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    None,
                    trace,
                    tracked_sink.as_ref(),
                );
            }

            let batch = self
                .execute_turn_tool_batch(
                    turn,
                    &output.tool_calls,
                    &mut loop_guard,
                    &prepared,
                    &mounted_palace_ids,
                    Arc::clone(&plugin_snapshot),
                    Arc::clone(&plugin_guard_policy),
                    Arc::clone(&grounding_ledger),
                    tainted_by_untrusted,
                    &untrusted_sources,
                    trace,
                    Arc::clone(&sink),
                )
                .await;

            let (executed_calls, mut loop_limit_tail) = match batch {
                TurnBatchSchedule::Executed {
                    results,
                    batch_tainted,
                } => {
                    if batch_tainted {
                        tainted_by_untrusted = true;
                    }
                    (results, None)
                }
                TurnBatchSchedule::LoopLimit {
                    err,
                    exceeded_idx,
                    executed_prefix,
                } => (executed_prefix, Some((err, exceeded_idx))),
            };

            let mut need_tool_refresh = false;
            let mut screenshots: Vec<String> = Vec::new();
            for executed in executed_calls {
                let tc = executed.tc;
                let step = executed.step;
                let tool_elapsed_ms = executed.elapsed_ms;
                let tool_text = match executed.outcome {
                    Ok(ToolExecOutcome::Cancelled(cancel_detail)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "cancelled",
                        );
                        let dur = reasoning_timer.finish();
                        return self.finalize_cancelled(
                            &prepared,
                            &total_content,
                            &total_reasoning,
                            dur,
                            cancel_detail.as_deref(),
                            trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::HandedOff(info)) => {
                        trace.record(
                            RunPhase::Completed,
                            turn,
                            0,
                            step,
                            "browser_handed_off",
                            None,
                            format!("space_id={} reason={}", info.space_id, info.reason),
                        );
                        if total_content.trim().is_empty() {
                            total_content = info.instructions;
                        } else {
                            total_content.push_str("\n\n");
                            total_content.push_str(&info.instructions);
                        }
                        let dur = reasoning_timer.finish();
                        return self.finalize_completed(
                            &prepared,
                            &compiled,
                            total_content,
                            total_reasoning,
                            dur,
                            total_reported_usage,
                            trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::PlanSubmitted(plan_md)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        trace.record(
                            RunPhase::Completed,
                            turn,
                            0,
                            step,
                            "plan_submitted",
                            None,
                            format!("tool={}", tc.name),
                        );
                        append_plan_markdown(&mut total_content, plan_md);
                        let dur = reasoning_timer.finish();
                        return self.finalize_completed(
                            &prepared,
                            &compiled,
                            total_content,
                            total_reasoning,
                            dur,
                            total_reported_usage,
                            trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::CapabilityGranted {
                        capability,
                        reason,
                        payload,
                    }) => {
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "capability_requested",
                            None,
                            format!("capability={capability:?} granted=true reason={reason}"),
                        );
                        need_tool_refresh = true;
                        payload
                    }
                    Ok(ToolExecOutcome::Screenshot {
                        output: shot_output,
                        image_data_url,
                        digest,
                    }) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_done",
                            None,
                            format!("tool={} duration_ms={tool_elapsed_ms}", tc.name),
                        );
                        if let Err(limit) = loop_guard.record_screenshot(digest) {
                            loop_limit_tail.get_or_insert((limit, output.tool_calls.len()));
                        }
                        screenshots.push(image_data_url);
                        shot_output
                    }
                    Ok(ToolExecOutcome::Output(raw)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        record_tool_untrusted_if_needed(
                            &self.untrusted_corpus,
                            &prepared.conversation_id,
                            &tc.name,
                            &raw,
                            &mut untrusted_sources,
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_done",
                            None,
                            format!("tool={} duration_ms={tool_elapsed_ms}", tc.name),
                        );
                        raw
                    }
                    Err(err @ AppError::ApprovalRejected(_)) => {
                        self.persist_partial_output(
                            &prepared.run_id,
                            &prepared.assistant_message_id,
                            &total_content,
                            &total_reasoning,
                            "approval_rejected",
                        );
                        trace.record(
                            RunPhase::Failed,
                            turn,
                            0,
                            step,
                            "approval_rejected",
                            Some(err.code()),
                            err.to_string(),
                        );
                        emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
                        emit_phase(
                            sink.as_ref(),
                            &prepared,
                            RunPhase::Failed,
                            Some(err.to_string()),
                        );
                        return Err(err);
                    }
                    Err(err) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "failed",
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_error",
                            Some(err.code()),
                            format!("tool={} error={}", tc.name, err.detail()),
                        );
                        log_app_error(
                            &prepared.run_id,
                            &prepared.conversation_id,
                            "tool_exec_error",
                            &err,
                        );
                        format!("Tool '{}' failed: {}", tc.name, err)
                    }
                };

                self.push_tool_output(
                    &prepared,
                    turn,
                    &tc.id,
                    tool_text,
                    &mut input,
                    sink.as_ref(),
                );
            }
            for image in screenshots {
                shown_images.push(input.len());
                input.push(json!({"role": "user", "content": [{"type": "input_image", "image_url": image}]}));
            }

            if let Some((loop_err, exceeded_idx)) = loop_limit_tail {
                return self
                    .run_loop_limit_wrap_up(
                        loop_err,
                        turn,
                        loop_guard.step,
                        config,
                        &compiled,
                        &mut input,
                        &output.tool_calls[exceeded_idx..],
                        total_content,
                        total_reasoning,
                        total_reported_usage,
                        &mut prepared,
                        &mut reasoning_timer,
                        &partial_buf,
                        has_bound_workspace,
                        &grounding_ledger,
                        trace,
                        tracked_sink.as_ref(),
                    )
                    .await;
            }

            if need_tool_refresh {
                tools = refresh_response_tools(
                    self.store.as_ref(),
                    self.browser.as_ref(),
                    self.computer.as_deref(),
                    self.ssh.as_ref(),
                    &prepared,
                    conversation,
                    preset,
                    has_offloaded_refs,
                    &mounted_palace_ids,
                    self.memory_store.is_some(),
                    allow_delegate,
                    self.plugin_host.is_some(),
                    plugin_snapshot.as_ref(),
                )
                .await;
                if let Some(turn) = &prepared.bot_turn {
                    turn.filter_tools(&mut tools);
                }
            }

            let _injected = drain_injected_into_messages(
                self,
                sink.as_ref(),
                &mut prepared,
                turn,
                None,
                &mut input,
                &mut tainted_by_untrusted,
                &mut untrusted_sources,
                trace,
            )?;

            let checked = self
                .compact_after_tool_batch(
                    &sources,
                    config,
                    &mut prepared,
                    output
                        .request_usages
                        .last()
                        .and_then(GatewayReportedUsage::context_tokens),
                    items_since_request,
                    output.context_overflow,
                    &mut prompt_len,
                    &mut input,
                    &mut shown_images,
                    &mut compiled,
                    &mut compaction_failed,
                    &mounted_palace_ids,
                    turn,
                    trace,
                    sink.as_ref(),
                )
                .await;
            match checked {
                Ok(MidRunCompaction::Continue) => {}
                Ok(MidRunCompaction::Cancelled) => {
                    let dur = reasoning_timer.finish();
                    return self.finalize_cancelled(
                        &prepared,
                        &total_content,
                        &total_reasoning,
                        dur,
                        None,
                        trace,
                        tracked_sink.as_ref(),
                    );
                }
                Err(err) => {
                    partial_buf.set(&total_content, &total_reasoning);
                    self.persist_partial_output(
                        &prepared.run_id,
                        &prepared.assistant_message_id,
                        &total_content,
                        &total_reasoning,
                        "compaction_error",
                    );
                    return Err(err);
                }
            }
        }
    }

    /// The check after a batch of tool results (CTX-TRIG-01): the last request's reported context
    /// plus an estimate of the items added since (pi `estimateContextTokens`), or the whole
    /// estimate when the gateway reported none. Past `kernel::should_compact`, older history is
    /// summarised and the prompt compiled again, keeping this run's own items after it.
    /// After a silent overflow (CTX-OVF-01) it compacts without the threshold check.
    #[allow(clippy::too_many_arguments)]
    async fn compact_after_tool_batch(
        &self,
        sources: &PromptSources<'_>,
        config: &GlobalConfig,
        prepared: &mut PreparedRun,
        last_request_context: Option<u32>,
        items_since_request: usize,
        silent_overflow: bool,
        prompt_len: &mut usize,
        input: &mut Vec<Value>,
        shown_images: &mut [usize],
        compiled: &mut CompiledPrompt,
        compaction_failed: &mut bool,
        mounted_palace_ids: &[String],
        turn: u32,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<MidRunCompaction> {
        if *compaction_failed {
            return Ok(MidRunCompaction::Continue);
        }
        let in_run_tokens = estimate_response_items_tokens(&input[*prompt_len..]);
        let context_tokens = match last_request_context {
            Some(reported) => reported.saturating_add(estimate_response_items_tokens(
                &input[items_since_request..],
            )),
            None => compiled
                .budget
                .total_context_tokens
                .saturating_add(in_run_tokens),
        }
        .saturating_sub(sources.reference_reserve);
        let threshold = config
            .compaction
            .threshold(&prepared.model_id, sources.local_window);
        // pi case 2: a silent overflow compacts whatever the threshold says.
        let overflow = silent_overflow && config.compaction.enabled;
        if !overflow
            && !kernel::should_compact(
                context_tokens,
                sources.local_window,
                &config.compaction,
                &prepared.model_id,
            )
        {
            return Ok(MidRunCompaction::Continue);
        }
        let (event, code) = if overflow {
            (
                "compaction_after_silent_overflow",
                Some(SILENT_OVERFLOW_CODE),
            )
        } else {
            ("compaction_threshold_after_tools", None)
        };
        trace.record(
            RunPhase::CompilingPrompt,
            turn,
            0,
            0,
            event,
            code,
            format!(
                "context_tokens={context_tokens} threshold={threshold} window={} in_run_tokens={in_run_tokens}",
                sources.local_window
            ),
        );
        let compacted = self
            .compact_run_context(
                sources,
                config,
                prepared,
                prompt_len,
                input,
                shown_images,
                compiled,
                mounted_palace_ids,
                turn,
                trace,
                sink,
            )
            .await?;
        match compacted {
            RunCompaction::Compacted => Ok(MidRunCompaction::Continue),
            RunCompaction::Cancelled => Ok(MidRunCompaction::Cancelled),
            RunCompaction::NotReduced(warning) => {
                *compaction_failed = true;
                tracing::warn!(
                    code = "CTX-016",
                    run_id = %prepared.run_id,
                    conversation_id = %prepared.conversation_id,
                    warning = %warning,
                    "Compaction after a batch of tool results did not reduce the context; continuing"
                );
                trace.record(
                    RunPhase::CompilingPrompt,
                    turn,
                    0,
                    0,
                    "compaction_failed_continuing",
                    Some("CTX-016"),
                    warning.clone(),
                );
                emit_error(sink, prepared, &warning, None, false);
                Ok(MidRunCompaction::Continue)
            }
        }
    }

    /// Summarises older history now and compiles the prompt again, keeping this run's own items
    /// after it (CTX-TRIG-01). The check after a tool batch and the overflow recovery
    /// (CTX-OVF-01) both compact through here.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn compact_run_context(
        &self,
        sources: &PromptSources<'_>,
        config: &GlobalConfig,
        prepared: &mut PreparedRun,
        prompt_len: &mut usize,
        input: &mut Vec<Value>,
        shown_images: &mut [usize],
        compiled: &mut CompiledPrompt,
        mounted_palace_ids: &[String],
        turn: u32,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunCompaction> {
        let in_run_tokens = estimate_response_items_tokens(&input[*prompt_len..]);
        emit_phase(
            sink,
            prepared,
            RunPhase::CompilingPrompt,
            Some(COMPACTING_STATUS_DETAIL.to_string()),
        );
        let read_epoch = self.store.context_epoch(&prepared.conversation_id)?;
        let mut cancel_rx = prepared.cancel_rx.clone();
        let report = compact_context(
            self.store.as_ref(),
            self.model_client.as_ref(),
            config,
            &sources.base_system.system_prompt,
            &prepared.conversation_id,
            sources.history_nodes,
            sources.stored_outputs_count,
            sources.local_window,
            sources.window_is_estimated,
            in_run_tokens,
            &mut cancel_rx,
        )
        .await?;
        if report.cancelled {
            return Ok(RunCompaction::Cancelled);
        }
        if let Some(warning) = report.warning {
            return Ok(RunCompaction::NotReduced(warning));
        }
        let saved: u32 = report
            .segments_created
            .iter()
            .fold(0_u32, |acc, s| acc.saturating_add(s.saved_tokens));
        trace.record(
            RunPhase::CompilingPrompt,
            turn,
            0,
            0,
            "context_compacted_after_tools",
            None,
            format!(
                "segments={} saved_tokens={saved}",
                report.segments_created.len()
            ),
        );
        maybe_auto_distill_level4_after_compaction(
            mounted_palace_ids,
            self.memory_store.as_ref(),
            sources.history_nodes,
            &report.segments_created,
            prepared,
            trace,
            sink,
        )
        .await;
        let segments = self
            .store
            .list_compaction_segments(&prepared.conversation_id)?;
        let reported = self.store.reported_context(&prepared.conversation_id)?;
        prepared.context_epoch =
            self.compiled_context_epoch(prepared, read_epoch, report.segments_created.len())?;
        *compiled = compile_prompt_with_base_system(
            sources.base_system,
            compile_side_reference(sources.reference_nodes),
            sources.prompt_nodes,
            &segments,
            sources.recalled_memories,
            sources.project_context_block,
            sources.stored_outputs_count,
            sources.context_window,
            sources.window_is_estimated,
            &reported,
            sources.run_items,
        );
        let own_items = input.split_off(*prompt_len);
        *input = response_input(compiled);
        let new_len = input.len();
        for index in shown_images.iter_mut() {
            *index = *index - *prompt_len + new_len;
        }
        *prompt_len = new_len;
        input.extend(own_items);
        Ok(RunCompaction::Compacted)
    }
}
