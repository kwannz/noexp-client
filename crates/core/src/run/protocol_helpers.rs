use serde_json::{json, Value};

use kernel::{Attachment, GatewayReportedUsage, Skill, TokenUsage};

use crate::context::stored_output::clip_chars;
use crate::prompt::CompiledPrompt;

pub(crate) fn is_browser_tool_enabled(preset: Option<&Skill>, enable_browser: bool) -> bool {
    if enable_browser {
        return true;
    }
    preset.is_some_and(|p| {
        p.enabled_tools
            .iter()
            .any(|t| t == "ego_lite_browser" || t == "ego_browser")
    })
}

pub(crate) fn response_input(compiled: &CompiledPrompt) -> Vec<Value> {
    compiled
        .messages
        .iter()
        .map(|message| response_message(&message.role, &message.content, &message.attachments))
        .collect()
}

pub(crate) fn response_message(role: &str, text: &str, attachments: &[Attachment]) -> Value {
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(json!({"type":"input_text","text":text}));
    }
    for image in attachments
        .iter()
        .filter(|a| a.kind == "image" && a.data_url_or_path.trim().starts_with("data:"))
    {
        content.push(json!({"type":"input_image","image_url":image.data_url_or_path.trim()}));
    }
    json!({"role":role,"content":content})
}

pub(crate) fn reported_token_usage(reported: GatewayReportedUsage) -> Option<TokenUsage> {
    if reported == GatewayReportedUsage::default() {
        return None;
    }
    Some(TokenUsage {
        prompt_tokens: reported.prompt_tokens,
        cached_tokens: reported.cached_tokens,
        reasoning_tokens: reported.reasoning_tokens,
        completion_tokens: reported.completion_tokens,
        total_tokens: reported.total_tokens,
        cost_usd: None,
    })
}

/// Instant title from the first line of the user's first message: keeps 48 chars and adds `...`
/// after them (trailing space dropped). This differs from `text_gen::truncate_title_chars`, which
/// fits model output and prompt context into a budget that already includes the marker.
pub(crate) fn derive_conversation_title(content: &str) -> Option<String> {
    let first_line = content.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return None;
    }
    let kept = clip_chars(first_line, 48, "");
    if kept.len() == first_line.len() {
        Some(kept)
    } else {
        Some(format!("{}...", kept.trim_end()))
    }
}

/// The estimated tokens of Responses input items a run added itself (function calls, their
/// outputs, injected messages, screenshots), which are not stored messages and so are not in
/// the stored budget (CTX-TRIG-01).
pub(crate) fn estimate_response_items_tokens(items: &[Value]) -> u32 {
    fn walk(value: &Value) -> u32 {
        match value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("input_image") {
                    return kernel::IMAGE_ATTACHMENT_TOKENS;
                }
                ["text", "output", "arguments", "name"]
                    .iter()
                    .filter_map(|key| map.get(*key).and_then(Value::as_str))
                    .map(kernel::estimate_tokens)
                    .sum::<u32>()
                    .saturating_add(map.get("content").map_or(0, |content| match content {
                        Value::String(text) => kernel::estimate_tokens(text),
                        other => walk(other),
                    }))
            }
            Value::Array(entries) => entries.iter().map(walk).fold(0, u32::saturating_add),
            _ => 0,
        }
    }
    items.iter().map(walk).fold(0, u32::saturating_add)
}
