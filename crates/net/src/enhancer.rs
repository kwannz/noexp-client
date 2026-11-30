use std::time::Duration;

use serde_json::json;

use kernel::{GlobalConfig, ScenarioPreset};

use crate::protocol::{
    resolve_claude_messages_url, resolve_openai_chat_url, should_use_native_claude_api,
    ANTHROPIC_VERSION,
};

const ENHANCER_TIMEOUT_SECS: u64 = 12;

pub async fn request_gateway_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    raw_prompt: &str,
    preset: Option<&ScenarioPreset>,
) -> Option<String> {
    if config.api_key.trim().is_empty() || config.gateway_base_url.trim().is_empty() {
        return None;
    }

    let model_id = if config.default_model.trim().is_empty() {
        "gpt-4.1"
    } else {
        config.default_model.trim()
    };
    let use_native_claude =
        should_use_native_claude_api(&config.gateway_base_url, None, model_id);

    let preset_hint = preset
        .map(|p| format!("Scenario preset: {} — {}", p.title, p.subtitle))
        .unwrap_or_else(|| "Scenario preset: General Engineering & Analysis".to_string());

    let system_instruction = "You are a precision Prompt Enhancer. Rewrite the user's raw prompt into a clear, actionable prompt organized into four concise Markdown sections: `## Context`, `## Goal`, `## Constraints`, and `## Expected Output`. Preserve the user's original language and intent without inventing unrequested scope. Output ONLY the enhanced prompt.";
    let user_payload = format!("{preset_hint}\n\nRaw prompt:\n{}", raw_prompt.trim());

    if use_native_claude {
        request_claude_enhancement(client, config, model_id, system_instruction, &user_payload)
            .await
    } else {
        request_openai_enhancement(client, config, model_id, system_instruction, &user_payload)
            .await
    }
}

async fn request_openai_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> Option<String> {
    let url = resolve_openai_chat_url(&config.gateway_base_url);
    let body = json!({
        "model": model_id,
        "stream": false,
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": system_instruction },
            { "role": "user", "content": user_payload }
        ]
    });

    let response = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .bearer_auth(config.api_key.trim())
        .json(&body)
        .send()
        .await
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let payload: serde_json::Value = response.json().await.ok()?;
    payload
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
}

async fn request_claude_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> Option<String> {
    let url = resolve_claude_messages_url(&config.gateway_base_url);
    let body = json!({
        "model": model_id,
        "max_tokens": 1024,
        "stream": false,
        "system": system_instruction,
        "messages": [
            { "role": "user", "content": user_payload }
        ]
    });

    let response = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .header("x-api-key", config.api_key.trim())
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&body)
        .send()
        .await
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let payload: serde_json::Value = response.json().await.ok()?;
    let blocks = payload.get("content")?.as_array()?;
    let combined: String = blocks
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("");
    if combined.is_empty() {
        None
    } else {
        Some(combined)
    }
}
