use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use kernel::{
    AppError, EventSink, GatewayReportedUsage, GlobalConfig, HarnessPhase, ModelStreamRequest,
    StreamAttemptOutput,
};

use crate::run::events::{emit_delta_pair, emit_error, emit_phase, ReasoningTimer};
use crate::run::runner::{HarnessRunner, PreparedRun};

pub const MAX_SELF_HEAL_RETRIES: u32 = 3;

impl HarnessRunner {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn stream_turn_with_retry(
        &self,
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
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        let timer_cell = Mutex::new(std::mem::take(reasoning_timer));

        let result = self
            .stream_turn_loop(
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
            emit_phase(sink, prepared, HarnessPhase::Streaming, Some(detail));

            let req = ModelStreamRequest {
                is_claude,
                config,
                model_id: &prepared.model_id,
                enable_thinking: prepared.enable_thinking,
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

            let attempt_result = self
                .model_client
                .stream_turn(req, &mut prepared.cancel_rx, &on_parsed)
                .await;

            match attempt_result {
                Ok(output) => return Ok(output),
                Err(attempt_err) => {
                    if attempt_err.retryable && attempt < max_retries {
                        let next_attempt = attempt + 1;
                        emit_phase(
                            sink,
                            prepared,
                            HarnessPhase::SelfHealing,
                            Some(format!(
                                "Transient gateway error ({}); retrying {next_attempt}/{max_retries}",
                                attempt_err.error
                            )),
                        );
                        emit_error(
                            sink,
                            prepared,
                            &attempt_err.error.to_string(),
                            Some(next_attempt),
                            false,
                        );

                        let backoff = Duration::from_millis(50 * u64::from(next_attempt));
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
                                    });
                                }
                            }
                            _ = tokio::time::sleep(backoff) => {}
                        }
                        continue;
                    }

                    let retry_opt = if attempt > 0 { Some(attempt) } else { None };
                    emit_error(
                        sink,
                        prepared,
                        &attempt_err.error.to_string(),
                        retry_opt,
                        true,
                    );
                    emit_phase(
                        sink,
                        prepared,
                        HarnessPhase::Failed,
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

        let fallback_err = AppError::Gateway("Retry loop terminated unexpectedly".to_string());
        emit_error(sink, prepared, &fallback_err.to_string(), None, true);
        emit_phase(
            sink,
            prepared,
            HarnessPhase::Failed,
            Some(fallback_err.to_string()),
        );
        Err((fallback_err, String::new(), String::new()))
    }
}
