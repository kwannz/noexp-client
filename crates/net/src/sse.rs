use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, GatewayReportedUsage, GlobalConfig, ModelClient, ModelSpec,
    ModelStreamRequest, ScenarioPreset, StreamAttemptError, StreamAttemptOutput, ToolCallRequest,
};

use crate::catalog::sync_gateway_models;
use crate::enhancer::request_gateway_enhancement;
use crate::protocol::{
    is_stream_options_rejection, process_claude_sse_line, process_openai_sse_line,
    resolve_claude_messages_url, resolve_openai_chat_url, ANTHROPIC_VERSION,
};
use crate::think_tags::ThinkStreamParser;

#[derive(Clone)]
pub struct HttpModelClient {
    client: reqwest::Client,
}

impl Default for HttpModelClient {
    fn default() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }
}

impl HttpModelClient {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    async fn stream_openai(
        &self,
        req: &ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_openai_chat_url(&req.config.gateway_base_url);
        let mut body = json!({
            "model": req.model_id,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": req.openai_messages,
        });
        if !req.openai_tools.is_empty() {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("tools".to_string(), Value::Array(req.openai_tools.to_vec()));
            }
        }

        let response = match self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .bearer_auth(req.config.api_key.trim())
                    .header("Accept", "text/event-stream")
                    .json(&body),
                cancel_rx,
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
                        .bearer_auth(req.config.api_key.trim())
                        .header("Accept", "text/event-stream")
                        .json(&body),
                    cancel_rx,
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
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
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
                    on_parsed,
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
                on_parsed,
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
                            if !parsed.reasoning.is_empty() {
                                reasoning_buf.push_str(&parsed.reasoning);
                            }
                            if !parsed.content.is_empty() {
                                content_buf.push_str(&parsed.content);
                            }
                            if !parsed.reasoning.is_empty() || !parsed.content.is_empty() {
                                on_parsed(&parsed.reasoning, &parsed.content);
                            }
                        }
                        if let Some(c) = msg.get("content").and_then(Value::as_str) {
                            let parsed = parser.push_content(c);
                            if !parsed.reasoning.is_empty() {
                                reasoning_buf.push_str(&parsed.reasoning);
                            }
                            if !parsed.content.is_empty() {
                                content_buf.push_str(&parsed.content);
                            }
                            if !parsed.reasoning.is_empty() || !parsed.content.is_empty() {
                                on_parsed(&parsed.reasoning, &parsed.content);
                            }
                        }
                    }
                }
            }
        }

        let flushed = parser.finish();
        if !flushed.reasoning.is_empty() {
            reasoning_buf.push_str(&flushed.reasoning);
        }
        if !flushed.content.is_empty() {
            content_buf.push_str(&flushed.content);
        }
        if !flushed.reasoning.is_empty() || !flushed.content.is_empty() {
            on_parsed(&flushed.reasoning, &flushed.content);
        }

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

    async fn stream_claude(
        &self,
        req: &ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_claude_messages_url(&req.config.gateway_base_url);

        let mut body = json!({
            "model": req.model_id,
            "max_tokens": if req.enable_thinking { 8192 } else { 4096 },
            "stream": true,
            "system": req.claude_system,
            "messages": req.claude_messages,
        });
        if let Some(obj) = body.as_object_mut() {
            if req.enable_thinking {
                obj.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": 2048 }),
                );
            }
            if !req.claude_tools.is_empty() {
                obj.insert("tools".to_string(), Value::Array(req.claude_tools.to_vec()));
            }
        }

        let response = self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .header("x-api-key", req.config.api_key.trim())
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .header("Accept", "text/event-stream")
                    .json(&body),
                cancel_rx,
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
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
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
                    on_parsed,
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
                on_parsed,
            )
            .map_err(|err| StreamAttemptError {
                error: err,
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
        }

        let flushed = parser.finish();
        if !flushed.reasoning.is_empty() {
            reasoning_buf.push_str(&flushed.reasoning);
        }
        if !flushed.content.is_empty() {
            content_buf.push_str(&flushed.content);
        }
        if !flushed.reasoning.is_empty() || !flushed.content.is_empty() {
            on_parsed(&flushed.reasoning, &flushed.content);
        }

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

#[async_trait]
impl ModelClient for HttpModelClient {
    async fn stream_turn(
        &self,
        req: ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        if req.is_claude {
            self.stream_claude(&req, cancel_rx, on_parsed).await
        } else {
            self.stream_openai(&req, cancel_rx, on_parsed).await
        }
    }

    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        sync_gateway_models(&self.client, config).await
    }

    async fn enhance_prompt(
        &self,
        config: &GlobalConfig,
        raw_prompt: &str,
        preset: Option<&ScenarioPreset>,
    ) -> AppResult<Option<String>> {
        Ok(request_gateway_enhancement(&self.client, config, raw_prompt, preset).await)
    }

    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec {
        crate::catalog::synthesize_model_spec(model_id, None, None, None)
    }
}
