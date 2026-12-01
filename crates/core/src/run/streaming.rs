use std::sync::Mutex;
use std::time::Instant;

use serde_json::Value;
use tracing::Instrument;

use kernel::{
    attempt_span, AppError, ErrorClass, EventSink, GatewayReportedUsage, GlobalConfig,
    RunEvent, RunPhase, ModelStreamRequest, StreamAttemptOutput,
};

use crate::run::concurrency::{is_rate_limit_error, CONCURRENCY_RECOVERY_SUCCESS_STREAK};
use crate::run::events::{
    emit_app_error, emit_attempt_reset, emit_delta_pair, emit_phase, log_app_error,
    ReasoningTimer, RunTraceRecorder,
};
use crate::run::limits::{
    compute_retry_backoff, extract_retry_after_duration, runtime_jitter_seed,
    DEFAULT_RETRY_MAX_BACKOFF,
};
use crate::run::runner::{RunEngine, PreparedRun};

pub use crate::run::limits::MAX_SELF_HEAL_RETRIES;

impl RunEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn stream_turn_with_retry(
        &self,
        turn: u32,
        is_claude: bool,
        config: &GlobalConfig,
        openai_messages: &[Value],
        openai_tools: &[Value],
        claude_system: &str,
        claude_messages: &[Value],
        claude_tools: &[Value],
        max_retries: u32,
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        let timer_cell = Mutex::new(std::mem::take(reasoning_timer));

        let result = self
            .stream_turn_loop(
                turn,
                is_claude,
                config,
                openai_messages,
                openai_tools,
                claude_system,
                claude_messages,
                claude_tools,
                max_retries,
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
        is_claude: bool,
        config: &GlobalConfig,
        openai_messages: &[Value],
        openai_tools: &[Value],
        claude_system: &str,
        claude_messages: &[Value],
        claude_tools: &[Value],
        max_retries: u32,
        prepared: &mut PreparedRun,
        reasoning_timer: &Mutex<ReasoningTimer>,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        for attempt in 0..=max_retries {
            if *prepared.cancel_rx.borrow() {
                return Ok(StreamAttemptOutput {
                    content: String::new(),
                    reasoning: String::new(),
                    tool_calls: Vec::new(),
                    reported_usage: GatewayReportedUsage::default(),
                    cancelled: true,
                    warnings: Vec::new(),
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

            let req = ModelStreamRequest {
                is_claude,
                config,
                model_id: &prepared.model_id,
                enable_thinking: prepared.enable_thinking,
                reasoning_effort: prepared.reasoning_effort,
                openai_messages,
                openai_tools,
                claude_system,
                claude_messages,
                claude_tools,
            };

            let prepared_snapshot = prepared.clone();
            let on_parsed = |reasoning: &str, content: &str| {
                emit_delta_pair(reasoning, content, reasoning_timer, &prepared_snapshot, sink);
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
                    for warning in &output.warnings {
                        let warn_err =
                            AppError::coded("NET-014", ErrorClass::Transient, warning.clone())
                                .with_module(module_path!());
                        trace.record(
                            RunPhase::Streaming,
                            turn,
                            attempt,
                            0,
                            "reasoning_effort_downgraded",
                            Some("NET-014"),
                            warning.clone(),
                        );
                        emit_app_error(sink, prepared, &warn_err, None, false);
                    }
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
                    let total_tokens = output
                        .reported_usage
                        .prompt_tokens
                        .unwrap_or(0)
                        .saturating_add(output.reported_usage.completion_tokens.unwrap_or(0));
                    trace.record_completion_metric(
                        "stream_turn_ok",
                        u32::try_from(elapsed_ms).unwrap_or(u32::MAX),
                        total_tokens,
                    );
                    if !output.cancelled {
                        let context_window = self
                            .model_client
                            .find_model(&prepared.model_id)
                            .filter(|spec| !spec.is_estimated && spec.context_window > 0)
                            .map(|spec| u64::from(spec.context_window));
                        let usage_payload = self.usage_tracker.record_turn_usage(
                            prepared,
                            turn,
                            output.reported_usage,
                            context_window,
                        );
                        sink.emit(RunEvent::UsageUpdate(usage_payload));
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
                        let retry_after = extract_retry_after_duration(&attempt_err.error);
                        let backoff = compute_retry_backoff(
                            next_attempt,
                            retry_after,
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
                        emit_phase(
                            sink,
                            prepared,
                            RunPhase::SelfHealing,
                            Some(heal_summary),
                        );
                        emit_app_error(
                            sink,
                            prepared,
                            &attempt_err.error,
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
                                        cancelled: true,
                                        warnings: Vec::new(),
                                    });
                                }
                            }
                            _ = tokio::time::sleep(backoff) => {}
                        }
                        continue;
                    }

                    let retry_opt = if attempt > 0 { Some(attempt) } else { None };
                    trace.record_error(
                        RunPhase::Failed,
                        turn,
                        attempt,
                        0,
                        "attempt_failed",
                        &attempt_err.error,
                        u32::try_from(elapsed_ms).unwrap_or(u32::MAX),
                        0,
                    );
                    emit_app_error(
                        sink,
                        prepared,
                        &attempt_err.error,
                        retry_opt,
                        true,
                    );
                    emit_phase(
                        sink,
                        prepared,
                        RunPhase::Failed,
                        Some(attempt_err.error.to_string()),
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
        emit_app_error(sink, prepared, &fallback_err, None, true);
        emit_phase(
            sink,
            prepared,
            RunPhase::Failed,
            Some(fallback_err.to_string()),
        );
        Err((fallback_err, String::new(), String::new()))
    }
}
