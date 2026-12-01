use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, GatewayReportedUsage, GlobalConfig, ModelClient, ModelSpec,
    ModelStreamRequest, ReasoningEffort, StreamAttemptError, StreamAttemptOutput, ToolCallRequest,
};

use crate::catalog::{model_supports_xhigh, sync_gateway_models};
use crate::protocol::{
    extract_json_error_message, is_reasoning_effort_rejection, is_stream_options_rejection,
    normalize_claude_messages, process_claude_sse_line, process_openai_sse_line,
    resolve_claude_messages_url, resolve_openai_chat_url, ANTHROPIC_VERSION,
};
use crate::think_tags::{ParsedChunk, ThinkStreamParser};

const MAX_NON_SSE_BODY_BYTES: usize = 65_536;
pub const DEFAULT_FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(60);
pub const MAX_FIRST_BYTE_TIMEOUT: Duration = DEFAULT_FIRST_BYTE_TIMEOUT;
pub const DEFAULT_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_RETRY_AFTER_SECS: u64 = 120;

/// Classifies errors raised while parsing an SSE line (R-05).
/// Deterministic JSON/protocol corruption (`AppError::Bug`) and non-transient in-stream
/// gateway errors (invalid model, quota, auth, bad request) are NEVER retried.
pub fn is_protocol_error_retryable(err: &AppError) -> bool {
    match err {
        AppError::Bug { .. } | AppError::InvalidInput(_) | AppError::Cancelled(_) => false,
        AppError::Gateway(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("rate_limit")
                || lower.contains("rate limit")
                || lower.contains("too many requests")
                || lower.contains("overloaded")
                || lower.contains("temporarily unavailable")
                || lower.contains("server_error")
                || lower.contains("internal_error")
                || lower.contains("timeout")
                || lower.contains("502")
                || lower.contains("503")
                || lower.contains("504")
        }
        _ => false,
    }
}

/// Parses an HTTP `Retry-After` header value as either delta-seconds (`"5"`, `"0.25"`)
/// or an IMF-fixdate HTTP-date (`"Wed, 21 Oct 2026 07:28:00 GMT"`).
pub fn parse_retry_after_header(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs.min(MAX_RETRY_AFTER_SECS)));
    }
    if let Ok(secs_f) = trimmed.parse::<f64>() {
        if secs_f.is_finite() && secs_f >= 0.0 {
            let clamped = secs_f.min(MAX_RETRY_AFTER_SECS as f64);
            return Some(Duration::from_millis((clamped * 1000.0).round() as u64));
        }
    }
    parse_http_date_delta(trimmed)
}

fn parse_http_date_delta(raw: &str) -> Option<Duration> {
    // IMF-fixdate: "Sun, 06 Nov 1994 08:49:37 GMT"
    let after_comma = raw.split_once(',').map(|(_, rest)| rest.trim()).unwrap_or(raw);
    let parts: Vec<&str> = after_comma.split_whitespace().collect();
    if parts.len() < 5 || !parts[4].eq_ignore_ascii_case("GMT") {
        return None;
    }
    let day: i64 = parts[0].parse().ok()?;
    let month: i64 = match parts[1] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    let hms: Vec<&str> = parts[3].split(':').collect();
    if hms.len() != 3 {
        return None;
    }
    let hour: i64 = hms[0].parse().ok()?;
    let min: i64 = hms[1].parse().ok()?;
    let sec: i64 = hms[2].parse().ok()?;
    if !(1..=31).contains(&day) || !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }
    let target_secs = civil_to_unix_secs(year, month, day, hour, min, sec)?;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let delta = target_secs.saturating_sub(now_secs).max(0) as u64;
    Some(Duration::from_secs(delta.min(MAX_RETRY_AFTER_SECS)))
}

fn civil_to_unix_secs(year: i64, month: i64, day: i64, hour: i64, min: i64, sec: i64) -> Option<i64> {
    if year < 1970 {
        return None;
    }
    // Howard Hinnant's days-from-civil algorithm.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

/// Bounds a turn's first-byte wait, including compatibility retries, independently
/// of prompt size. Shorter caller-supplied deadlines remain intact (M4 / B9).
pub fn effective_first_byte_timeout(base: Duration) -> Duration {
    base.min(MAX_FIRST_BYTE_TIMEOUT)
}

fn format_retry_after_tag(retry_after: Duration) -> String {
    let ms = retry_after.as_millis();
    if ms > 0 && ms.is_multiple_of(1000) {
        format!(" (retry-after: {}s)", ms / 1000)
    } else {
        format!(" (retry-after: {ms}ms)")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamProtocol {
    OpenAi,
    Claude,
}

impl StreamProtocol {
    fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Claude => "Claude",
        }
    }

    fn tool_call_prefix(self) -> &'static str {
        match self {
            Self::OpenAi => "call",
            Self::Claude => "toolu",
        }
    }
}

fn push_parsed_chunk(
    parsed: ParsedChunk,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
) {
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

fn collect_non_sse_line(trimmed: &str, saw_sse_data: &mut bool, non_sse_body: &mut String) {
    if trimmed.starts_with("data:") {
        *saw_sse_data = true;
    } else if !trimmed.is_empty()
        && !trimmed.starts_with(':')
        && !trimmed.starts_with("event:")
        && !trimmed.starts_with("id:")
        && !trimmed.starts_with("retry:")
        && non_sse_body.len() < MAX_NON_SSE_BODY_BYTES
    {
        non_sse_body.push_str(trimmed);
    }
}

#[allow(clippy::too_many_arguments)]
fn process_protocol_line(
    protocol: StreamProtocol,
    trimmed: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
) -> AppResult<Option<bool>> {
    match protocol {
        StreamProtocol::OpenAi => process_openai_sse_line(
            trimmed,
            parser,
            content_buf,
            reasoning_buf,
            tool_calls_map,
            reported_usage,
            on_parsed,
        ),
        StreamProtocol::Claude => process_claude_sse_line(
            trimmed,
            parser,
            content_buf,
            reasoning_buf,
            tool_calls_map,
            reported_usage,
            on_parsed,
        ),
    }
}

fn handle_non_sse_json_body(
    protocol: StreamProtocol,
    raw_body: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    reported_usage: &mut GatewayReportedUsage,
    on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
) -> Result<(), StreamAttemptError> {
    let trimmed = raw_body.trim();
    if !trimmed.starts_with('{') {
        return Ok(());
    }
    let Ok(json_val) = serde_json::from_str::<Value>(trimmed) else {
        return Ok(());
    };

    if let Some(err_msg) = extract_json_error_message(&json_val) {
        return Err(StreamAttemptError {
            error: AppError::Gateway(format!("Gateway error: {err_msg}")),
            retryable: false,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        });
    }

    match protocol {
        StreamProtocol::OpenAi => {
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
                    push_parsed_chunk(parsed, content_buf, reasoning_buf, on_parsed);
                }
                if let Some(c) = msg.get("content").and_then(Value::as_str) {
                    let parsed = parser.push_content(c);
                    push_parsed_chunk(parsed, content_buf, reasoning_buf, on_parsed);
                }
            }
        }
        StreamProtocol::Claude => {
            if let Some(usage_obj) = json_val.get("usage").and_then(Value::as_object) {
                if let Some(p) = usage_obj.get("input_tokens").and_then(Value::as_u64) {
                    reported_usage.prompt_tokens = Some(p as u32);
                }
                if let Some(c) = usage_obj.get("output_tokens").and_then(Value::as_u64) {
                    reported_usage.completion_tokens = Some(c as u32);
                }
            }
            if let Some(blocks) = json_val.get("content").and_then(Value::as_array) {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str).unwrap_or("") {
                        "thinking" => {
                            if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                                let parsed = parser.push_reasoning(t);
                                push_parsed_chunk(parsed, content_buf, reasoning_buf, on_parsed);
                            }
                        }
                        "text" => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                let parsed = parser.push_content(t);
                                push_parsed_chunk(parsed, content_buf, reasoning_buf, on_parsed);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    Ok(())
}

#[derive(Clone)]
pub struct HttpModelClient {
    client: reqwest::Client,
    first_byte_timeout: Duration,
    chunk_idle_timeout: Duration,
}

impl Default for HttpModelClient {
    fn default() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            first_byte_timeout: DEFAULT_FIRST_BYTE_TIMEOUT,
            chunk_idle_timeout: DEFAULT_CHUNK_IDLE_TIMEOUT,
        }
    }
}

impl HttpModelClient {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            first_byte_timeout: DEFAULT_FIRST_BYTE_TIMEOUT,
            chunk_idle_timeout: DEFAULT_CHUNK_IDLE_TIMEOUT,
        }
    }

    // integration-test-hook: crates/net/tests/retry_and_timeout.rs
    pub fn with_default_client_timeouts(
        first_byte_timeout: Duration,
        chunk_idle_timeout: Duration,
    ) -> Self {
        let base = Self::default();
        Self {
            client: base.client,
            first_byte_timeout,
            chunk_idle_timeout,
        }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    async fn read_sse_or_json_stream(
        &self,
        protocol: StreamProtocol,
        response: reqwest::Response,
        first_byte_deadline: Instant,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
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
        let mut received_any_chunk = false;
        let mut non_sse_body = String::new();

        loop {
            let wait_limit = if received_any_chunk {
                self.chunk_idle_timeout
            } else {
                first_byte_deadline.saturating_duration_since(Instant::now())
            };
            let timeout_kind = if received_any_chunk {
                "stream idle"
            } else {
                "first-byte"
            };
            let sleep_fut = tokio::time::sleep(wait_limit);
            tokio::pin!(sleep_fut);

            let next_item = loop {
                tokio::select! {
                    biased;
                    changed = cancel_rx.changed() => {
                        if changed.is_ok() && *cancel_rx.borrow() {
                            cancelled = true;
                            break Ok(None);
                        }
                        if changed.is_err() {
                            match tokio::time::timeout_at(sleep_fut.deadline(), byte_stream.next()).await {
                                Ok(item) => break Ok(item),
                                Err(_) => break Err(timeout_kind),
                            }
                        }
                    }
                    () = &mut sleep_fut => {
                        break Err(timeout_kind);
                    }
                    chunk = byte_stream.next() => break Ok(chunk),
                }
            };

            let next_item = match next_item {
                Ok(item) => item,
                Err(kind) => {
                    return Err(StreamAttemptError {
                        error: AppError::Gateway(format!(
                            "{} gateway {kind} timeout after {}ms",
                            protocol.label(),
                            wait_limit.as_millis()
                        )),
                        // The stream wait budget is exhausted. Restarting the attempt would
                        // multiply the idle deadline and discard the partial reply (B8).
                        retryable: false,
                        partial_content: content_buf,
                        partial_reasoning: reasoning_buf,
                    });
                }
            };

            if cancelled {
                break;
            }
            let Some(chunk_res) = next_item else {
                break;
            };
            let bytes = chunk_res.map_err(|e| StreamAttemptError {
                error: AppError::Gateway(format!(
                    "{} SSE stream read error: {e}",
                    protocol.label()
                )),
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
            if !bytes.is_empty() {
                received_any_chunk = true;
            }
            byte_buf.extend_from_slice(&bytes);

            while let Some(newline_pos) = byte_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = byte_buf.drain(..=newline_pos).collect();
                let line = String::from_utf8_lossy(&raw_line);
                let trimmed = line.trim();
                collect_non_sse_line(trimmed, &mut saw_sse_data, &mut non_sse_body);
                if let Some(done) = process_protocol_line(
                    protocol,
                    trimmed,
                    &mut parser,
                    &mut content_buf,
                    &mut reasoning_buf,
                    &mut tool_calls_map,
                    &mut reported_usage,
                    on_parsed,
                )
                .map_err(|err| {
                    let retryable = is_protocol_error_retryable(&err);
                    StreamAttemptError {
                        error: err,
                        retryable,
                        partial_content: content_buf.clone(),
                        partial_reasoning: reasoning_buf.clone(),
                    }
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
            collect_non_sse_line(trimmed, &mut saw_sse_data, &mut non_sse_body);
            if let Some(done) = process_protocol_line(
                protocol,
                trimmed,
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut tool_calls_map,
                &mut reported_usage,
                on_parsed,
            )
            .map_err(|err| {
                let retryable = is_protocol_error_retryable(&err);
                StreamAttemptError {
                    error: err,
                    retryable,
                    partial_content: content_buf.clone(),
                    partial_reasoning: reasoning_buf.clone(),
                }
            })? {
                if done {
                    saw_done = true;
                }
            }
        }

        if !cancelled && !saw_done && !saw_sse_data && content_buf.is_empty() {
            handle_non_sse_json_body(
                protocol,
                &non_sse_body,
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut reported_usage,
                on_parsed,
            )?;
        }

        let flushed = parser.finish();
        push_parsed_chunk(flushed, &mut content_buf, &mut reasoning_buf, on_parsed);

        let prefix = protocol.tool_call_prefix();
        let tool_calls: Vec<ToolCallRequest> = tool_calls_map
            .into_values()
            .filter(|tc| !tc.name.trim().is_empty())
            .map(|mut tc| {
                if tc.id.trim().is_empty() {
                    tc.id = format!("{prefix}_{}", Uuid::new_v4());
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
            warnings: Vec::new(),
        })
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
        let effort_wire = openai_reasoning_effort_wire(req.model_id, req.reasoning_effort);
        let mut sent_reasoning_effort = false;
        if let Some(obj) = body.as_object_mut() {
            if let Some(effort_str) = effort_wire {
                obj.insert(
                    "reasoning_effort".to_string(),
                    Value::String(effort_str.to_string()),
                );
                sent_reasoning_effort = true;
            }
            if !req.openai_tools.is_empty() {
                obj.insert("tools".to_string(), Value::Array(req.openai_tools.to_vec()));
            }
        }
        let first_byte_timeout = effective_first_byte_timeout(self.first_byte_timeout);
        let first_byte_deadline = Instant::now() + first_byte_timeout;

        let mut warnings: Vec<String> = Vec::new();
        let mut retried_reasoning_effort = false;
        let mut retried_stream_options = false;
        let api_key = req.config.api_key.trim();

        let response = loop {
            let remaining = first_byte_deadline.saturating_duration_since(Instant::now());
            let mut rb = self
                .client
                .post(&url)
                .header("Accept", "text/event-stream")
                .json(&body);
            if !api_key.is_empty() {
                rb = rb.bearer_auth(api_key);
            }
            match self.send_gateway_request(rb, remaining, cancel_rx).await {
                Ok(resp) => break resp,
                Err(first_err)
                    if !retried_reasoning_effort
                        && is_reasoning_effort_rejection(&first_err.error, sent_reasoning_effort) =>
                {
                    retried_reasoning_effort = true;
                    sent_reasoning_effort = false;
                    if let Some(obj) = body.as_object_mut() {
                        obj.remove("reasoning_effort");
                    }
                    let effort_label = match effort_wire {
                        Some(label) => label,
                        None => "default",
                    };
                    tracing::warn!(
                        code = "NET-014",
                        model = req.model_id,
                        reasoning_effort = effort_label,
                        error = %first_err.error,
                        "Gateway rejected reasoning_effort with HTTP 400; retrying once without reasoning_effort"
                    );
                    warnings.push(format!(
                        "Gateway rejected reasoning_effort ({effort_label}) for model {}; retried once without reasoning_effort (NET-014).",
                        req.model_id
                    ));
                    if Instant::now() >= first_byte_deadline {
                        return Err(StreamAttemptError {
                            error: AppError::Gateway(format!(
                                "Gateway first-byte timeout after {}ms",
                                first_byte_timeout.as_millis()
                            )),
                            retryable: false,
                            partial_content: String::new(),
                            partial_reasoning: String::new(),
                        });
                    }
                }
                Err(first_err) if !retried_stream_options && is_stream_options_rejection(&first_err.error) => {
                    // When we already retried after stripping `reasoning_effort`, only retry
                    // `stream_options` if the error explicitly mentions `stream_options`/`include_usage`
                    // so a generic HTTP 400 unknown-field error is never retried more than once.
                    let msg = first_err.error.to_string().to_ascii_lowercase();
                    if retried_reasoning_effort
                        && !msg.contains("stream_options")
                        && !msg.contains("include_usage")
                    {
                        return Err(first_err);
                    }
                    retried_stream_options = true;
                    if let Some(obj) = body.as_object_mut() {
                        obj.remove("stream_options");
                    }
                    if Instant::now() >= first_byte_deadline {
                        return Err(StreamAttemptError {
                            error: AppError::Gateway(format!(
                                "Gateway first-byte timeout after {}ms",
                                first_byte_timeout.as_millis()
                            )),
                            retryable: false,
                            partial_content: String::new(),
                            partial_reasoning: String::new(),
                        });
                    }
                }
                Err(err) => return Err(err),
            }
        };

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
                warnings,
            });
        };

        let mut output = self
            .read_sse_or_json_stream(
                StreamProtocol::OpenAi,
                response,
                first_byte_deadline,
                cancel_rx,
                on_parsed,
            )
            .await?;
        output.warnings = warnings;
        Ok(output)
    }

    async fn stream_claude(
        &self,
        req: &ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_claude_messages_url(&req.config.gateway_base_url);
        let normalized_messages = normalize_claude_messages(req.claude_messages);

        let thinking_budget = claude_thinking_budget(req.reasoning_effort, req.enable_thinking);
        let max_tokens = match thinking_budget {
            Some(budget) => (budget + 4096).max(8192),
            None => 4096,
        };

        let mut body = json!({
            "model": req.model_id,
            "max_tokens": max_tokens,
            "stream": true,
            "system": req.claude_system,
            "messages": normalized_messages,
        });
        if let Some(obj) = body.as_object_mut() {
            if let Some(budget_tokens) = thinking_budget {
                obj.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": budget_tokens }),
                );
            }
            if !req.claude_tools.is_empty() {
                obj.insert("tools".to_string(), Value::Array(req.claude_tools.to_vec()));
            }
        }
        let first_byte_timeout = effective_first_byte_timeout(self.first_byte_timeout);
        let first_byte_deadline = Instant::now() + first_byte_timeout;

        let mut rb = self
            .client
            .post(&url)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("Accept", "text/event-stream")
            .json(&body);
        if !req.config.api_key.trim().is_empty() {
            rb = rb.header("x-api-key", req.config.api_key.trim());
        }

        let response = self
            .send_gateway_request(rb, first_byte_timeout, cancel_rx)
            .await?;

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
                warnings: Vec::new(),
            });
        };

        self.read_sse_or_json_stream(
            StreamProtocol::Claude,
            response,
            first_byte_deadline,
            cancel_rx,
            on_parsed,
        )
        .await
    }

    async fn send_gateway_request(
        &self,
        req: reqwest::RequestBuilder,
        first_byte_timeout: Duration,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<Option<reqwest::Response>, StreamAttemptError> {
        if *cancel_rx.borrow() {
            return Ok(None);
        }
        let send_fut = req.send();
        tokio::pin!(send_fut);
        let sleep_fut = tokio::time::sleep(first_byte_timeout);
        tokio::pin!(sleep_fut);

        let send_result = loop {
            tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        return Ok(None);
                    }
                    if changed.is_err() {
                        match tokio::time::timeout_at(sleep_fut.deadline(), &mut send_fut).await {
                            Ok(res) => break Ok(res),
                            Err(_) => break Err(()),
                        }
                    }
                }
                () = &mut sleep_fut => break Err(()),
                res = &mut send_fut => break Ok(res),
            }
        };

        let send_result = match send_result {
            Ok(res) => res,
            Err(()) => {
                return Err(StreamAttemptError {
                    error: AppError::Gateway(format!(
                        "Gateway first-byte timeout after {}ms",
                        first_byte_timeout.as_millis()
                    )),
                    // The turn has used its first-byte budget; a new attempt must not
                    // restart that budget and exceed the 70-second B9 bound.
                    retryable: false,
                    partial_content: String::new(),
                    partial_reasoning: String::new(),
                });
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
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(parse_retry_after_header);
            let body_text = match response.text().await {
                Ok(text) => text,
                Err(err) => {
                    tracing::warn!(
                        code = "NET-012",
                        status = status_code,
                        error = %err,
                        "Failed to read gateway streaming error body"
                    );
                    String::new()
                }
            };
            let retryable = matches!(status_code, 408 | 429 | 500..=599);
            let retry_tag = match retry_after {
                Some(duration) => format_retry_after_tag(duration),
                None => String::new(),
            };
            let snippet: String = body_text.trim().chars().take(240).collect();
            let detail = if snippet.is_empty() {
                format!("Gateway returned HTTP {status_code}{retry_tag}")
            } else {
                format!("Gateway returned HTTP {status_code}{retry_tag}: {snippet}")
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

    fn find_model(&self, model_id: &str) -> Option<ModelSpec> {
        crate::catalog::find_model(model_id)
    }

    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec {
        crate::catalog::synthesize_model_spec(model_id, None, None, None)
    }
}

fn openai_reasoning_effort_wire(model_id: &str, effort: ReasoningEffort) -> Option<&'static str> {
    match effort {
        ReasoningEffort::Default => None,
        ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High => Some("high"),
        ReasoningEffort::Max => {
            if model_supports_xhigh(model_id) {
                Some("xhigh")
            } else {
                Some("high")
            }
        }
    }
}

fn claude_thinking_budget(effort: ReasoningEffort, enable_thinking: bool) -> Option<u32> {
    match effort {
        ReasoningEffort::Low => Some(1024),
        ReasoningEffort::Medium => Some(2048),
        ReasoningEffort::High => Some(8192),
        ReasoningEffort::Max => Some(16_384),
        ReasoningEffort::Default => {
            if enable_thinking {
                Some(2048)
            } else {
                None
            }
        }
    }
}
