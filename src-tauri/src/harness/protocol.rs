use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::harness::events::{emit_parsed_chunk, EventSink};
use crate::harness::runner::PreparedRun;
use crate::harness::think_tags::{ReasoningTimer, ThinkStreamParser};
use crate::models::{MessageNode, ModelSpec, ScenarioPreset};
use crate::prompt::{CompiledMessage, CompiledPrompt};

pub(crate) const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GatewayReportedUsage {
    pub(crate) prompt_tokens: Option<u32>,
    pub(crate) completion_tokens: Option<u32>,
    pub(crate) total_tokens: Option<u32>,
}

impl GatewayReportedUsage {
    pub(crate) fn accumulate(&mut self, other: Self) {
        if let Some(p) = other.prompt_tokens {
            self.prompt_tokens = Some(self.prompt_tokens.unwrap_or(0).saturating_add(p));
        }
        if let Some(c) = other.completion_tokens {
            self.completion_tokens = Some(self.completion_tokens.unwrap_or(0).saturating_add(c));
        }
        if let Some(t) = other.total_tokens {
            self.total_tokens = Some(self.total_tokens.unwrap_or(0).saturating_add(t));
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ToolCallRequest {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) arguments: String,
}

#[derive(Debug)]
pub(crate) struct StreamAttemptError {
    pub(crate) error: AppError,
    pub(crate) retryable: bool,
    pub(crate) partial_content: String,
    pub(crate) partial_reasoning: String,
}

#[derive(Debug)]
pub(crate) struct StreamAttemptOutput {
    pub(crate) content: String,
    pub(crate) reasoning: String,
    pub(crate) tool_calls: Vec<ToolCallRequest>,
    pub(crate) reported_usage: GatewayReportedUsage,
    pub(crate) cancelled: bool,
}

pub(crate) fn is_browser_tool_enabled(preset: Option<&ScenarioPreset>, enable_browser: bool) -> bool {
    if enable_browser {
        return true;
    }
    preset.is_some_and(|p| {
        p.enabled_tools
            .iter()
            .any(|t| t == "ego_lite_browser" || t == "ego_browser")
    })
}

pub(crate) fn build_openai_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    let mut tools = Vec::new();
    if enable_browser {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "ego_browser_run",
                "description": "Execute a compound batch of actions inside an isolated ego lite browser Space (navigate -> wait -> fill -> click -> snapshot).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "space_id": { "type": "string", "description": "Optional existing Space ID; allocated automatically if omitted." },
                        "actions": {
                            "type": "array",
                            "items": { "type": "object" },
                            "description": "Ordered BrowserAction pipeline."
                        },
                        "task_done_cleanup": { "type": "boolean", "description": "Set true on final step to burn-clean cached snapshot/screenshot." }
                    },
                    "required": ["actions"]
                }
            }
        }));
    }
    if enable_ssh {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "ssh_exec",
                "description": "Execute a shell command on a configured SSH host profile. Always inspect with read-only diagnostics before any mutating command; high-risk or read-only-violating commands require HITL approval.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "profile_id": { "type": "string", "description": "Target SSH profile ID (e.g. prod-app-01)." },
                        "command": { "type": "string", "description": "Shell command to execute remotely." }
                    },
                    "required": ["profile_id", "command"]
                }
            }
        }));
    }
    if enable_browser || enable_ssh || has_offloaded_refs {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "fetch_ref",
                "description": "Retrieve the full raw payload of an offloaded large tool or SSH output by ref_id.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ref_id": { "type": "string", "description": "Offloaded reference ID (e.g. ref_ssh_... or ref_tool_...)." }
                    },
                    "required": ["ref_id"]
                }
            }
        }));
    }
    tools
}

pub(crate) fn build_claude_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    let mut tools = Vec::new();
    if enable_browser {
        tools.push(json!({
            "name": "ego_browser_run",
            "description": "Execute a compound batch of actions inside an isolated ego lite browser Space (navigate -> wait -> fill -> click -> snapshot).",
            "input_schema": {
                "type": "object",
                "properties": {
                    "space_id": { "type": "string" },
                    "actions": { "type": "array", "items": { "type": "object" } },
                    "task_done_cleanup": { "type": "boolean" }
                },
                "required": ["actions"]
            }
        }));
    }
    if enable_ssh {
        tools.push(json!({
            "name": "ssh_exec",
            "description": "Execute a shell command on a configured SSH host profile. Inspect with read-only diagnostics first; high-risk or read-only-violating commands require HITL approval.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "profile_id": { "type": "string" },
                    "command": { "type": "string" }
                },
                "required": ["profile_id", "command"]
            }
        }));
    }
    if enable_browser || enable_ssh || has_offloaded_refs {
        tools.push(json!({
            "name": "fetch_ref",
            "description": "Retrieve the full raw payload of an offloaded large tool or SSH output by ref_id.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "ref_id": { "type": "string" }
                },
                "required": ["ref_id"]
            }
        }));
    }
    tools
}

pub(crate) fn parse_data_url(data_url: &str) -> Option<(String, String)> {
    let stripped = data_url.trim().strip_prefix("data:")?;
    let (meta, data) = stripped.split_once(";base64,")?;
    let media_type = meta.trim();
    let payload = data.trim();
    if media_type.is_empty() || payload.is_empty() {
        return None;
    }
    Some((media_type.to_string(), payload.to_string()))
}

pub(crate) fn build_openai_message_content(msg: &CompiledMessage) -> Value {
    let image_urls: Vec<&str> = msg
        .attachments
        .iter()
        .filter(|att| att.kind == "image" && att.data_url_or_path.trim().starts_with("data:"))
        .map(|att| att.data_url_or_path.trim())
        .collect();

    if image_urls.is_empty() {
        return Value::String(msg.content.clone());
    }

    let mut parts: Vec<Value> = Vec::with_capacity(image_urls.len() + 1);
    if !msg.content.is_empty() {
        parts.push(json!({
            "type": "text",
            "text": msg.content,
        }));
    }
    for url in image_urls {
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": url },
        }));
    }
    Value::Array(parts)
}

pub(crate) fn build_claude_message_content(msg: &CompiledMessage) -> Value {
    let parsed_images: Vec<(String, String)> = msg
        .attachments
        .iter()
        .filter(|att| att.kind == "image")
        .filter_map(|att| parse_data_url(&att.data_url_or_path))
        .collect();

    if parsed_images.is_empty() {
        return Value::String(msg.content.clone());
    }

    let mut blocks: Vec<Value> = Vec::with_capacity(parsed_images.len() + 1);
    if !msg.content.is_empty() {
        blocks.push(json!({
            "type": "text",
            "text": msg.content,
        }));
    }
    for (media_type, data) in parsed_images {
        blocks.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": media_type,
                "data": data,
            }
        }));
    }
    Value::Array(blocks)
}

pub(crate) fn build_initial_openai_messages(compiled: &CompiledPrompt) -> Vec<Value> {
    let mut messages = Vec::with_capacity(compiled.messages.len() + 1);
    messages.push(json!({
        "role": "system",
        "content": compiled.system_prompt,
    }));
    for msg in &compiled.messages {
        messages.push(json!({
            "role": msg.role,
            "content": build_openai_message_content(msg),
        }));
    }
    messages
}

pub(crate) fn build_initial_claude_messages(compiled: &CompiledPrompt) -> (String, Vec<Value>) {
    let mut system_parts = vec![compiled.system_prompt.clone()];
    let mut claude_messages: Vec<Value> = Vec::new();
    for msg in &compiled.messages {
        match msg.role.as_str() {
            "system" => system_parts.push(msg.content.clone()),
            "assistant" => claude_messages.push(json!({
                "role": "assistant",
                "content": build_claude_message_content(msg),
            })),
            "tool" => claude_messages.push(json!({
                "role": "user",
                "content": format!("[Tool Result]\n{}", msg.content),
            })),
            _ => claude_messages.push(json!({
                "role": "user",
                "content": build_claude_message_content(msg),
            })),
        }
    }
    (system_parts.join("\n\n"), claude_messages)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn process_openai_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) -> AppResult<Option<bool>> {
    if line.is_empty() || line.starts_with(':') {
        return Ok(None);
    }
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }
    if payload == "[DONE]" {
        return Ok(Some(true));
    }

    let value: Value = serde_json::from_str(payload)
        .map_err(|e| AppError::Gateway(format!("Invalid OpenAI SSE JSON chunk: {e}")))?;

    if let Some(err_msg) = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
    {
        return Err(AppError::Gateway(format!("Gateway stream error: {err_msg}")));
    }

    if let Some(usage_obj) = value.get("usage").and_then(Value::as_object) {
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

    if let Some(delta) = value.pointer("/choices/0/delta") {
        if let Some(reasoning_piece) = delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .or_else(|| delta.get("reasoning").and_then(Value::as_str))
        {
            let parsed = parser.push_reasoning(reasoning_piece);
            emit_parsed_chunk(
                parsed,
                content_buf,
                reasoning_buf,
                reasoning_timer,
                prepared,
                sink,
            );
        }
        if let Some(content_piece) = delta.get("content").and_then(Value::as_str) {
            let parsed = parser.push_content(content_piece);
            emit_parsed_chunk(
                parsed,
                content_buf,
                reasoning_buf,
                reasoning_timer,
                prepared,
                sink,
            );
        }
        if let Some(tc_arr) = delta.get("tool_calls").and_then(Value::as_array) {
            for item in tc_arr {
                let idx = item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let entry = tool_calls_map.entry(idx).or_default();
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        entry.id = id.to_string();
                    }
                }
                if let Some(func) = item.get("function") {
                    if let Some(name) = func.get("name").and_then(Value::as_str) {
                        entry.name.push_str(name);
                    }
                    if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                        entry.arguments.push_str(args);
                    }
                }
            }
        }
    }

    Ok(Some(false))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn process_claude_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) -> AppResult<Option<bool>> {
    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
        return Ok(None);
    }
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }

    let value: Value = serde_json::from_str(payload)
        .map_err(|e| AppError::Gateway(format!("Invalid Claude SSE JSON chunk: {e}")))?;

    let event_type = value.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "message_start" => {
            if let Some(input_tokens) = value
                .pointer("/message/usage/input_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.prompt_tokens = Some(input_tokens as u32);
            }
            if let Some(output_tokens) = value
                .pointer("/message/usage/output_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.completion_tokens = Some(output_tokens as u32);
            }
        }
        "content_block_start" => {
            if let Some(block) = value.get("content_block") {
                if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    let idx = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let id = block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let initial_args = match block.get("input") {
                        Some(Value::Object(map)) if !map.is_empty() => {
                            serde_json::to_string(map).unwrap_or_default()
                        }
                        _ => String::new(),
                    };
                    tool_calls_map.insert(
                        idx,
                        ToolCallRequest {
                            id,
                            name,
                            arguments: initial_args,
                        },
                    );
                }
            }
        }
        "content_block_delta" => {
            if let Some(delta) = value.get("delta") {
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                match delta_type {
                    "thinking_delta" => {
                        if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                            let parsed = parser.push_reasoning(thinking);
                            emit_parsed_chunk(
                                parsed,
                                content_buf,
                                reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                    "text_delta" => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            let parsed = parser.push_content(text);
                            emit_parsed_chunk(
                                parsed,
                                content_buf,
                                reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                    "input_json_delta" => {
                        if let Some(partial) = delta.get("partial_json").and_then(Value::as_str) {
                            let idx =
                                value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let entry = tool_calls_map.entry(idx).or_default();
                            entry.arguments.push_str(partial);
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(input_tokens) = value
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.prompt_tokens = Some(input_tokens as u32);
            }
            if let Some(output_tokens) = value
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.completion_tokens = Some(output_tokens as u32);
            }
        }
        "message_stop" => return Ok(Some(true)),
        "error" => {
            let msg = value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown Claude SSE error");
            return Err(AppError::Gateway(format!("Claude stream error: {msg}")));
        }
        _ => {}
    }

    Ok(Some(false))
}

pub(crate) fn slice_history_before_assistant(
    active_path: &[MessageNode],
    assistant_message_id: &str,
) -> Vec<MessageNode> {
    if let Some(pos) = active_path
        .iter()
        .position(|node| node.id == assistant_message_id)
    {
        active_path[..pos].to_vec()
    } else {
        active_path.to_vec()
    }
}

pub(crate) fn is_claude_provider(model_spec: Option<&ModelSpec>, model_id: &str) -> bool {
    if let Some(spec) = model_spec {
        spec.provider.eq_ignore_ascii_case("claude")
            || spec.provider.eq_ignore_ascii_case("anthropic")
    } else {
        model_id.to_lowercase().starts_with("claude")
    }
}

/// Routes to native Anthropic `/v1/messages` (`x-api-key`) only when `gateway_base_url`
/// explicitly targets Anthropic (`anthropic`) or ends with `/messages`. OpenAI-compatible
/// aggregation gateways (e.g., `ai.noexp.net/v1`, One-API, OpenRouter) route all models
/// through `/v1/chat/completions` (`Authorization: Bearer`).
pub(crate) fn should_use_native_claude_api(
    gateway_base_url: &str,
    model_spec: Option<&ModelSpec>,
    model_id: &str,
) -> bool {
    let base = gateway_base_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if base.ends_with("/messages") {
        return true;
    }
    if base.contains("anthropic") {
        return is_claude_provider(model_spec, model_id);
    }
    false
}

pub(crate) fn is_stream_options_rejection(err: &AppError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("http 400")
        && (msg.contains("stream_options")
            || msg.contains("include_usage")
            || msg.contains("unknown field")
            || msg.contains("extra_forbidden")
            || msg.contains("unrecognized"))
}

pub(crate) fn resolve_openai_chat_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

pub(crate) fn resolve_claude_messages_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

pub(crate) fn resolve_models_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/models") {
        base.to_string()
    } else if let Some(prefix) = base.strip_suffix("/chat/completions") {
        format!("{prefix}/models")
    } else if let Some(prefix) = base.strip_suffix("/messages") {
        format!("{prefix}/models")
    } else if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}
