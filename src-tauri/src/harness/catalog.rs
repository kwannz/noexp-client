use std::time::Duration;

use serde_json::Value;

use crate::context::estimate_tokens;
use crate::error::{AppError, AppResult};
use crate::harness::protocol::{resolve_models_url, GatewayReportedUsage};
use crate::models::{find_model, GlobalConfig, ModelSpec, TokenUsage};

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

/// Discovers live models from an OpenAI-compatible gateway (`GET {base}/v1/models`),
/// merging curated metadata from `default_models()` and synthesizing clean `ModelSpec`
/// entries for dynamic models (e.g. `gpt-6-luna`, `gpt-6.1-terra`, `gpt-4o`).
pub async fn sync_gateway_models(
    client: &reqwest::Client,
    config: &GlobalConfig,
) -> AppResult<Vec<ModelSpec>> {
    if config.gateway_base_url.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "gatewayBaseUrl cannot be empty".to_string(),
        ));
    }
    if config.api_key.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "apiKey must be configured before syncing gateway models".to_string(),
        ));
    }

    let url = resolve_models_url(&config.gateway_base_url);
    let response = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .bearer_auth(config.api_key.trim())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| AppError::Gateway(format!("Failed to query gateway models at {url}: {e}")))?;

    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let body = response.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| body.trim().chars().take(200).collect());
        return Err(AppError::Gateway(if detail.is_empty() {
            format!("Gateway /v1/models returned HTTP {code}")
        } else {
            format!("Gateway /v1/models returned HTTP {code}: {detail}")
        }));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|e| AppError::Gateway(format!("Invalid JSON from gateway /v1/models: {e}")))?;

    let raw_items = payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.get("models").and_then(Value::as_array))
        .ok_or_else(|| {
            AppError::Gateway("Gateway /v1/models response missing 'data' array".to_string())
        })?;

    let mut seen: Vec<String> = Vec::new();
    let mut specs: Vec<ModelSpec> = Vec::new();
    for item in raw_items {
        let Some(raw_id) = item
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| item.as_str())
        else {
            continue;
        };
        let id = raw_id.trim();
        if id.is_empty() || seen.iter().any(|s| s == id) {
            continue;
        }
        seen.push(id.to_string());

        let display_name = item
            .get("display_name")
            .and_then(Value::as_str)
            .or_else(|| item.get("displayName").and_then(Value::as_str))
            .or_else(|| item.get("name").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let owned_by = item
            .get("owned_by")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let explicit_ctx = item
            .get("context_window")
            .or_else(|| item.get("context_length"))
            .or_else(|| item.get("max_model_len"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0);

        let mut spec = find_model(id)
            .unwrap_or_else(|| synthesize_model_spec(id, display_name, owned_by, explicit_ctx));
        if let Some(name) = display_name {
            spec.name = name.to_string();
        }
        if let Some(ctx) = explicit_ctx {
            spec.context_window = ctx;
        }
        specs.push(spec);
    }

    if specs.is_empty() {
        return Err(AppError::Gateway(
            "Gateway /v1/models returned an empty model list".to_string(),
        ));
    }

    Ok(specs)
}

pub(crate) fn synthesize_model_spec(
    id: &str,
    display_name: Option<&str>,
    owned_by: Option<&str>,
    explicit_ctx: Option<u32>,
) -> ModelSpec {
    let lower = id.to_ascii_lowercase();
    let owned = owned_by.unwrap_or("").to_ascii_lowercase();
    let provider = if lower.contains("claude") || owned.contains("anthropic") {
        "claude".to_string()
    } else if lower.contains("gemini") || owned.contains("google") {
        "google".to_string()
    } else if lower.contains("deepseek") || owned.contains("deepseek") {
        "deepseek".to_string()
    } else if !owned.is_empty() && owned != "system" && owned != "organization-owner" {
        owned
    } else {
        "openai".to_string()
    };

    let mut tags: Vec<String> = Vec::new();
    if lower.contains("r1")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.contains("think")
        || lower.contains("reason")
        || lower.contains("astra")
        || lower.contains("sol")
        || lower.contains("claude")
        || lower.contains("gemini-2.5")
    {
        tags.push("Reasoning".to_string());
    }
    if lower.contains("gpt-4o")
        || lower.contains("gpt-4.1")
        || lower.contains("gpt-5")
        || lower.contains("gpt-6")
        || lower.contains("claude")
        || lower.contains("gemini")
        || lower.contains("vision")
    {
        tags.push("Vision".to_string());
    }
    if lower.contains("gpt") || lower.contains("claude") || lower.contains("gemini") {
        tags.push("Tools".to_string());
    }
    if lower.contains("mini")
        || lower.contains("nano")
        || lower.contains("luna")
        || lower.contains("flash")
        || lower.contains("haiku")
    {
        tags.push("Fast".to_string());
    }
    if lower.contains("coder") || lower.contains("code") || lower.contains("terra") {
        tags.push("Code".to_string());
    }
    if tags.is_empty() {
        tags.push("Gateway".to_string());
    }

    let context_window = explicit_ctx.unwrap_or_else(|| {
        if lower.contains("gemini-2.5") || lower.contains("gpt-4.1") {
            1_000_000
        } else if lower.contains("claude") || lower.contains("gpt-6") || lower.starts_with("o3") {
            200_000
        } else {
            128_000
        }
    });

    let (input_price_per_1k, output_price_per_1k, billing_multiplier) = match lower.as_str() {
        "gpt-6-luna" => (0.00006, 0.0003, 0.2),
        "gpt-6.1-terra" => (0.0006, 0.003, 0.5),
        "gpt-6-sol" | "gpt-6.1-sol" | "gpt-6.2-sol" => (0.0012, 0.006, 1.0),
        "gpt-6.2-astra" => (0.0048, 0.024, 2.5),
        s if s.contains("mini") || s.contains("flash") || s.contains("haiku") => {
            (0.00015, 0.0006, 0.3)
        }
        _ => (FALLBACK_INPUT_PRICE_PER_1K, FALLBACK_OUTPUT_PRICE_PER_1K, 1.0),
    };

    ModelSpec {
        id: id.to_string(),
        name: display_name.unwrap_or(id).to_string(),
        provider,
        tags,
        billing_multiplier,
        context_window,
        input_price_per_1k,
        output_price_per_1k,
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
