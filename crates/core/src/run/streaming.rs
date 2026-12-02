use std::sync::Mutex;
use std::time::Instant;

use serde_json::Value;
use tracing::Instrument;

use kernel::{
    attempt_span, AppError, ErrorClass, EventSink, GatewayReportedUsage, GlobalConfig,
    ModelStreamRequest, RunEvent, RunPhase, StreamAttemptOutput, CONTEXT_OVERFLOW_CODE,
};

use crate::run::concurrency::{is_rate_limit_error, CONCURRENCY_RECOVERY_SUCCESS_STREAK};
use crate::run::events::{
    emit_app_error, emit_attempt_reset, emit_delta_pair, emit_error, emit_phase, log_app_error,
    ReasoningTimer, RunTraceRecorder,
};
use crate::run::limits::{compute_retry_backoff, runtime_jitter_seed, DEFAULT_RETRY_MAX_BACKOFF};
use crate::run::runner::{PreparedRun, RunEngine};

pub use crate::run::limits::MAX_SELF_HEAL_RETRIES;

impl RunEngine {
    /// The context epoch a run's requests are stamped with (CTX-ACCT-01). `read_epoch` was read
    /// before the history; the run's own pre-request compaction raised it once per saved
    /// segment. Any other change in between (a mute, a restore, the previous run's post-turn
    /// compaction) means the compiled prompt may predate it, so the request keeps `read_epoch`
    /// and its usage is already stale: the count stays an estimate, which the budget drawer says.
    pub(crate) fn compiled_context_epoch(
        &self,
        prepared: &PreparedRun,
        read_epoch: i64,
        own_compactions: usize,
    ) -> kernel::AppResult<Option<i64>> {
        if !prepared.sends_conversation_context() {
            return Ok(None);
        }
        let now = self.store.context_epoch(&prepared.conversation_id)?;
        let own = i64::try_from(own_compactions).unwrap_or(i64::MAX);
        if now == read_epoch.saturating_add(own) {
            return Ok(Some(now));
        }
        tracing::info!(
            run_id = %prepared.run_id,
            read_epoch,
            now,
            "The context changed while this prompt was assembled; this reply's usage will not anchor the context count"
        );
        Ok(Some(read_epoch))
    }

    /// Records the gateway usage of each finished request when it sent the conversation's
    /// context, one row per request, so the next count starts from the last one (CTX-ACCT-01). A
    /// reply continued after the output limit took several requests that each resent the whole
    /// context; their sum would count it once per request. A failed write is logged and shown:
    /// the count then stays an estimate until a later reply is recorded. Each row carries the
    /// epoch the prompt was compiled from, so a context edit made while it streamed makes it stale.
    fn record_context_request_usage(
        &self,
        prepared: &PreparedRun,
        output: &StreamAttemptOutput,
        sink: &dyn EventSink,
    ) {
        let Some(context_epoch) = prepared.context_epoch else {
            return;
        };
        for usage in &output.request_usages {
            if usage.context_tokens().is_none() {
                tracing::info!(
                    run_id = %prepared.run_id,
                    "Gateway reported no usage for this request; the context count stays an estimate"
                );
            }
            if let Err(err) = self.store.record_request_usage(
                &prepared.conversation_id,
                &prepared.run_id,
                &prepared.assistant_message_id,
                context_epoch,
                usage,
                output.prompt_cache_key,
            ) {
                tracing::warn!(
                    code = "CTX-014",
                    run_id = %prepared.run_id,
                    error = %err,
                    "Recording the request's gateway usage failed; the context count stays an estimate"
                );
                emit_error(
                    sink,
                    prepared,
                    &format!(
                        "Could not record this reply's token usage ({err}); the context count is an estimate until the next reply."
                    ),
                    None,
                    false,
                );
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn stream_turn_with_retry(
        &self,
        turn: u32,
        config: &GlobalConfig,
        gateway_window: Option<u32>,
        instructions: &str,
        input: &[Value],
        tools: &[Value],
        max_retries: u32,
        defer_overflow: bool,
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        let timer_cell = Mutex::new(std::mem::take(reasoning_timer));

        let result = self
            .stream_turn_loop(
                turn,
                config,
                gateway_window,
                instructions,
                input,
                tools,
                max_retries,
                defer_overflow,
                prepared,
                &timer_cell,
                trace,
                sink,
            )
            .await;

        if let Ok(inner) = timer_cell.into_inner() {
            *reasoning_timer = inner;
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_turn_loop(
        &self,
        turn: u32,
        config: &GlobalConfig,
        gateway_window: Option<u32>,
        instructions: &str,
        input: &[Value],
        tools: &[Value],
        max_retries: u32,
        defer_overflow: bool,
        prepared: &mut PreparedRun,
        reasoning_timer: &Mutex<ReasoningTimer>,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        let pending_inputs = std::mem::take(&mut prepared.pending_user_inputs);
        for attempt in 0..=max_retries {
            if *prepared.cancel_rx.borrow() {
                return Ok(StreamAttemptOutput {
                    content: String::new(),
                    reasoning: String::new(),
                    tool_calls: Vec::new(),
                    reported_usage: GatewayReportedUsage::default(),
                    request_usages: Vec::new(),
                    cancelled: true,
                    output_limited: false,
                    responses_output: Vec::new(),
                    context_overflow: false,
                    prompt_cache_key: kernel::PromptCacheKey::NotSent,
                });
            }

            let detail = if attempt == 0 {
                format!("Streaming from {}", prepared.model_id)
            } else {
                format!(
                    "Streaming from {} (retry {attempt}/{max_retries})",
                    prepared.model_id
                )
            };
            trace.record(
                RunPhase::Streaming,
                turn,
                attempt,
                0,
                "attempt_start",
                None,
                detail.clone(),
            );
            emit_phase(sink, prepared, RunPhase::Streaming, Some(detail));

            let prepared_snapshot = prepared.clone();
            let on_notice = |code, warning: &'static str| {
                let error = AppError::coded(code, ErrorClass::Transient, warning)
                    .with_module(module_path!());
                trace.record(
                    RunPhase::Streaming,
                    turn,
                    attempt,
                    0,
                    "responses_transport_notice",
                    Some(code),
                    warning.to_owned(),
                );
                emit_app_error(sink, &prepared_snapshot, &error, error.class(), None, false);
            };
            let on_accepted = || {
                if self.store.confirm_run_inputs(
                    &prepared_snapshot.run_id,
                    &prepared_snapshot.assistant_message_id,
                    &pending_inputs,
                )? {
                    crate::run::queue_dispatcher::emit_queue_snapshot(
                        self,
                        &prepared_snapshot.conversation_id,
                        sink,
                    );
                }
                Ok(())
            };
            let req = ModelStreamRequest {
                on_accepted: (!pending_inputs.is_empty()).then_some(&on_accepted),
                directory_wait: std::mem::take(&mut prepared.directory_wait),
                on_notice: Some(&on_notice),
                config,
                model: &prepared_snapshot.model_id,
                instructions,
                input: input.into(),
                tools,
                reasoning_effort: prepared.reasoning_effort,
                // pi `prompt_cache_key = sessionId`: only requests that send this conversation's
                // own context share its prefix, so sub-runs and synthesis send no key.
                prompt_cache_key: prepared_snapshot
                    .sends_conversation_context()
                    .then_some(prepared_snapshot.conversation_id.as_str()),
            };

            let on_parsed = |reasoning: &str, content: &str| {
                emit_delta_pair(
                    reasoning,
                    content,
                    reasoning_timer,
                    &prepared_snapshot,
                    sink,
                );
            };

            let span = attempt_span(&prepared.run_id, turn, attempt);
            let started_at = Instant::now();
            let attempt_result = self
                .model_client
                .stream_turn(req, &mut prepared.cancel_rx, &on_parsed)
                .instrument(span.clone())
                .await;
            let elapsed_ms = started_at.elapsed().as_millis() as u64;
            span.record("duration_ms", elapsed_ms);

            match attempt_result {
                Ok(output) => {
                    if !output.cancelled {
                        let (prev_cap, next_cap) = self
                            .concurrency
                            .on_success_for_gateway(&config.gateway_base_url);
                        if next_cap > prev_cap {
                            trace.record(
                                RunPhase::Streaming,
                                turn,
                                attempt,
                                0,
                                "concurrency_recovered",
                                None,
                                format!(
                                    "Recovered tool concurrency cap from {prev_cap} to {next_cap} after {CONCURRENCY_RECOVERY_SUCCESS_STREAK} consecutive successes"
                                ),
                            );
                        }
                    }
                    trace.record(
                        RunPhase::Streaming,
                        turn,
                        attempt,
                        0,
                        "attempt_done",
                        None,
                        format!(
                            "model={} tool_calls={} cancelled={} duration_ms={elapsed_ms}",
                            prepared.model_id,
                            output.tool_calls.len(),
                            output.cancelled
                        ),
                    );
                    if let Some(total) = output.reported_usage.total_tokens {
                        trace.record_completion_metric(
                            "stream_turn_ok",
                            match u32::try_from(elapsed_ms) {
                                Ok(ms) => ms,
                                Err(_) => u32::MAX,
                            },
                            total,
                        );
                    }
                    if !output.cancelled {
                        let window = gateway_window.filter(|window| *window > 0);
                        let compaction_threshold =
                            window.filter(|_| config.compaction.enabled).map(|window| {
                                u64::from(config.compaction.threshold(&prepared.model_id, window))
                            });
                        let usage_payload = self.usage_tracker.record_turn_usage(
                            prepared,
                            turn,
                            output.reported_usage,
                            prepared.context_epoch.and(output.request_usages.last()),
                            window.map(u64::from),
                            compaction_threshold,
                        );
                        sink.emit(RunEvent::UsageUpdate(usage_payload));
                        self.record_context_request_usage(prepared, &output, sink);
                    }
                    if output.context_overflow {
                        report_silent_overflow(
                            prepared,
                            &output,
                            gateway_window,
                            turn,
                            trace,
                            sink,
                        );
                    }
                    return Ok(output);
                }
                Err(attempt_err) => {
                    let err_code = attempt_err.error.code().to_string();
                    span.record("error_code", err_code.as_str());
                    if is_rate_limit_error(&attempt_err.error.to_string()) {
                        let (prev_cap, next_cap) = self
                            .concurrency
                            .on_rate_limit_for_gateway(&config.gateway_base_url);
                        if next_cap < prev_cap {
                            trace.record(
                                RunPhase::SelfHealing,
                                turn,
                                attempt,
                                0,
                                "concurrency_throttled",
                                Some(&err_code),
                                format!(
                                    "Rate limit detected; reduced tool concurrency cap from {prev_cap} to {next_cap}"
                                ),
                            );
                        }
                    }
                    log_app_error(
                        &prepared.run_id,
                        &prepared.conversation_id,
                        "stream_attempt_failed",
                        &attempt_err.error,
                    );

                    if attempt_err.retryable && attempt < max_retries {
                        let next_attempt = attempt + 1;
                        let backoff = compute_retry_backoff(
                            next_attempt,
                            attempt_err.retry_after,
                            self.retry_base_backoff,
                            DEFAULT_RETRY_MAX_BACKOFF,
                            runtime_jitter_seed(&prepared.run_id, turn, next_attempt),
                        );
                        let heal_summary = format!(
                            "Transient gateway error ({}); retrying {next_attempt}/{max_retries} in {}ms",
                            attempt_err.error,
                            backoff.as_millis()
                        );
                        trace.record(
                            RunPhase::SelfHealing,
                            turn,
                            attempt,
                            0,
                            "attempt_retry",
                            Some(&err_code),
                            heal_summary.clone(),
                        );
                        emit_attempt_reset(sink, prepared, turn, next_attempt);
                        emit_phase(sink, prepared, RunPhase::SelfHealing, Some(heal_summary));
                        emit_app_error(
                            sink,
                            prepared,
                            &attempt_err.error,
                            attempt_err.error.class(),
                            Some(next_attempt),
                            false,
                        );

                        tokio::select! {
                                biased;
                                _ = prepared.cancel_rx.changed() => {
                                    if *prepared.cancel_rx.borrow() {
                                        return Ok(StreamAttemptOutput {
                                            content: attempt_err.partial_content,
                                            reasoning: attempt_err.partial_reasoning,
                                            tool_calls: Vec::new(),
                                            reported_usage: GatewayReportedUsage::default(),
                                            request_usages: Vec::new(),
                                            cancelled: true,
                                            output_limited: false,
                                            responses_output: Vec::new(),
                                            context_overflow: false,
                        prompt_cache_key: kernel::PromptCacheKey::NotSent,
                                        });
                                    }
                                }
                                _ = tokio::time::sleep(backoff) => {}
                            }
                        continue;
                    }

                    // CTX-OVF-01: an overflow before any output goes back to the agent loop,
                    // which compacts once and retries once, or reports the failure itself.
                    if defer_overflow
                        && attempt_err.error.code() == CONTEXT_OVERFLOW_CODE
                        && attempt_err.partial_content.is_empty()
                        && attempt_err.partial_reasoning.is_empty()
                    {
                        trace.record(
                            RunPhase::Streaming,
                            turn,
                            attempt,
                            0,
                            "context_overflow",
                            Some(CONTEXT_OVERFLOW_CODE),
                            attempt_err.error.to_string(),
                        );
                        return Err((attempt_err.error, String::new(), String::new()));
                    }
                    // The gateway's own verdict (e.g. 401 is user-fixable) outranks the generic
                    // transport error class, so whole-run retries see an honest classification.
                    let class = attempt_err
                        .upstream_response_class
                        .unwrap_or_else(|| attempt_err.error.class());
                    report_stream_failure(
                        trace,
                        sink,
                        prepared,
                        turn,
                        attempt,
                        &attempt_err.error,
                        class,
                        elapsed_ms,
                    );
                    return Err((
                        attempt_err.error,
                        attempt_err.partial_content,
                        attempt_err.partial_reasoning,
                    ));
                }
            }
        }

        let fallback_err = AppError::coded(
            "NET-099",
            ErrorClass::Transient,
            "Retry loop terminated unexpectedly",
        )
        .with_module(module_path!());
        trace.record_error(
            RunPhase::Failed,
            turn,
            max_retries,
            0,
            "attempt_failed",
            &fallback_err,
            0,
            0,
        );
        emit_app_error(
            sink,
            prepared,
            &fallback_err,
            fallback_err.class(),
            None,
            true,
        );
        emit_phase(
            sink,
            prepared,
            RunPhase::Failed,
            Some(fallback_err.to_string()),
        );
        Err((fallback_err, String::new(), String::new()))
    }
}

/// Records, shows and ends the run on a failed model request: the failure in the trace, a
/// terminal error event, and the failed phase. The one place a request failure is reported.
#[allow(clippy::too_many_arguments)]
pub(crate) fn report_stream_failure(
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    turn: u32,
    attempt: u32,
    error: &AppError,
    class: ErrorClass,
    elapsed_ms: u64,
) {
    trace.record_error(
        RunPhase::Failed,
        turn,
        attempt,
        0,
        "attempt_failed",
        error,
        u32::try_from(elapsed_ms).unwrap_or(u32::MAX),
        0,
    );
    let retry_opt = (attempt > 0).then_some(attempt);
    emit_app_error(sink, prepared, error, class, retry_opt, true);
    emit_phase(sink, prepared, RunPhase::Failed, Some(error.to_string()));
}

/// The code of a silent overflow: its notice, its trace entry, and the compaction it causes.
pub(crate) const SILENT_OVERFLOW_CODE: &str = "CTX-021";

/// pi's silent overflow: the gateway answered a request whose reported input is larger than the
/// model's window. The reply is kept and not retried; the user is told that part of the context
/// may have been dropped (`CTX-021`). A root run then compacts for the overflow whatever the
/// threshold says (pi `_runAutoCompaction("overflow", false)`): after the tool batch, or after
/// the run when the reply was its last.
fn report_silent_overflow(
    prepared: &PreparedRun,
    output: &StreamAttemptOutput,
    gateway_window: Option<u32>,
    turn: u32,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    let input = output
        .request_usages
        .last()
        .and_then(|usage| usage.prompt_tokens);
    let figures = match (input, gateway_window) {
        (Some(input), Some(window)) => format!(
            "{input} input tokens for this request, more than the model's window of {window}"
        ),
        _ => "more input tokens for this request than the model's window holds".to_string(),
    };
    let notice = AppError::coded(
        SILENT_OVERFLOW_CODE,
        ErrorClass::Transient,
        format!(
            "The gateway reported {figures}; part of the context may have been left out of this reply."
        ),
    )
    .with_module(module_path!());
    tracing::warn!(
        code = SILENT_OVERFLOW_CODE,
        run_id = %prepared.run_id,
        input = ?input,
        window = ?gateway_window,
        "Silent context overflow: the reported input exceeds the model's window"
    );
    trace.record(
        RunPhase::Streaming,
        turn,
        0,
        0,
        "silent_context_overflow",
        Some(SILENT_OVERFLOW_CODE),
        notice.to_string(),
    );
    emit_app_error(sink, prepared, &notice, notice.class(), None, false);
}
