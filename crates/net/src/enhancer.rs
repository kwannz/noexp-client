use std::time::Duration;

use serde_json::json;

use kernel::{AppError, AppResult, ErrorClass, GlobalConfig, ScenarioPreset};

use crate::protocol::{
    resolve_claude_messages_url, resolve_openai_chat_url, should_use_native_claude_api,
    ANTHROPIC_VERSION,
};

const ENHANCER_TIMEOUT_SECS: u64 = 12;

/// Returns true when `gateway_base_url` points to a local loopback endpoint (e.g. Ollama/vLLM)
/// where an empty API key is valid.
pub fn is_loopback_gateway_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    let Some(host_raw) = parsed.host_str() else {
        return false;
    };
    let host = host_raw
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host == "localhost"
        || host == "ip6-localhost"
        || host == "ip6-loopback"
        || host.ends_with(".localhost")
    {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    false
}

/// Calls the configured model gateway to enhance `raw_prompt` (T-08 / Section 6.4).
/// Never silently swallows configuration, network, HTTP, or payload errors.
pub async fn request_gateway_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    raw_prompt: &str,
    preset: Option<&ScenarioPreset>,
) -> AppResult<String> {
    if config.gateway_base_url.trim().is_empty()
        || (config.api_key.trim().is_empty() && !is_loopback_gateway_url(&config.gateway_base_url))
    {
        return Err(AppError::coded(
            "NET-030",
            ErrorClass::UserFixable,
            "Gateway URL and API key must be configured before enhancing prompts.",
        ));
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

async fn read_error_snippet(response: reqwest::Response, status_code: u16) -> String {
    match response.text().await {
        Ok(text) => text.trim().chars().take(240).collect(),
        Err(err) => {
            tracing::warn!(
                code = "NET-032",
                status = status_code,
                error = %err,
                "Failed to read prompt enhancement error response body"
            );
            String::new()
        }
    }
}

/// Returns true for OpenAI reasoning models (`o1`, `o3`, `o3-mini`, `o4-mini`, etc.)
/// that reject custom `temperature` parameters with HTTP 400.
pub fn is_openai_reasoning_model(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    base == "o1"
        || base.starts_with("o1-")
        || base == "o3"
        || base.starts_with("o3-")
        || base == "o4"
        || base.starts_with("o4-")
}

async fn request_openai_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> AppResult<String> {
    let url = resolve_openai_chat_url(&config.gateway_base_url);
    let mut body = json!({
        "model": model_id,
        "stream": false,
        "messages": [
            { "role": "system", "content": system_instruction },
            { "role": "user", "content": user_payload }
        ]
    });
    if !is_openai_reasoning_model(model_id) {
        if let Some(obj) = body.as_object_mut() {
            obj.insert("temperature".to_string(), json!(0.2));
        }
    }

    let mut req_builder = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .json(&body);
    if !config.api_key.trim().is_empty() {
        req_builder = req_builder.bearer_auth(config.api_key.trim());
    }
    let response = req_builder
        .send()
        .await
        .map_err(|err| {
            AppError::coded(
                "NET-031",
                ErrorClass::Transient,
                format!("Prompt enhancement request failed: {err}"),
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let snippet = read_error_snippet(response, code).await;
        let detail = if snippet.is_empty() {
            format!("Prompt enhancement gateway returned HTTP {code}")
        } else {
            format!("Prompt enhancement gateway returned HTTP {code}: {snippet}")
        };
        let class = if code == 401 || code == 403 || code == 404 {
            ErrorClass::UserFixable
        } else {
            ErrorClass::Transient
        };
        return Err(AppError::coded("NET-032", class, detail));
    }

    let payload: serde_json::Value = response.json().await.map_err(|err| {
        AppError::coded(
            "NET-033",
            ErrorClass::Transient,
            format!("Prompt enhancement response was not valid JSON: {err}"),
        )
    })?;
    if let Some(err_msg) = crate::protocol::extract_json_error_message(&payload) {
        return Err(AppError::coded(
            "NET-032",
            ErrorClass::UserFixable,
            format!("Prompt enhancement gateway error: {err_msg}"),
        ));
    }

    let content = payload
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::coded(
                "NET-033",
                ErrorClass::Transient,
                "Gateway returned an empty enhanced prompt response.",
            )
        })?;
    Ok(content.to_string())
}

async fn request_claude_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> AppResult<String> {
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

    let mut req_builder = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&body);
    if !config.api_key.trim().is_empty() {
        req_builder = req_builder.header("x-api-key", config.api_key.trim());
    }
    let response = req_builder
        .send()
        .await
        .map_err(|err| {
            AppError::coded(
                "NET-031",
                ErrorClass::Transient,
                format!("Prompt enhancement request failed: {err}"),
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let snippet = read_error_snippet(response, code).await;
        let detail = if snippet.is_empty() {
            format!("Prompt enhancement gateway returned HTTP {code}")
        } else {
            format!("Prompt enhancement gateway returned HTTP {code}: {snippet}")
        };
        let class = if code == 401 || code == 403 || code == 404 {
            ErrorClass::UserFixable
        } else {
            ErrorClass::Transient
        };
        return Err(AppError::coded("NET-032", class, detail));
    }

    let payload: serde_json::Value = response.json().await.map_err(|err| {
        AppError::coded(
            "NET-033",
            ErrorClass::Transient,
            format!("Prompt enhancement response was not valid JSON: {err}"),
        )
    })?;
    if let Some(err_msg) = crate::protocol::extract_json_error_message(&payload) {
        return Err(AppError::coded(
            "NET-032",
            ErrorClass::UserFixable,
            format!("Prompt enhancement gateway error: {err_msg}"),
        ));
    }

    let blocks = payload
        .get("content")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            AppError::coded(
                "NET-033",
                ErrorClass::Transient,
                "Gateway returned an unexpected Claude prompt enhancement payload.",
            )
        })?;
    let combined: String = blocks
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("");
    let trimmed = combined.trim();
    if trimmed.is_empty() {
        Err(AppError::coded(
            "NET-033",
            ErrorClass::Transient,
            "Gateway returned an empty enhanced prompt response.",
        ))
    } else {
        Ok(trimmed.to_string())
    }
}
