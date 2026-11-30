use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::error::AppError;
use crate::harness::events::{emit_error, emit_parsed_chunk, emit_phase, EventSink};
use crate::harness::protocol::{
    is_stream_options_rejection, process_claude_sse_line, process_openai_sse_line,
    resolve_claude_messages_url, resolve_openai_chat_url, GatewayReportedUsage, StreamAttemptError,
    StreamAttemptOutput, ToolCallRequest, ANTHROPIC_VERSION,
};
use crate::harness::runner::{HarnessRunner, PreparedRun};
use crate::harness::think_tags::{ReasoningTimer, ThinkStreamParser};
use crate::models::{GlobalConfig, HarnessPhase};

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

            let attempt_result = if is_claude {
                self.stream_claude(
                    config,
                    claude_system,
                    claude_messages,
                    claude_tools,
                    prepared,
                    reasoning_timer,
                    sink,
                )
                .await
            } else {
                self.stream_openai(
                    config,
                    openai_messages,
                    openai_tools,
                    prepared,
                    reasoning_timer,
                    sink,
                )
                .await
            };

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

    #[allow(clippy::too_many_arguments)]
    async fn stream_openai(
        &self,
        config: &GlobalConfig,
        messages: &[Value],
        tools: &[Value],
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_openai_chat_url(&config.gateway_base_url);
        let mut body = json!({
            "model": prepared.model_id,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": messages,
        });
        if !tools.is_empty() {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("tools".to_string(), Value::Array(tools.to_vec()));
            }
        }

        let response = match self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .bearer_auth(config.api_key.trim())
                    .header("Accept", "text/event-stream")
                    .json(&body),
                &mut prepared.cancel_rx,
            )
            .await
        {
            Ok(resp) => resp,
            Err(first_err) if is_stream_options_rejection(&first_err.error) => {
                if let Some(obj) = body.as_object_mut() {
                    obj.remove("stream_options");
                }
                self.send_gateway_request(
                    self.client
                        .post(&url)
                        .bearer_auth(config.api_key.trim())
                        .header("Accept", "text/event-stream")
                        .json(&body),
                    &mut prepared.cancel_rx,
                )
                .await?
            }
            Err(err) => return Err(err),
        };

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
            });
        };

        let mut parser = ThinkStreamParser::new();
        let mut content_buf = String::new();
        let mut reasoning_buf = String::new();
        let mut tool_calls_map: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
        let mut reported_usage = GatewayReportedUsage::default();
        let mut byte_buf: Vec<u8> = Vec::new();
        let mut byte_stream = response.bytes_stream();
        let mut cancelled = false;
        let mut saw_done = false;
        let mut saw_sse_data = false;
        let mut non_sse_body = String::new();

        loop {
            let next_item = tokio::select! {
                biased;
                _ = prepared.cancel_rx.changed() => {
                    if *prepared.cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                    continue;
                }
                chunk = byte_stream.next() => chunk,
            };

            let Some(chunk_res) = next_item else {
                break;
            };
            let bytes = chunk_res.map_err(|e| StreamAttemptError {
                error: AppError::Gateway(format!("OpenAI SSE stream read error: {e}")),
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
            byte_buf.extend_from_slice(&bytes);

            while let Some(newline_pos) = byte_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = byte_buf.drain(..=newline_pos).collect();
                let line = String::from_utf8_lossy(&raw_line);
                let trimmed = line.trim();
                if trimmed.starts_with("data:") {
                    saw_sse_data = true;
                } else if !trimmed.is_empty()
                    && !trimmed.starts_with(':')
                    && !trimmed.starts_with("event:")
                    && !trimmed.starts_with("id:")
                    && !trimmed.starts_with("retry:")
                    && non_sse_body.len() < 4_096
                {
                    non_sse_body.push_str(trimmed);
                }
                if let Some(done) = process_openai_sse_line(
                    trimmed,
                    &mut parser,
                    &mut content_buf,
                    &mut reasoning_buf,
                    &mut tool_calls_map,
                    &mut reported_usage,
                    reasoning_timer,
                    prepared,
                    sink,
                )
                .map_err(|err| StreamAttemptError {
                    error: err,
                    retryable: true,
                    partial_content: content_buf.clone(),
                    partial_reasoning: reasoning_buf.clone(),
                })? {
                    if done {
                        saw_done = true;
                        break;
                    }
                }
            }
            if saw_done {
                break;
            }
        }

        if !cancelled && !saw_done && !byte_buf.is_empty() {
            let trailing = String::from_utf8_lossy(&byte_buf);
            let trimmed = trailing.trim();
            if trimmed.starts_with("data:") {
                saw_sse_data = true;
            } else if !trimmed.is_empty()
                && !trimmed.starts_with(':')
                && !trimmed.starts_with("event:")
                && !trimmed.starts_with("id:")
                && !trimmed.starts_with("retry:")
                && non_sse_body.len() < 4_096
            {
                non_sse_body.push_str(trimmed);
            }
            let _ = process_openai_sse_line(
                trimmed,
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut tool_calls_map,
                &mut reported_usage,
                reasoning_timer,
                prepared,
                sink,
            )
            .map_err(|err| StreamAttemptError {
                error: err,
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
        }

        if !cancelled && !saw_done && !saw_sse_data && content_buf.is_empty() {
            let raw_trimmed = non_sse_body.trim();
            if raw_trimmed.starts_with('{') {
                if let Ok(json_val) = serde_json::from_str::<Value>(raw_trimmed) {
                    if let Some(err_msg) = json_val
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .or_else(|| json_val.get("error").and_then(Value::as_str))
                    {
                        return Err(StreamAttemptError {
                            error: AppError::Gateway(format!("Gateway error: {err_msg}")),
                            retryable: false,
                            partial_content: String::new(),
                            partial_reasoning: String::new(),
                        });
                    }
                    // Gracefully handle gateways that ignore `stream: true` and return standard JSON.
                    if let Some(usage_obj) = json_val.get("usage").and_then(Value::as_object) {
                        if let Some(p) = usage_obj.get("prompt_tokens").and_then(Value::as_u64) {
                            reported_usage.prompt_tokens = Some(p as u32);
                        }
                        if let Some(c) = usage_obj.get("completion_tokens").and_then(Value::as_u64) {
                            reported_usage.completion_tokens = Some(c as u32);
                        }
                        if let Some(t) = usage_obj.get("total_tokens").and_then(Value::as_u64) {
                            reported_usage.total_tokens = Some(t as u32);
                        }
                    }
                    if let Some(msg) = json_val.pointer("/choices/0/message") {
                        if let Some(r) = msg
                            .get("reasoning_content")
                            .and_then(Value::as_str)
                            .or_else(|| msg.get("reasoning").and_then(Value::as_str))
                        {
                            let parsed = parser.push_reasoning(r);
                            emit_parsed_chunk(
                                parsed,
                                &mut content_buf,
                                &mut reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                        if let Some(c) = msg.get("content").and_then(Value::as_str) {
                            let parsed = parser.push_content(c);
                            emit_parsed_chunk(
                                parsed,
                                &mut content_buf,
                                &mut reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                }
            }
        }

        let flushed = parser.finish();
        emit_parsed_chunk(
            flushed,
            &mut content_buf,
            &mut reasoning_buf,
            reasoning_timer,
            prepared,
            sink,
        );

        let tool_calls: Vec<ToolCallRequest> = tool_calls_map
            .into_values()
            .filter(|tc| !tc.name.trim().is_empty())
            .map(|mut tc| {
                if tc.id.trim().is_empty() {
                    tc.id = format!("call_{}", Uuid::new_v4());
                }
                tc
            })
            .collect();

        Ok(StreamAttemptOutput {
            content: content_buf,
            reasoning: reasoning_buf,
            tool_calls,
            reported_usage,
            cancelled,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_claude(
        &self,
        config: &GlobalConfig,
        system_prompt: &str,
        messages: &[Value],
        tools: &[Value],
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_claude_messages_url(&config.gateway_base_url);

        let mut body = json!({
            "model": prepared.model_id,
            "max_tokens": if prepared.enable_thinking { 8192 } else { 4096 },
            "stream": true,
            "system": system_prompt,
            "messages": messages,
        });
        if let Some(obj) = body.as_object_mut() {
            if prepared.enable_thinking {
                obj.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": 2048 }),
                );
            }
            if !tools.is_empty() {
                obj.insert("tools".to_string(), Value::Array(tools.to_vec()));
            }
        }

        let response = self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .header("x-api-key", config.api_key.trim())
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .header("Accept", "text/event-stream")
                    .json(&body),
                &mut prepared.cancel_rx,
            )
            .await?;

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
            });
        };

        let mut parser = ThinkStreamParser::new();
        let mut content_buf = String::new();
        let mut reasoning_buf = String::new();
        let mut tool_calls_map: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
        let mut reported_usage = GatewayReportedUsage::default();
        let mut byte_buf: Vec<u8> = Vec::new();
        let mut byte_stream = response.bytes_stream();
        let mut cancelled = false;
        let mut saw_stop = false;

        loop {
            let next_item = tokio::select! {
                biased;
                _ = prepared.cancel_rx.changed() => {
                    if *prepared.cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                    continue;
                }
                chunk = byte_stream.next() => chunk,
            };

            let Some(chunk_res) = next_item else {
                break;
            };
            let bytes = chunk_res.map_err(|e| StreamAttemptError {
                error: AppError::Gateway(format!("Claude SSE stream read error: {e}")),
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
            byte_buf.extend_from_slice(&bytes);

            while let Some(newline_pos) = byte_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = byte_buf.drain(..=newline_pos).collect();
                let line = String::from_utf8_lossy(&raw_line);
                if let Some(done) = process_claude_sse_line(
                    line.trim(),
                    &mut parser,
                    &mut content_buf,
                    &mut reasoning_buf,
                    &mut tool_calls_map,
                    &mut reported_usage,
                    reasoning_timer,
                    prepared,
                    sink,
                )
                .map_err(|err| StreamAttemptError {
                    error: err,
                    retryable: true,
                    partial_content: content_buf.clone(),
                    partial_reasoning: reasoning_buf.clone(),
                })? {
                    if done {
                        saw_stop = true;
                        break;
                    }
                }
            }
            if saw_stop {
                break;
            }
        }

        if !cancelled && !saw_stop && !byte_buf.is_empty() {
            let trailing = String::from_utf8_lossy(&byte_buf);
            let _ = process_claude_sse_line(
                trailing.trim(),
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut tool_calls_map,
                &mut reported_usage,
                reasoning_timer,
                prepared,
                sink,
            )
            .map_err(|err| StreamAttemptError {
                error: err,
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
        }

        let flushed = parser.finish();
        emit_parsed_chunk(
            flushed,
            &mut content_buf,
            &mut reasoning_buf,
            reasoning_timer,
            prepared,
            sink,
        );

        let tool_calls: Vec<ToolCallRequest> = tool_calls_map
            .into_values()
            .filter(|tc| !tc.name.trim().is_empty())
            .map(|mut tc| {
                if tc.id.trim().is_empty() {
                    tc.id = format!("toolu_{}", Uuid::new_v4());
                }
                tc
            })
            .collect();

        Ok(StreamAttemptOutput {
            content: content_buf,
            reasoning: reasoning_buf,
            tool_calls,
            reported_usage,
            cancelled,
        })
    }

    async fn send_gateway_request(
        &self,
        req: reqwest::RequestBuilder,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<Option<reqwest::Response>, StreamAttemptError> {
        if *cancel_rx.borrow() {
            return Ok(None);
        }
        let send_fut = req.send();
        tokio::pin!(send_fut);

        let send_result = loop {
            tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        return Ok(None);
                    }
                    if changed.is_err() {
                        break send_fut.await;
                    }
                }
                res = &mut send_fut => break res,
            }
        };

        let response = send_result.map_err(|e| StreamAttemptError {
            error: AppError::Gateway(format!("Gateway request failed: {e}")),
            retryable: true,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        })?;

        let status = response.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let body_text = response.text().await.unwrap_or_default();
            let retryable = matches!(status_code, 408 | 429 | 500..=599);
            let snippet: String = body_text.trim().chars().take(240).collect();
            let detail = if snippet.is_empty() {
                format!("Gateway returned HTTP {status_code}")
            } else {
                format!("Gateway returned HTTP {status_code}: {snippet}")
            };
            return Err(StreamAttemptError {
                error: AppError::Gateway(detail),
                retryable,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            });
        }

        Ok(Some(response))
    }
}
