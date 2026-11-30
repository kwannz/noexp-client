use serde_json::{json, Value};

use kernel::{
    estimate_tokens, GatewayReportedUsage, MessageNode, ModelSpec, ScenarioPreset, TokenUsage,
};

use crate::prompt::{CompiledMessage, CompiledPrompt};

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


const FALLBACK_INPUT_PRICE_PER_1K: f64 = 0.002;
const FALLBACK_OUTPUT_PRICE_PER_1K: f64 = 0.008;

pub(crate) fn compute_token_usage(
    fallback_prompt_tokens: u32,
    content: &str,
    reasoning: &str,
    reported: GatewayReportedUsage,
    model_spec: Option<&ModelSpec>,
) -> TokenUsage {
    let prompt_tokens = reported
        .prompt_tokens
        .filter(|&v| v > 0)
        .unwrap_or(fallback_prompt_tokens);
    let completion_tokens = reported
        .completion_tokens
        .filter(|&v| v > 0)
        .unwrap_or_else(|| estimate_tokens(content).saturating_add(estimate_tokens(reasoning)));
    let total_tokens = reported
        .total_tokens
        .filter(|&v| v > 0)
        .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));

    let (input_price, output_price, multiplier) = match model_spec {
        Some(spec) => (
            spec.input_price_per_1k,
            spec.output_price_per_1k,
            spec.billing_multiplier,
        ),
        None => (FALLBACK_INPUT_PRICE_PER_1K, FALLBACK_OUTPUT_PRICE_PER_1K, 1.0),
    };

    let raw_cost = ((f64::from(prompt_tokens) / 1000.0) * input_price
        + (f64::from(completion_tokens) / 1000.0) * output_price)
        * multiplier;
    let cost_usd = if raw_cost.is_finite() && raw_cost > 0.0 {
        (raw_cost * 1_000_000.0).round() / 1_000_000.0
    } else {
        0.0
    };

    TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cost_usd,
    }
}


pub(crate) fn derive_conversation_title(content: &str) -> Option<String> {
    let first_line = content.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return None;
    }
    let truncated: String = first_line.chars().take(48).collect();
    if first_line.chars().count() > 48 {
        Some(format!("{}...", truncated.trim_end()))
    } else {
        Some(truncated)
    }
}

