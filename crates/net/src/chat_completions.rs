//! 职责：把 Responses 请求/输入转换为 OpenAI Chat Completions 请求，并把其 SSE 增量解析回 `StreamAttemptOutput`。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest`、`serde_json` 与同 crate 的 `HttpModelClient`/脱敏原语。
//! 核心不变量：所有外置供应商请求复用 `HttpModelClient` 的 PinnedResolver 与禁重定向客户端；密钥绝不进入日志或错误文本；reasoning 与工具调用按 assistant 消息合并，tool 输出按 call_id 对应。
//! 段位：本模块只实现 Chat Completions 协议；代理层的供应商选择/凭据注入仍由后续 M2 接线负责。

use std::collections::BTreeMap;
use std::time::Instant;

use futures_util::StreamExt;
use kernel::{
    AppError, AppResult, ErrorClass, GatewayReportedUsage, GlobalConfig, ModelProviderConfig,
    ModelStreamRequest, PromptCacheKey, ProviderApiKind, ResolvedModelTarget, StreamAttemptError,
    StreamAttemptOutput, ToolCallRequest, BUILTIN_DEEPSEEK_PROVIDER_ID, DEFAULT_DEEPSEEK_BASE_URL,
    DEFAULT_GATEWAY_URL, NOEXP_PROVIDER_ID,
};
use serde_json::{json, Map, Value};
use tokio::sync::watch;

use crate::responses::request::scrub_secrets;
use crate::sse::{effective_first_byte_timeout, HttpModelClient};

const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
const CHAT_INVALID_STREAM: &str = "NET-095";

type OnDelta<'a> = &'a (dyn for<'x, 'y> Fn(&'x str, &'y str) + Send + Sync);

/// Resolves the provider config for a model target. The built-in DeepSeek preset is available
/// even before the user's provider row has been persisted.
pub(crate) fn provider_for(
    config: &GlobalConfig,
    provider_id: &str,
) -> Option<ModelProviderConfig> {
    config
        .providers
        .iter()
        .find(|provider| provider.id == provider_id)
        .cloned()
        .or_else(|| {
            if provider_id != BUILTIN_DEEPSEEK_PROVIDER_ID {
                return None;
            }
            let gateway = config.gateway_base_url.trim().trim_end_matches('/');
            let (base_url, api_key) = if gateway == DEFAULT_GATEWAY_URL {
                (DEFAULT_DEEPSEEK_BASE_URL.to_string(), String::new())
            } else {
                (config.gateway_base_url.clone(), config.api_key.clone())
            };
            Some(ModelProviderConfig {
                id: BUILTIN_DEEPSEEK_PROVIDER_ID.to_string(),
                name: "DeepSeek".to_string(),
                base_url,
                api_kind: ProviderApiKind::OpenAiCompletions,
                enabled: true,
                has_api_key: !api_key.trim().is_empty(),
                api_key,
            })
        })
}

/// Builds the Chat Completions request body. Exposed to the property tests below.
pub(crate) fn build_request(
    req: &ModelStreamRequest<'_>,
    target: &ResolvedModelTarget,
    provider: &ModelProviderConfig,
) -> AppResult<Value> {
    let force_reasoning_field = provider.id == BUILTIN_DEEPSEEK_PROVIDER_ID
        || target.upstream_model_id.contains("reasoner");
    let mut body = Map::new();
    body.insert(
        "model".into(),
        Value::String(target.upstream_model_id.clone()),
    );
    body.insert(
        "messages".into(),
        Value::Array(convert_messages(req, force_reasoning_field)?),
    );
    body.insert("stream".into(), Value::Bool(true));
    body.insert("stream_options".into(), json!({ "include_usage": true }));
    let tools = convert_tools(req.tools);
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
    }
    Ok(Value::Object(body))
}

fn provider_api_key<'a>(config: &'a GlobalConfig, provider: &'a ModelProviderConfig) -> &'a str {
    let direct = provider.api_key.trim();
    if !direct.is_empty() {
        return direct;
    }
    let gateway = config.gateway_base_url.trim().trim_end_matches('/');
    let base = provider.base_url.trim().trim_end_matches('/');
    if gateway == base {
        config.api_key.trim()
    } else {
        ""
    }
}

/// Sends one Chat Completions turn. The key comes from the provider row, or from `config.api_key`
/// only when the config's gateway URL is exactly that provider's base URL.
pub(crate) async fn stream(
    client: &HttpModelClient,
    req: &ModelStreamRequest<'_>,
    target: &ResolvedModelTarget,
    provider: &ModelProviderConfig,
    cancel: &mut watch::Receiver<bool>,
    on_parsed: OnDelta<'_>,
) -> Result<StreamAttemptOutput, StreamAttemptError> {
    if target.provider_id == NOEXP_PROVIDER_ID {
        return Err(coded_error(
            "NET-096",
            ErrorClass::UserFixable,
            "The NOEXP gateway uses the Responses protocol",
        ));
    }
    if !provider.enabled {
        return Err(coded_error(
            "NET-097",
            ErrorClass::UserFixable,
            format!("Provider '{}' is disabled", provider.id),
        ));
    }
    let api_key = provider_api_key(req.config, provider);
    if api_key.is_empty() {
        return Err(coded_error(
            "NET-098",
            ErrorClass::UserFixable,
            format!(
                "Provider '{}' has no API key attached to this request",
                provider.id
            ),
        ));
    }

    let body = build_request(req, target, provider).map_err(|error| StreamAttemptError {
        error,
        retryable: false,
        upstream_response_class: None,
        retry_after: None,
        partial_content: String::new(),
        partial_reasoning: String::new(),
    })?;

    let base = provider.base_url.trim().trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    };
    let first_deadline = Instant::now()
        + effective_first_byte_timeout(client.first_byte_timeout)
            .saturating_sub(req.directory_wait);
    let request = client
        .client()
        .post(endpoint)
        .header("accept", "text/event-stream")
        .header("content-type", "application/json")
        .json(&body)
        .bearer_auth(api_key);
    let remaining = first_deadline.saturating_duration_since(Instant::now());
    let Some(response) = client
        .send_gateway_request(request, remaining, cancel)
        .await
        .map_err(|failure| scrub_stream_error(failure.error, api_key))?
    else {
        return ChatAccumulator::new(None).finish(true);
    };

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !content_type
        .split(';')
        .next()
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("text/event-stream"))
    {
        return Err(coded_error(
            CHAT_INVALID_STREAM,
            ErrorClass::Transient,
            "Chat Completions reply is not an SSE stream",
        ));
    }

    let idle = client.chunk_idle_timeout;
    let mut stream = response.bytes_stream();
    let mut buffer = SseBuffer::default();
    let mut state = ChatAccumulator::new(req.on_accepted);
    let mut deadline = tokio::time::Instant::now() + idle;
    let mut cancel_open = true;
    loop {
        let next = tokio::select! {
            biased;
            changed = cancel.changed(), if cancel_open => {
                if changed.is_err() {
                    cancel_open = false;
                }
                if *cancel.borrow() {
                    return state.finish(true);
                }
                continue;
            }
            () = tokio::time::sleep_until(deadline) => {
                return Err(scrub_stream_error(state.timeout_error(), api_key));
            }
            next = stream.next() => next,
        };
        let Some(chunk) = next else {
            break;
        };
        let bytes = chunk.map_err(|_| {
            state.transport_error("Connection interrupted while reading Chat Completions")
        })?;
        if bytes.is_empty() {
            continue;
        }
        let before = state.progress;
        let events = buffer
            .consume(&bytes)
            .map_err(|error| state.invalid_error(error))?;
        for data in events {
            if data.trim() == "[DONE]" {
                state.done = true;
                break;
            }
            if *cancel.borrow() {
                return state.finish(true);
            }
            state
                .event(data.as_bytes(), on_parsed)
                .map_err(|error| scrub_stream_error(error, api_key))?;
            if state.done {
                break;
            }
        }
        if state.done {
            break;
        }
        if state.progress != before {
            deadline = tokio::time::Instant::now() + idle;
        }
    }
    state
        .finish(false)
        .map_err(|error| scrub_stream_error(error, api_key))
}

fn coded_error(code: &str, class: ErrorClass, message: impl Into<String>) -> StreamAttemptError {
    StreamAttemptError {
        error: AppError::coded(code, class, message),
        retryable: false,
        upstream_response_class: Some(class),
        retry_after: None,
        partial_content: String::new(),
        partial_reasoning: String::new(),
    }
}

fn scrub_stream_error(mut error: StreamAttemptError, secret: &str) -> StreamAttemptError {
    if secret.is_empty() {
        return error;
    }
    let detail = scrub_secrets(error.error.detail(), &[secret]);
    if detail != error.error.detail() {
        let (code, class) = (error.error.code().to_string(), error.error.class());
        error.error = AppError::coded(code, class, detail);
    }
    error.partial_content = scrub_secrets(&error.partial_content, &[secret]);
    error.partial_reasoning = scrub_secrets(&error.partial_reasoning, &[secret]);
    error
}

#[derive(Default)]
struct SseBuffer {
    line: Vec<u8>,
    data: Vec<u8>,
}

impl SseBuffer {
    fn consume(&mut self, bytes: &[u8]) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for chunk in bytes.split_inclusive(|byte| *byte == b'\n') {
            if self
                .line
                .len()
                .saturating_add(chunk.len())
                .saturating_add(self.data.len())
                > MAX_EVENT_BYTES
            {
                return Err("Chat Completions stream event exceeds the size limit".to_string());
            }
            self.line.extend_from_slice(chunk);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            self.line.pop();
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() {
                if !self.data.is_empty() {
                    let data = std::mem::take(&mut self.data);
                    out.push(
                        String::from_utf8(data)
                            .map_err(|_| "Chat Completions event is not UTF-8".to_string())?,
                    );
                }
            } else if let Some(value) = self.line.strip_prefix(b"data:") {
                let value = value.strip_prefix(b" ").unwrap_or(value);
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(value);
            }
            self.line.clear();
        }
        Ok(out)
    }
}

#[derive(Default)]
struct ToolCallAccum {
    id: String,
    name: String,
    arguments: String,
}

struct ChatAccumulator<'a> {
    on_accepted: Option<&'a (dyn Fn() -> AppResult<()> + Send + Sync)>,
    accepted: bool,
    progress: u64,
    content: String,
    reasoning: String,
    calls: BTreeMap<u64, ToolCallAccum>,
    usage: GatewayReportedUsage,
    finish_reason: Option<String>,
    done: bool,
}

impl<'a> ChatAccumulator<'a> {
    fn new(on_accepted: Option<&'a (dyn Fn() -> AppResult<()> + Send + Sync)>) -> Self {
        Self {
            on_accepted,
            accepted: false,
            progress: 0,
            content: String::new(),
            reasoning: String::new(),
            calls: BTreeMap::new(),
            usage: GatewayReportedUsage::default(),
            finish_reason: None,
            done: false,
        }
    }

    fn accept(&mut self) -> Result<(), StreamAttemptError> {
        if self.accepted {
            return Ok(());
        }
        self.accepted = true;
        if let Some(receiver) = self.on_accepted.take() {
            if let Err(error) = receiver() {
                return Err(StreamAttemptError {
                    error,
                    retryable: false,
                    upstream_response_class: None,
                    retry_after: None,
                    partial_content: self.content.clone(),
                    partial_reasoning: self.reasoning.clone(),
                });
            }
        }
        Ok(())
    }

    fn event(&mut self, data: &[u8], emit: OnDelta<'_>) -> Result<(), StreamAttemptError> {
        let value: Value = serde_json::from_slice(data).map_err(|error| {
            self.invalid_error(format!("Invalid Chat Completions data: {error}"))
        })?;
        if let Some(error) = value.get("error").filter(|value| !value.is_null()) {
            if let Some(failure) = crate::protocol::gateway_response_error(
                &json!({ "error": error }),
                &self.content,
                &self.reasoning,
            ) {
                return Err(failure.error);
            }
            return Err(self.invalid_error("Chat Completions stream returned an error"));
        }
        self.accept()?;
        self.progress = self.progress.saturating_add(1);

        if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
            self.usage = parse_usage(usage);
        }
        let Some(choice) = value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
        else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_string());
        }
        let Some(delta) = choice.get("delta").and_then(Value::as_object) else {
            return Ok(());
        };
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .or_else(|| delta.get("reasoning").and_then(Value::as_str))
            .or_else(|| delta.get("reasoning_text").and_then(Value::as_str))
        {
            if !reasoning.is_empty() {
                self.reasoning.push_str(reasoning);
                emit(reasoning, "");
            }
        }
        if let Some(content) = delta.get("content") {
            let content = content_text(content);
            if !content.is_empty() {
                self.content.push_str(&content);
                emit("", &content);
            }
        }
        if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (position, call) in tool_calls.iter().enumerate() {
                self.apply_tool_call(position, call)?;
            }
        }
        Ok(())
    }

    fn apply_tool_call(&mut self, position: usize, call: &Value) -> Result<(), StreamAttemptError> {
        let index = call
            .get("index")
            .and_then(Value::as_u64)
            .unwrap_or(position as u64);
        let entry = self.calls.entry(index).or_default();
        if let Some(id) = call
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            if entry.id.is_empty() {
                entry.id = id.to_string();
            } else if entry.id != id {
                return Err(self.invalid_error("Inconsistent Chat Completions tool call id"));
            }
        }
        let function = call.get("function").unwrap_or(call);
        if let Some(name) = function
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
        {
            entry.name.push_str(name);
        }
        if let Some(arguments) = function.get("arguments") {
            match arguments {
                Value::String(chunk) => entry.arguments.push_str(chunk),
                Value::Null => {}
                other => {
                    entry.arguments =
                        serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string());
                }
            }
        }
        Ok(())
    }

    fn finish(self, cancelled: bool) -> Result<StreamAttemptOutput, StreamAttemptError> {
        if !cancelled && !self.done && self.finish_reason.is_none() {
            return Err(
                self.invalid_error("Chat Completions stream closed before a terminal chunk")
            );
        }
        let mut calls = Vec::new();
        if !cancelled {
            for call in self.calls.values() {
                if call.id.is_empty() || call.name.is_empty() {
                    return Err(self
                        .invalid_error("Chat Completions completed with an unresolved tool call"));
                }
                let arguments = if call.arguments.trim().is_empty() {
                    "{}"
                } else {
                    call.arguments.as_str()
                };
                if serde_json::from_str::<Map<String, Value>>(arguments).is_err() {
                    return Err(self
                        .invalid_error("Chat Completions completed with invalid tool arguments"));
                }
            }
            calls = self
                .calls
                .into_values()
                .map(|mut call| {
                    if call.arguments.trim().is_empty() {
                        call.arguments = "{}".to_string();
                    }
                    ToolCallRequest {
                        id: call.id,
                        name: call.name,
                        arguments: call.arguments,
                    }
                })
                .collect();
        }
        let mut responses_output = Vec::new();
        if !cancelled {
            if !self.reasoning.is_empty() {
                responses_output.push(json!({
                    "type": "reasoning",
                    "summary": [{ "type": "summary_text", "text": self.reasoning }],
                }));
            }
            if !self.content.is_empty() {
                responses_output.push(json!({
                    "type": "message",
                    "role": "assistant",
                    "content": [{ "type": "output_text", "text": self.content }],
                }));
            }
            for call in &calls {
                responses_output.push(json!({
                    "type": "function_call",
                    "call_id": call.id,
                    "name": call.name,
                    "arguments": call.arguments,
                }));
            }
        }
        let output_limited = !cancelled && self.finish_reason.as_deref() == Some("length");
        Ok(StreamAttemptOutput {
            content: self.content,
            reasoning: self.reasoning,
            tool_calls: calls,
            reported_usage: self.usage,
            request_usages: vec![self.usage],
            cancelled,
            output_limited,
            responses_output,
            context_overflow: false,
            prompt_cache_key: PromptCacheKey::NotSent,
        })
    }

    fn invalid_error(&self, message: impl Into<String>) -> StreamAttemptError {
        StreamAttemptError {
            error: AppError::coded(CHAT_INVALID_STREAM, ErrorClass::Transient, message),
            retryable: false,
            upstream_response_class: Some(ErrorClass::Transient),
            retry_after: None,
            partial_content: self.content.clone(),
            partial_reasoning: self.reasoning.clone(),
        }
    }

    fn transport_error(&self, message: &str) -> StreamAttemptError {
        StreamAttemptError {
            error: AppError::coded(CHAT_INVALID_STREAM, ErrorClass::Transient, message),
            retryable: true,
            upstream_response_class: None,
            retry_after: None,
            partial_content: self.content.clone(),
            partial_reasoning: self.reasoning.clone(),
        }
    }

    fn timeout_error(&self) -> StreamAttemptError {
        StreamAttemptError {
            error: AppError::coded(
                CHAT_INVALID_STREAM,
                ErrorClass::Transient,
                "Chat Completions first-byte or stream idle timeout",
            ),
            retryable: true,
            upstream_response_class: None,
            retry_after: None,
            partial_content: self.content.clone(),
            partial_reasoning: self.reasoning.clone(),
        }
    }
}

#[derive(Default)]
struct AssistantDraft {
    text: String,
    reasoning: String,
    tool_calls: Vec<Value>,
}

fn convert_messages(
    req: &ModelStreamRequest<'_>,
    force_reasoning_field: bool,
) -> AppResult<Vec<Value>> {
    let mut messages = Vec::new();
    let mut assistant = AssistantDraft::default();
    if !req.instructions.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": req.instructions }));
    }
    for item in req.input.iter() {
        match item.get("type").and_then(Value::as_str) {
            Some("function_call") => assistant.tool_calls.push(chat_tool_call(item)?),
            Some("function_call_output") => {
                flush_assistant(&mut messages, &mut assistant, force_reasoning_field);
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": required_str(item, "call_id")?,
                    "content": tool_output_text(item.get("output").unwrap_or(&Value::Null)),
                }));
            }
            Some("reasoning") => {
                let text = reasoning_text(item);
                if !text.is_empty() {
                    assistant.reasoning.push_str(&text);
                }
            }
            Some("message") => {
                let message = item.get("message").unwrap_or(item);
                convert_message(
                    message,
                    &mut messages,
                    &mut assistant,
                    force_reasoning_field,
                )?;
            }
            _ if item.get("role").is_some() => {
                convert_message(item, &mut messages, &mut assistant, force_reasoning_field)?;
            }
            _ => {}
        }
    }
    flush_assistant(&mut messages, &mut assistant, force_reasoning_field);
    Ok(messages)
}

fn convert_message(
    item: &Value,
    messages: &mut Vec<Value>,
    assistant: &mut AssistantDraft,
    force_reasoning_field: bool,
) -> AppResult<()> {
    match item.get("role").and_then(Value::as_str).unwrap_or("user") {
        "assistant" => {
            if let Some(reasoning) = item.get("reasoning_content").and_then(Value::as_str) {
                assistant.reasoning.push_str(reasoning);
            }
            if let Some(reasoning) = item.get("reasoning").and_then(Value::as_str) {
                assistant.reasoning.push_str(reasoning);
            }
            if let Some(content) = item.get("content") {
                let text = content_text(content);
                if !text.is_empty() {
                    assistant.text.push_str(&text);
                }
            }
            if let Some(calls) = item.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    assistant.tool_calls.push(chat_tool_call(call)?);
                }
            }
        }
        "system" | "developer" => {
            flush_assistant(messages, assistant, force_reasoning_field);
            messages.push(json!({
                "role": "system",
                "content": content_text(item.get("content").unwrap_or(&Value::Null)),
            }));
        }
        "tool" => {
            flush_assistant(messages, assistant, force_reasoning_field);
            let call_id = item
                .get("tool_call_id")
                .or_else(|| item.get("call_id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call_id,
                "content": content_text(item.get("content").unwrap_or(&Value::Null)),
            }));
        }
        _ => {
            flush_assistant(messages, assistant, force_reasoning_field);
            messages.push(json!({
                "role": "user",
                "content": chat_user_content(item.get("content").unwrap_or(&Value::Null)),
            }));
        }
    }
    Ok(())
}

fn flush_assistant(
    messages: &mut Vec<Value>,
    assistant: &mut AssistantDraft,
    force_reasoning_field: bool,
) {
    if assistant.text.is_empty() && assistant.tool_calls.is_empty() {
        assistant.reasoning.clear();
        return;
    }
    let mut message = Map::new();
    message.insert("role".into(), Value::String("assistant".into()));
    message.insert("content".into(), Value::String(assistant.text.clone()));
    if !assistant.reasoning.is_empty()
        || (force_reasoning_field && !assistant.tool_calls.is_empty())
    {
        message.insert(
            "reasoning_content".into(),
            Value::String(assistant.reasoning.clone()),
        );
    }
    if !assistant.tool_calls.is_empty() {
        message.insert(
            "tool_calls".into(),
            Value::Array(std::mem::take(&mut assistant.tool_calls)),
        );
    }
    messages.push(Value::Object(message));
    assistant.text.clear();
    assistant.reasoning.clear();
}

fn chat_tool_call(item: &Value) -> AppResult<Value> {
    let call_id = item
        .get("call_id")
        .or_else(|| item.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| AppError::InvalidInput("Tool call is missing its call_id".into()))?;
    let function = item.get("function").unwrap_or(item);
    let name = function
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| AppError::InvalidInput("Tool call is missing its name".into()))?;
    let arguments = function
        .get("arguments")
        .map(arguments_to_string)
        .unwrap_or_else(|| "{}".to_string());
    Ok(json!({
        "id": call_id,
        "type": "function",
        "function": { "name": name, "arguments": arguments },
    }))
}

fn convert_tools(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function").unwrap_or(tool);
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())?;
            let parameters = function
                .get("parameters")
                .or_else(|| function.get("input_schema"))
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            let mut converted = Map::new();
            converted.insert("name".into(), Value::String(name.to_string()));
            if let Some(description) = function.get("description").and_then(Value::as_str) {
                converted.insert("description".into(), Value::String(description.to_string()));
            }
            converted.insert("parameters".into(), parameters);
            Some(json!({ "type": "function", "function": converted }))
        })
        .collect()
}

fn content_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| {
                part.get("text")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("refusal").and_then(Value::as_str))
                    .or(match part {
                        Value::String(text) => Some(text.as_str()),
                        _ => None,
                    })
            })
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(map) => map
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(String::new),
        _ => String::new(),
    }
}

fn chat_user_content(value: &Value) -> Value {
    let Value::Array(parts) = value else {
        return Value::String(content_text(value));
    };
    let mut chat_parts = Vec::new();
    let mut has_media = false;
    for part in parts {
        match part.get("type").and_then(Value::as_str) {
            Some("input_image") | Some("image_url") => {
                let url = part
                    .get("image_url")
                    .and_then(|image| {
                        image
                            .as_str()
                            .or_else(|| image.get("url").and_then(Value::as_str))
                    })
                    .or_else(|| part.get("url").and_then(Value::as_str));
                if let Some(url) = url {
                    has_media = true;
                    chat_parts.push(json!({ "type": "image_url", "image_url": { "url": url } }));
                }
            }
            _ => {
                let text = part
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("refusal").and_then(Value::as_str));
                if let Some(text) = text {
                    chat_parts.push(json!({ "type": "text", "text": text }));
                }
            }
        }
    }
    if has_media {
        Value::Array(chat_parts)
    } else {
        Value::String(
            chat_parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(""),
        )
    }
}

fn reasoning_text(item: &Value) -> String {
    if let Some(text) = item.get("text").and_then(Value::as_str) {
        return text.to_string();
    }
    if let Some(text) = item.get("reasoning_content").and_then(Value::as_str) {
        return text.to_string();
    }
    let mut text = String::new();
    for key in ["summary", "content"] {
        if let Some(parts) = item.get(key).and_then(Value::as_array) {
            for part in parts {
                if let Some(piece) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(piece);
                }
            }
        }
    }
    text
}

fn tool_output_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(_) => content_text(value),
        other => serde_json::to_string(other).unwrap_or_else(|_| String::new()),
    }
}

fn arguments_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "{}".to_string(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string()),
    }
}

fn required_str<'a>(value: &'a Value, key: &str) -> AppResult<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| AppError::InvalidInput(format!("Missing '{key}' in Chat Completions input")))
}

fn parse_usage(value: &Value) -> GatewayReportedUsage {
    let u32_field = |field: &str| {
        value
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
    };
    let cached = u32_field("prompt_cache_hit_tokens").or_else(|| {
        value
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
    });
    let reasoning = value
        .pointer("/completion_tokens_details/reasoning_tokens")
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok());
    GatewayReportedUsage {
        prompt_tokens: u32_field("prompt_tokens"),
        completion_tokens: u32_field("completion_tokens"),
        total_tokens: u32_field("total_tokens"),
        cached_tokens: cached,
        reasoning_tokens: reasoning,
    }
}

#[cfg(test)]
#[path = "chat_completions_tests.rs"]
mod tests;
