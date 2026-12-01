use std::any::Any;
use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::watch;

use kernel::{
    AppError, AppResult, ConversationTreeView, EventSink, GatewayReportedUsage, GlobalConfig,
    RunDonePayload, RunEvent, RunPhase, ModelCalibration, ModelSpec, ToolCallRequest,
};

use crate::context::compact_conversation_with_model as run_model_compaction;
use crate::guard::grounding::RunGroundingLedger;

use crate::prompt::CompiledPrompt;
use crate::run::events::{
    combine_turn_text, emit_error, emit_phase, ReasoningTimer, RunTraceRecorder,
};
use crate::run::protocol_helpers::compute_token_usage;
use crate::run::runner::{RunEngine, PreparedRun, RunOutcome};
use crate::run::workspace_hooks::{evaluate_run_grounding, sync_ledger_to_workflow_state};

/// Shared partial output buffer allowing the outer panic recovery handler (H1/H2)
/// to persist any already-generated text/reasoning even if an unexpected panic unwinds.
#[derive(Clone, Default)]
pub(crate) struct PartialOutputBuffer {
    inner: Arc<Mutex<(String, String)>>,
}

impl PartialOutputBuffer {
    pub(crate) fn set(&self, content: &str, reasoning: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.0.clear();
            guard.0.push_str(content);
            guard.1.clear();
            guard.1.push_str(reasoning);
        }
    }

    pub(crate) fn snapshot(&self) -> (String, String) {
        match self.inner.lock() {
            Ok(guard) => (guard.0.clone(), guard.1.clone()),
            Err(poisoned) => {
                let guard = poisoned.into_inner();
                (guard.0.clone(), guard.1.clone())
            }
        }
    }
}

/// Polls an inner future inside `std::panic::catch_unwind` so unexpected panics inside
/// run execution never abort silently without recording a trace and terminal failure (H1).
pub(crate) struct CatchUnwindFuture<F> {
    inner: F,
}

impl<F> CatchUnwindFuture<F> {
    pub(crate) fn new(inner: F) -> Self {
        Self { inner }
    }
}

impl<F: Future> Future for CatchUnwindFuture<F> {
    type Output = Result<F::Output, String>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: `CatchUnwindFuture` only projects pin structurally to `self.inner`.
        let inner = unsafe { self.map_unchecked_mut(|s| &mut s.inner) };
        match catch_unwind(AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(Poll::Ready(val)) => Poll::Ready(Ok(val)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(extract_panic_message(payload))),
        }
    }
}

fn extract_panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_string()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "Unknown panic payload".to_string()
    }
}

impl RunEngine {
    pub(crate) fn persist_partial_output(
        &self,
        run_id: &str,
        assistant_message_id: &str,
        content: &str,
        reasoning: &str,
        context_label: &str,
    ) {
        if content.is_empty() && reasoning.is_empty() {
            return;
        }
        let reasoning_opt = (!reasoning.is_empty()).then_some(reasoning);
        if let Err(save_err) = self.store.update_message_content_and_usage(
            assistant_message_id,
            content,
            reasoning_opt,
            None,
        ) {
            tracing::warn!(
                code = "RUN-012",
                run_id = %run_id,
                context = %context_label,
                error = %save_err,
                "Failed to persist partial assistant output"
            );
        }
    }

    /// Deletes the placeholder assistant node when a run fails or is cancelled with zero
    /// received content and zero reasoning (Card 1.5 / M4). Preserves any non-empty partial text.
    pub(crate) fn cleanup_empty_assistant_if_needed(
        &self,
        run_id: &str,
        assistant_message_id: &str,
        content: &str,
        reasoning: &str,
        context_label: &str,
    ) {
        if !content.trim().is_empty() || !reasoning.trim().is_empty() {
            self.persist_partial_output(
                run_id,
                assistant_message_id,
                content,
                reasoning,
                context_label,
            );
            return;
        }
        let persisted_has_text = match self.store.get_message_node(assistant_message_id) {
            Ok(node) => {
                !node.content.trim().is_empty()
                    || node
                        .reasoning
                        .as_deref()
                        .is_some_and(|r| !r.trim().is_empty())
            }
            Err(AppError::NotFound(_)) => return,
            Err(err) => {
                tracing::warn!(
                    code = "RUN-019",
                    run_id = %run_id,
                    message_id = %assistant_message_id,
                    context = %context_label,
                    error = %err,
                    "Failed to inspect assistant placeholder before empty cleanup"
                );
                return;
            }
        };
        if persisted_has_text {
            return;
        }
        if let Err(del_err) = self.store.delete_message_node(assistant_message_id) {
            tracing::warn!(
                code = "RUN-019",
                run_id = %run_id,
                message_id = %assistant_message_id,
                context = %context_label,
                error = %del_err,
                "Failed to delete empty assistant placeholder after failed/cancelled run"
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finalize_cancelled(
        &self,
        prepared: &PreparedRun,
        partial_content: &str,
        partial_reasoning: &str,
        reasoning_duration_ms: Option<u64>,
        detail: Option<&str>,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let reasoning_opt = (!partial_reasoning.is_empty()).then_some(partial_reasoning);
        let is_empty_reply =
            partial_content.trim().is_empty() && partial_reasoning.trim().is_empty();
        if is_empty_reply {
            self.cleanup_empty_assistant_if_needed(
                &prepared.run_id,
                &prepared.assistant_message_id,
                partial_content,
                partial_reasoning,
                "run_cancelled_empty",
            );
        } else {
            self.store.update_message_content_and_usage(
                &prepared.assistant_message_id,
                partial_content,
                reasoning_opt,
                None,
            )?;
            if reasoning_duration_ms.is_some() {
                self.store.update_message_reasoning_duration(
                    &prepared.assistant_message_id,
                    reasoning_duration_ms,
                )?;
            }
        }
        let balance_usd = self.store.get_config()?.balance_usd;
        let cancel_msg = detail
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Generation cancelled by user");
        trace.record(
            RunPhase::Cancelled,
            0,
            0,
            0,
            "run_cancelled",
            None,
            cancel_msg,
        );
        emit_phase(
            sink,
            prepared,
            RunPhase::Cancelled,
            Some(cancel_msg.to_string()),
        );
        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content: partial_content.to_string(),
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: true,
            usage: None,
            balance_usd,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finalize_completed(
        &self,
        prepared: &PreparedRun,
        compiled: &CompiledPrompt,
        model_spec: Option<&ModelSpec>,
        content: String,
        reasoning: String,
        reasoning_duration_ms: Option<u64>,
        reported_usage: GatewayReportedUsage,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        self.finalize_completed_with_grounding(
            prepared,
            compiled,
            model_spec,
            content,
            reasoning,
            reasoning_duration_ms,
            reported_usage,
            Vec::new(),
            trace,
            sink,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finalize_completed_with_grounding(
        &self,
        prepared: &PreparedRun,
        compiled: &CompiledPrompt,
        model_spec: Option<&ModelSpec>,
        content: String,
        reasoning: String,
        reasoning_duration_ms: Option<u64>,
        reported_usage: GatewayReportedUsage,
        grounding_warnings: Vec<String>,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let usage = compute_token_usage(
            compiled.budget.total_context_tokens,
            &content,
            &reasoning,
            reported_usage,
            model_spec,
        );
        let reasoning_opt = (!reasoning.is_empty()).then_some(reasoning.as_str());

        self.store.update_message_content_and_usage(
            &prepared.assistant_message_id,
            &content,
            reasoning_opt,
            Some(&usage),
        )?;
        if reasoning_duration_ms.is_some() {
            self.store.update_message_reasoning_duration(
                &prepared.assistant_message_id,
                reasoning_duration_ms,
            )?;
        }
        let balance_usd = self.store.deduct_balance(usage.cost_usd)?;
        self.record_prompt_token_calibration(
            &prepared.model_id,
            compiled.budget.total_context_tokens,
            compiled.budget.calibration_factor,
            reported_usage.prompt_tokens,
        );
        let mut budget = self.store.get_token_budget(&prepared.conversation_id)?;
        // Preserve compiled-turn L1/L3/project_context/RAG token counts that SQLite alone cannot see (M20 §1).
        if compiled.budget.system_protocol_tokens > budget.system_protocol_tokens
            || compiled.budget.skill_tokens > budget.skill_tokens
            || compiled.budget.summary_tokens > budget.summary_tokens
            || compiled.budget.rag_tokens > budget.rag_tokens
        {
            budget.system_protocol_tokens =
                budget.system_protocol_tokens.max(compiled.budget.system_protocol_tokens);
            budget.skill_tokens = budget.skill_tokens.max(compiled.budget.skill_tokens);
            budget.summary_tokens = budget.summary_tokens.max(compiled.budget.summary_tokens);
            budget.rag_tokens = budget.rag_tokens.max(compiled.budget.rag_tokens);
            let rag_u32 = match u32::try_from(budget.rag_tokens) {
                Ok(v) => v,
                Err(_) => u32::MAX,
            };
            let raw_total = budget
                .system_protocol_tokens
                .saturating_add(budget.global_rules_tokens)
                .saturating_add(budget.skill_tokens)
                .saturating_add(budget.summary_tokens)
                .saturating_add(budget.history_tokens)
                .saturating_add(rag_u32);
            let calibrated = if (budget.calibration_factor - 1.0).abs() > 0.005 {
                ((raw_total as f64) * budget.calibration_factor)
                    .round()
                    .max(0.0) as u32
            } else {
                raw_total
            };
            budget.total_context_tokens = calibrated;
            budget.utilization_pct = if budget.context_window > 0 {
                let pct = (calibrated as f64 / budget.context_window as f64) * 100.0;
                (pct * 100.0).round() / 100.0
            } else {
                0.0
            };
        }

        trace.record(
            RunPhase::Completed,
            0,
            0,
            0,
            "run_completed",
            None,
            format!(
                "prompt_tokens={} completion_tokens={} total_tokens={}",
                usage.prompt_tokens, usage.completion_tokens, usage.total_tokens
            ),
        );
        emit_phase(sink, prepared, RunPhase::Completed, None);
        sink.emit(RunEvent::Done(RunDonePayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            usage: usage.clone(),
            balance_usd,
            budget,
            reasoning_duration_ms,
            grounding_warnings,
            seq: None,
            terminal: true,
        }));

        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content,
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: false,
            usage: Some(usage),
            balance_usd,
        })
    }

    /// Updates per-model token calibration using actual gateway-reported `prompt_tokens`
    /// compared against the uncalibrated local estimate (Section 6.5 / C-02).
    pub(crate) fn record_prompt_token_calibration(
        &self,
        model_id: &str,
        compiled_total_tokens: u32,
        applied_factor: f64,
        reported_prompt_tokens: Option<u32>,
    ) {
        let Some(actual) = reported_prompt_tokens.filter(|&p| p > 0) else {
            return;
        };
        if compiled_total_tokens == 0 || !applied_factor.is_finite() || applied_factor <= 0.0 {
            return;
        }
        let uncalibrated_estimate = (compiled_total_tokens as f64) / applied_factor;
        if uncalibrated_estimate <= 0.0 {
            return;
        }
        let sample = ((actual as f64) / uncalibrated_estimate).clamp(0.25, 4.0);
        let updated = match self.store.get_model_calibration(model_id) {
            Ok(Some(prev)) => {
                let n = prev.sample_count.min(9) as f64;
                let blended = if prev.sample_count < 10 {
                    ((prev.factor * n) + sample) / (n + 1.0)
                } else {
                    prev.factor * 0.8 + sample * 0.2
                };
                ModelCalibration {
                    model_id: model_id.to_string(),
                    factor: blended.clamp(0.25, 4.0),
                    sample_count: prev.sample_count.saturating_add(1),
                    updated_at: Utc::now().to_rfc3339(),
                }
            }
            Ok(None) => ModelCalibration {
                model_id: model_id.to_string(),
                factor: sample,
                sample_count: 1,
                updated_at: Utc::now().to_rfc3339(),
            },
            Err(err) => {
                tracing::warn!(
                    code = "CTX-010",
                    model_id = %model_id,
                    error = %err,
                    "Failed to load model token calibration before update"
                );
                return;
            }
        };
        if let Err(err) = self.store.upsert_model_calibration(&updated) {
            tracing::warn!(
                code = "CTX-011",
                model_id = %model_id,
                error = %err,
                "Failed to persist model token calibration"
            );
        }
    }

    /// Runs manual model-backed compaction for `conversation_id` and returns the refreshed
    /// `ConversationTreeView` with updated `TokenBudget` (`T-07`).
    pub async fn compact_conversation_with_model(
        &self,
        conversation_id: &str,
    ) -> AppResult<ConversationTreeView> {
        let (_tx, mut cancel_rx) = watch::channel(false);
        run_model_compaction(
            self.store.as_ref(),
            self.model_client.as_ref(),
            conversation_id,
            &mut cancel_rx,
        )
        .await?;
        self.store.get_tree_view(conversation_id)
    }

    /// Handles `AppError::LoopBroken` (max steps, repeat signature, or max duration) by
    /// persisting all accumulated progress and performing one tool-less wrap-up call so
    /// the model can summarize verified results and explain the limit reached (R-02).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn run_loop_limit_wrap_up(
        &self,
        loop_err: AppError,
        turn: u32,
        step: u32,
        is_claude: bool,
        config: &GlobalConfig,
        compiled: &CompiledPrompt,
        model_spec: &ModelSpec,
        openai_messages: &mut Vec<Value>,
        claude_system: &str,
        claude_messages: &mut Vec<Value>,
        claude_tool_results: &mut Vec<Value>,
        remaining_tool_calls: &[ToolCallRequest],
        mut total_content: String,
        mut total_reasoning: String,
        mut total_reported_usage: GatewayReportedUsage,
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        partial_buf: &PartialOutputBuffer,
        has_bound_workspace: bool,
        grounding_ledger: &Arc<Mutex<RunGroundingLedger>>,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let reason = loop_err.to_string();
        self.persist_partial_output(
            &prepared.run_id,
            &prepared.assistant_message_id,
            &total_content,
            &total_reasoning,
            "loop_limit_before_wrap_up",
        );
        partial_buf.set(&total_content, &total_reasoning);

        trace.record(
            RunPhase::Streaming,
            turn,
            0,
            step,
            "loop_limit_wrap_up",
            Some(loop_err.code()),
            format!("Entering tool-less wrap-up: {reason}"),
        );

        let notice = format!("Tool execution stopped because the run limit was reached: {reason}");
        for tc in remaining_tool_calls {
            if is_claude {
                claude_tool_results.push(json!({
                    "type": "tool_result",
                    "tool_use_id": tc.id,
                    "content": notice,
                    "is_error": true,
                }));
            } else {
                openai_messages.push(json!({
                    "role": "tool",
                    "tool_call_id": tc.id,
                    "content": notice,
                }));
            }
        }

        let wrap_up_instruction = format!(
            "[SYSTEM NOTICE] {reason}. Tool calls are now disabled for this run. \
Provide a concise final wrap-up summarizing what was verified so far, explicitly stating that the execution limit was reached, and suggesting concrete next steps."
        );
        if is_claude {
            claude_tool_results.push(json!({
                "type": "text",
                "text": wrap_up_instruction,
            }));
            claude_messages.push(json!({
                "role": "user",
                "content": std::mem::take(claude_tool_results),
            }));
        } else {
            openai_messages.push(json!({
                "role": "user",
                "content": wrap_up_instruction,
            }));
        }

        let wrap_up_turn = turn.saturating_add(1);
        match self
            .stream_turn_with_retry(
                wrap_up_turn,
                is_claude,
                config,
                openai_messages,
                &[],
                claude_system,
                claude_messages,
                &[],
                0,
                prepared,
                reasoning_timer,
                trace,
                sink,
            )
            .await
        {
            Ok(out) => {
                total_reported_usage.accumulate(out.reported_usage);
                if !out.reasoning.is_empty() {
                    total_reasoning.push_str(&out.reasoning);
                }
                if !out.content.is_empty() {
                    if !total_content.is_empty() && !total_content.ends_with('\n') {
                        total_content.push_str("\n\n");
                    }
                    total_content.push_str(&out.content);
                }
                partial_buf.set(&total_content, &total_reasoning);

                if out.cancelled {
                    let dur = reasoning_timer.finish();
                    return self.finalize_cancelled(
                        prepared,
                        &total_content,
                        &total_reasoning,
                        dur,
                        None,
                        trace,
                        sink,
                    );
                }

                let dur = reasoning_timer.finish();
                let (grounding_warnings, _) =
                    evaluate_run_grounding(&total_content, grounding_ledger, false, true);
                sync_ledger_to_workflow_state(
                    self.store.as_ref(),
                    &prepared.conversation_id,
                    has_bound_workspace,
                    grounding_ledger,
                    &grounding_warnings,
                );
                self.finalize_completed_with_grounding(
                    prepared,
                    compiled,
                    Some(model_spec),
                    total_content,
                    total_reasoning,
                    dur,
                    total_reported_usage,
                    grounding_warnings,
                    trace,
                    sink,
                )
            }
            Err((_wrap_err, partial_content, partial_reasoning)) => {
                let combined_content = combine_turn_text(&total_content, &partial_content);
                let combined_reasoning = combine_turn_text(&total_reasoning, &partial_reasoning);
                self.persist_partial_output(
                    &prepared.run_id,
                    &prepared.assistant_message_id,
                    &combined_content,
                    &combined_reasoning,
                    "loop_limit_wrap_up_failed",
                );
                trace.record(
                    RunPhase::Failed,
                    wrap_up_turn,
                    0,
                    step,
                    "loop_broken",
                    Some(loop_err.code()),
                    reason.clone(),
                );
                emit_error(sink, prepared, &reason, None, true);
                emit_phase(sink, prepared, RunPhase::Failed, Some(reason));
                Err(loop_err)
            }
        }
    }
}
