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

/// The Responses input of a compiled prompt: each message, after the run items its reply sends
/// again (CTX-ITEMS-01). A reply with no text of its own sends only those items.
pub(crate) fn response_input(compiled: &CompiledPrompt) -> Vec<Value> {
    let mut input = Vec::with_capacity(compiled.messages.len());
    for message in &compiled.messages {
        input.extend(message.replay.iter().cloned());
        if !message.replay.is_empty()
            && message.content.trim().is_empty()
            && message.attachments.is_empty()
        {
            continue;
        }
        input.push(response_message(
            &message.role,
            &message.content,
            &message.attachments,
        ));
    }
    input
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{compile_prompt_with_segments, PromptCompileInput};
    use kernel::{GlobalConfig, MessageNode};

    #[test]
    fn creao_02_attached_text_files_reach_the_model_as_untrusted_user_content() {
        // "composer-content-中文\n" as the composer stores it: the file's bytes in a data URL.
        let text_file = Attachment {
            id: "t".into(),
            kind: "file".into(),
            name: "notes.md".into(),
            mime_type: "text/markdown".into(),
            data_url_or_path: "data:text/markdown;base64,Y29tcG9zZXItY29udGVudC3kuK3mlocK".into(),
            size_bytes: 23,
        };
        // A stored path is history from before CREAO-02: only its name is listed, nothing is opened.
        let old_path = Attachment {
            id: "p".into(),
            name: "Cargo.toml".into(),
            data_url_or_path: "/tmp/Cargo.toml".into(),
            ..text_file.clone()
        };
        let mut node: MessageNode = serde_json::from_value(json!({
            "id": "n", "conversationId": "c", "parentId": null, "childrenIds": [], "activeChildId": null,
            "role": "user", "model": null, "content": "Read these", "reasoning": null,
            "mutedFromContext": false, "tokenCount": 0, "attachments": [], "tokenUsage": null,
            "createdAt": "2026-12-03T00:00:00Z"
        }))
        .unwrap();
        node.attachments = vec![text_file, old_path];
        let config = GlobalConfig::default();
        let nodes = [node];
        let compiled = compile_prompt_with_segments(&PromptCompileInput {
            config: &config,
            preset: None,
            rolling_summary: None,
            active_path: &nodes,
            segments: &[],
            rag_docs: &[],
            stored_outputs_count: 0,
            context_window: 128_000,
            calibration_factor: 1.0,
            window_is_estimated: false,
            enable_thinking: false,
            enable_browser: false,
            mode: config.default_permission_mode,
            runtime_info: "",
            project_context: None,
            active_plan: None,
        });
        let wire = response_input(&compiled);
        let user = wire
            .iter()
            .find(|m| m["role"] == "user")
            .expect("user message");
        let text = user["content"][0]["text"].as_str().expect("input_text");
        let block = text
            .find("<untrusted_attachment>")
            .expect("wrapped attachment");
        assert!(text[block..].contains("notes.md"), "{text}");
        assert!(text[block..].contains("composer-content-中文"), "{text}");
        assert!(
            text.contains("- file: Cargo.toml (text/markdown, "),
            "{text}"
        );
        assert_eq!(text.matches("<untrusted_attachment>").count(), 1, "{text}");
    }
}
