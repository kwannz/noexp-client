use serde_json::{json, Value};

use kernel::{
    Attachment, GatewayReportedUsage, Skill, TokenUsage,
};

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
    compiled.messages.iter().map(|message| response_message(&message.role, &message.content, &message.attachments)).collect()
}

pub(crate) fn response_message(role: &str, text: &str, attachments: &[Attachment]) -> Value {
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(json!({"type":"input_text","text":text}));
    }
    for image in attachments.iter().filter(|a| a.kind == "image" && a.data_url_or_path.trim().starts_with("data:")) {
        content.push(json!({"type":"input_image","image_url":image.data_url_or_path.trim()}));
    }
    json!({"role":role,"content":content})
}

pub(crate) fn reported_token_usage(reported: GatewayReportedUsage) -> Option<TokenUsage> {
    if reported == GatewayReportedUsage::default() { return None; }
    Some(TokenUsage {prompt_tokens:reported.prompt_tokens,completion_tokens:reported.completion_tokens,
        total_tokens:reported.total_tokens,cost_usd:None})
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

