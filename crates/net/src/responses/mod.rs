//! 职责：`/v1/responses` 流式传输编排层（HTTP SSE / JSON 与 WebSocket 分发、输出上限自动续传、缓存键降级与静默超窗判定）。
//! 边界与依赖：归属 `crates/net/src/responses`，编排 `events`、`request`、`websocket` 与 `crate::sse`/`crate::protocol`。
//! 核心不变量/约束：自动续传最多 3 次且跨续传按位或累计 `context_overflow`；`prompt_cache_key` 仅在结构化参数错误明确指向该字段时按账户停用。

mod events;
pub(crate) mod request;
mod websocket;
pub(crate) use websocket::Sessions;
pub use websocket::{WsLaneKind, WsPoolKey, DEFAULT_WS_IDLE_TTL};
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use futures_util::StreamExt;
use kernel::{ModelClient, ModelStreamRequest, StreamAttemptError, StreamAttemptOutput};
use serde::Serialize;
use tokio::sync::watch;

use crate::protocol::AttemptFailure;
use crate::sse::HttpModelClient;
use events::{Accumulator, OnDelta, Response};
use request::CreateResponse;

const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
const WS_HTTP_FALLBACK_CODE: &str = "NET-015";
const WS_HTTP_FALLBACK_NOTICE: &str = "WebSocket unavailable. Switching to Responses over HTTP.";

#[derive(Serialize)]
struct HttpCreate<'a> {
    #[serde(flatten)]
    request: &'a CreateResponse,
    stream: bool,
}

#[derive(Default)]
struct EventStream {
    line: Vec<u8>,
    data: Vec<u8>,
}

impl EventStream {
    fn consume(
        &mut self,
        bytes: &[u8],
        state: &mut Accumulator<'_>,
        emit: OnDelta<'_>,
    ) -> Result<bool, AttemptFailure> {
        for chunk in bytes.split_inclusive(|byte| *byte == b'\n') {
            if self
                .line
                .len()
                .saturating_add(chunk.len())
                .saturating_add(self.data.len())
                > MAX_EVENT_BYTES
            {
                return Err(state
                    .error("Responses stream event exceeds the size limit")
                    .into());
            }
            self.line.extend_from_slice(chunk);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            self.line.pop();
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() && !self.data.is_empty() {
                if state.event(&self.data, emit)? {
                    return Ok(true);
                }
                self.data.clear();
            } else if let Some(value) = self.line.strip_prefix(b"data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                let value = match value.strip_prefix(b" ") {
                    Some(value) => value,
                    None => value,
                };
                self.data.extend_from_slice(value);
            }
            self.line.clear();
        }
        Ok(false)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn stream_http(
    client: &HttpModelClient,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    first_deadline: Instant,
    idle: Duration,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
    send_cache_key: bool,
) -> Result<StreamAttemptOutput, AttemptFailure> {
    let mut state = Accumulator::new(req.on_accepted);
    if *cancel.borrow() {
        return Ok(state.finish(true)?);
    }
    let body = CreateResponse::new(req, send_cache_key);
    let mut request = client
        .client()
        .post(format!("{origin}/responses"))
        .header("accept", "text/event-stream")
        .json(&HttpCreate {
            request: &body,
            stream: true,
        });
    if !req.config.api_key.trim().is_empty() {
        request = request.bearer_auth(req.config.api_key.trim());
    }
    let remaining = first_deadline.saturating_duration_since(Instant::now());
    let Some(response) = client
        .send_gateway_request(request, remaining, cancel)
        .await?
    else {
        return Ok(state.finish(true)?);
    };
    let content_type = match response.headers().get(reqwest::header::CONTENT_TYPE) {
        Some(value) => value
            .to_str()
            .map_err(|_| state.error("Invalid Content-Type from Responses"))?,
        None => return Err(state.error("Responses reply has no Content-Type").into()),
    };
    let media_type = match content_type.split_once(';') {
        Some((kind, _)) => kind,
        None => content_type,
    };
    let is_json = match media_type.trim() {
        "application/json" => true,
        "text/event-stream" => false,
        other => {
            return Err(state
                .error(format!("Unsupported Responses content type {other}"))
                .into())
        }
    };
    let mut frames = EventStream::default();
    let mut json = Vec::new();
    let mut stream = response.bytes_stream();
    let mut deadline = tokio::time::Instant::from_std(first_deadline);
    let mut cancel_open = true;
    loop {
        let next = tokio::select! {
            biased;
            result = cancel.changed(), if cancel_open => {
                if result.is_err() { cancel_open = false; }
                if *cancel.borrow() { return Ok(state.finish(true)?); }
                continue;
            }
            () = tokio::time::sleep_until(deadline) => {
                let mut error = state.error("Responses first-byte or stream idle timeout");
                error.upstream_response_class = None;
                return Err(error.into());
            },
            next = stream.next() => next,
        };
        let Some(chunk) = next else {
            break;
        };
        let bytes =
            chunk.map_err(|_| state.error("Connection interrupted while reading Responses"))?;
        if bytes.is_empty() {
            continue;
        }
        if is_json {
            if json.len().saturating_add(bytes.len()) > MAX_EVENT_BYTES {
                return Err(state.error("Responses JSON exceeds the size limit").into());
            }
            json.extend_from_slice(&bytes);
            deadline = tokio::time::Instant::now() + idle;
        } else {
            let before = state.progress;
            if frames.consume(&bytes, &mut state, emit)? {
                return Ok(state.finish(false)?);
            }
            if state.progress != before {
                deadline = tokio::time::Instant::now() + idle;
            }
        }
    }
    if is_json {
        let value: serde_json::Value =
            serde_json::from_slice(&json).map_err(|error| state.invalid_event(error))?;
        if let Some(error) = crate::protocol::gateway_response_error(&value, "", "") {
            return Err(error);
        }
        let response: Response =
            serde_json::from_value(value).map_err(|error| state.invalid_event(error))?;
        state.terminal(response, emit)?;
    }
    Ok(state.finish(false)?)
}

/// OUT-CONT-01: continuations allowed after a reply reaches the gateway output limit.
const MAX_CONTINUATIONS: usize = 3;
const CONTINUE_PROMPT: &str =
    "Continue exactly where your previous reply stopped. Do not repeat or summarize earlier text.";
const CONTINUE_NOTICE: &str =
    "The reply reached the gateway output limit; continuing it automatically.";

pub(crate) async fn stream(
    client: &HttpModelClient,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
) -> Result<StreamAttemptOutput, StreamAttemptError> {
    let mut merged = attempt(client, req, origin, cancel, emit).await?;
    let mut continuations = 0;
    while merged.output_limited && !merged.cancelled && merged.tool_calls.is_empty() {
        if continuations == MAX_CONTINUATIONS {
            tracing::warn!(
                code = "NET-017",
                continuations,
                "Reply still incomplete after automatic continuations"
            );
            return Err(StreamAttemptError {
                error: kernel::AppError::coded(
                    "NET-017",
                    kernel::ErrorClass::Transient,
                    format!("The reply is still incomplete after {MAX_CONTINUATIONS} automatic continuations"),
                ),
                retryable: false,
                upstream_response_class: Some(kernel::ErrorClass::Transient),
                retry_after: None,
                partial_content: merged.content,
                partial_reasoning: merged.reasoning,
            });
        }
        continuations += 1;
        tracing::warn!(code = "NET-017", continuations, CONTINUE_NOTICE);
        if let Some(observer) = req.on_notice {
            observer("NET-017", CONTINUE_NOTICE);
        }
        let mut input = req.input.to_vec();
        input.extend(merged.responses_output.iter().cloned());
        input.push(serde_json::json!({"role":"user","content":[{"type":"input_text","text":CONTINUE_PROMPT}]}));
        let next_req = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: req.config,
            model: req.model,
            instructions: req.instructions,
            input: input.into(),
            tools: req.tools,
            reasoning_effort: req.reasoning_effort,
            on_accepted: None,
            on_notice: req.on_notice,
            prompt_cache_key: req.prompt_cache_key,
        };
        let next = match attempt(client, &next_req, origin, cancel, emit).await {
            Ok(next) => next,
            Err(mut error) => {
                error.partial_content.insert_str(0, &merged.content);
                error.partial_reasoning.insert_str(0, &merged.reasoning);
                return Err(error);
            }
        };
        merged.content.push_str(&next.content);
        merged.reasoning.push_str(&next.reasoning);
        merged.reported_usage.accumulate(next.reported_usage);
        merged.request_usages.extend(next.request_usages);
        merged.responses_output.extend(next.responses_output);
        merged.tool_calls = next.tool_calls;
        merged.cancelled = next.cancelled;
        merged.output_limited = next.output_limited;
        merged.context_overflow |= next.context_overflow;
        merged.prompt_cache_key = next.prompt_cache_key;
    }
    Ok(merged)
}

async fn attempt(
    client: &HttpModelClient,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
) -> Result<StreamAttemptOutput, StreamAttemptError> {
    let deadline = Instant::now()
        + crate::sse::effective_first_byte_timeout(client.first_byte_timeout)
            .saturating_sub(req.directory_wait);
    let idle = client.chunk_idle_timeout;
    let spec = match wait(
        client.model_spec(req.config, req.model, false),
        cancel,
        deadline.into(),
    )
    .await
    {
        Wait::Ready(Ok(spec)) => spec,
        Wait::Ready(Err(error)) => {
            return Err(StreamAttemptError {
                error,
                retryable: false,
                upstream_response_class: None,
                retry_after: None,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            })
        }
        Wait::Cancelled => return Accumulator::default().finish(true),
        Wait::TimedOut => {
            return Err(Accumulator::default()
                .transport_error("Gateway first-byte timeout while verifying model availability"))
        }
    };
    let mut send_cache_key =
        req.prompt_cache_key.is_some() && !client.cache_key_rejected(origin, &req.config.api_key);
    let result = transport(
        client,
        req,
        origin,
        deadline,
        idle,
        cancel,
        emit,
        send_cache_key,
    )
    .await;
    let mut output = match result {
        Err(failure) if send_cache_key && rejects_prompt_cache_key(&failure) => {
            client.reject_cache_key(origin, &req.config.api_key);
            send_cache_key = false;
            tracing::warn!(
                code = "NET-024",
                error = %failure.error.error,
                "The gateway refused prompt_cache_key; sending requests without it from now on"
            );
            if let Some(observer) = req.on_notice {
                observer("NET-024", CACHE_KEY_REJECTED_NOTICE);
            }
            transport(client, req, origin, deadline, idle, cancel, emit, false).await
        }
        result => result,
    }
    .map_err(|failure| failure.error)?;
    output.prompt_cache_key = match (req.prompt_cache_key, send_cache_key) {
        (None, _) => kernel::PromptCacheKey::NotSent,
        (Some(_), true) => kernel::PromptCacheKey::Sent,
        (Some(_), false) => kernel::PromptCacheKey::Rejected,
    };
    output.context_overflow = !output.cancelled
        && output
            .request_usages
            .last()
            .is_some_and(|usage| crate::protocol::is_silent_overflow(usage, &spec));
    if output.context_overflow {
        tracing::warn!(
            code = "NET-023",
            model = %spec.id,
            window = ?spec.context_window,
            input = ?output.request_usages.last().and_then(|usage| usage.prompt_tokens),
            "The gateway answered a request whose reported input exceeds the model's window"
        );
    }
    Ok(output)
}

const CACHE_KEY_REJECTED_NOTICE: &str =
    "The gateway does not support a prompt cache key. Requests are sent without it.";

/// pi `promptCacheKeyMode: "disabled"` for proxies that reject the field: a request the gateway
/// refused as invalid via structured JSON parameter error metadata (`error.param`,
/// `response.error.param`, `param`, or `detail[].loc`). Free-text error messages never trigger it.
fn rejects_prompt_cache_key(failure: &AttemptFailure) -> bool {
    failure.rejected_prompt_cache_key
        && failure.error.upstream_response_class == Some(kernel::ErrorClass::UserFixable)
        && failure.error.error.code() != kernel::CONTEXT_OVERFLOW_CODE
}

/// Sends one request over the configured transport, falling back from WebSocket to HTTP.
#[allow(clippy::too_many_arguments)]
async fn transport(
    client: &HttpModelClient,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    deadline: Instant,
    idle: Duration,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
    send_cache_key: bool,
) -> Result<StreamAttemptOutput, AttemptFailure> {
    match req.config.gateway_transport {
        kernel::GatewayTransport::Http => {
            stream_http(
                client,
                req,
                origin,
                deadline,
                idle,
                cancel,
                emit,
                send_cache_key,
            )
            .await
        }
        kernel::GatewayTransport::Websocket => {
            match websocket::stream(
                &client.sessions,
                req,
                origin,
                deadline,
                idle,
                cancel,
                emit,
                send_cache_key,
                client.ws_scope.as_ref(),
            )
            .await?
            {
                websocket::Outcome::Finished(output) => Ok(output),
                websocket::Outcome::UseHttp { notify, accepted } => {
                    if notify {
                        tracing::warn!(
                            code = WS_HTTP_FALLBACK_CODE,
                            notice = WS_HTTP_FALLBACK_NOTICE
                        );
                        if let Some(observer) = req.on_notice {
                            observer(WS_HTTP_FALLBACK_CODE, WS_HTTP_FALLBACK_NOTICE);
                        }
                    }
                    let http_req = ModelStreamRequest {
                        directory_wait: req.directory_wait,
                        config: req.config,
                        model: req.model,
                        instructions: req.instructions,
                        input: req.input.as_ref().into(),
                        tools: req.tools,
                        reasoning_effort: req.reasoning_effort,
                        on_accepted: req.on_accepted.filter(|_| !accepted),
                        on_notice: req.on_notice,
                        prompt_cache_key: req.prompt_cache_key,
                    };
                    stream_http(
                        client,
                        &http_req,
                        origin,
                        deadline,
                        idle,
                        cancel,
                        emit,
                        send_cache_key,
                    )
                    .await
                }
            }
        }
    }
}

enum Wait<T> {
    Ready(T),
    Cancelled,
    TimedOut,
}
async fn wait<F: std::future::Future>(
    future: F,
    cancel: &mut watch::Receiver<bool>,
    deadline: tokio::time::Instant,
) -> Wait<F::Output> {
    if *cancel.borrow() {
        return Wait::Cancelled;
    }
    tokio::pin!(future);
    tokio::select! {
        biased;
        cancelled=async { cancel.wait_for(|value|*value).await.is_ok() } => {
            if cancelled { Wait::Cancelled } else {
                match tokio::time::timeout_at(deadline,future).await { Ok(value)=>Wait::Ready(value),Err(_)=>Wait::TimedOut }
            }
        }
        ()=tokio::time::sleep_until(deadline)=>Wait::TimedOut,
        output=&mut future=>Wait::Ready(output),
    }
}

#[cfg(test)]
#[path = "tests/scrub.rs"]
mod scrub_tests;
