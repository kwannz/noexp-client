use std::collections::BTreeMap;

use serde_json::Value;

use kernel::{AppError, AppResult, GatewayReportedUsage, ToolCallRequest};

use crate::think_tags::{ParsedChunk, ThinkStreamParser};

pub const ANTHROPIC_VERSION: &str = "2023-06-01";

fn forward_chunk(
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

#[allow(clippy::too_many_arguments)]
pub fn process_openai_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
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
            forward_chunk(parsed, content_buf, reasoning_buf, on_parsed);
        }
        if let Some(content_piece) = delta.get("content").and_then(Value::as_str) {
            let parsed = parser.push_content(content_piece);
            forward_chunk(parsed, content_buf, reasoning_buf, on_parsed);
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
pub fn process_claude_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    on_parsed: &(dyn Fn(&str, &str) + Send + Sync),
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
                            forward_chunk(parsed, content_buf, reasoning_buf, on_parsed);
                        }
                    }
                    "text_delta" => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            let parsed = parser.push_content(text);
                            forward_chunk(parsed, content_buf, reasoning_buf, on_parsed);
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

pub use kernel::{is_claude_provider, should_use_native_claude_api};

pub fn is_stream_options_rejection(err: &AppError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("http 400")
        && (msg.contains("stream_options")
            || msg.contains("include_usage")
            || msg.contains("unknown field")
            || msg.contains("extra_forbidden")
            || msg.contains("unrecognized"))
}

pub fn resolve_openai_chat_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

pub fn resolve_claude_messages_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

pub fn resolve_models_url(base_url: &str) -> String {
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
