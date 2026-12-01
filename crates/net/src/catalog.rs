use std::time::Duration;

use serde_json::Value;

use crate::protocol::resolve_models_url;
use kernel::{AppError, AppResult, ErrorClass, GlobalConfig, ModelSpec, ReasoningEffort};

const FALLBACK_INPUT_PRICE_PER_1K: f64 = 0.002;
const FALLBACK_OUTPUT_PRICE_PER_1K: f64 = 0.008;

pub(crate) fn model_supports_xhigh(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    lower.contains("o3-pro")
        || lower.contains("o4-pro")
        || lower.contains("gpt-5-pro")
        || lower.contains("gpt-5.2-pro")
        || lower.contains("gpt-5.4")
        || lower.contains("xhigh")
}

fn supported_efforts_for_model(
    model_id: &str,
    provider: &str,
    is_reasoning: bool,
) -> Vec<ReasoningEffort> {
    let lower = model_id.trim().to_ascii_lowercase();
    if provider == "claude" || lower.contains("claude") || model_supports_xhigh(model_id) {
        return vec![
            ReasoningEffort::Default,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Max,
        ];
    }
    if is_reasoning {
        return vec![
            ReasoningEffort::Default,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
        ];
    }
    vec![ReasoningEffort::Default]
}

/// Private pricing/metadata lookup table used ONLY to enrich real model IDs
/// returned by a live gateway `/v1/models` response or an active conversation.
/// Never exposed as a fallback list when the gateway is unconfigured or unreachable.
fn known_model_metadata() -> Vec<ModelSpec> {
    vec![
        ModelSpec {
            id: "claude-sonnet-4".to_string(),
            name: "Claude Sonnet 4".to_string(),
            provider: "claude".to_string(),
            tags: vec![
                "Reasoning".to_string(),
                "Vision".to_string(),
                "Tools".to_string(),
                "Code".to_string(),
            ],
            billing_multiplier: 1.0,
            context_window: 200_000,
            input_price_per_1k: 0.003,
            output_price_per_1k: 0.015,
            is_estimated: false,
            supported_efforts: supported_efforts_for_model("claude-sonnet-4", "claude", true),
        },
        ModelSpec {
            id: "gpt-4.1".to_string(),
            name: "GPT-4.1".to_string(),
            provider: "openai".to_string(),
            tags: vec![
                "Vision".to_string(),
                "Tools".to_string(),
                "Fast".to_string(),
            ],
            billing_multiplier: 1.0,
            context_window: 128_000,
            input_price_per_1k: 0.002,
            output_price_per_1k: 0.008,
            is_estimated: false,
            supported_efforts: supported_efforts_for_model("gpt-4.1", "openai", false),
        },
        ModelSpec {
            id: "o3-mini".to_string(),
            name: "o3-mini".to_string(),
            provider: "openai".to_string(),
            tags: vec!["Reasoning".to_string(), "Fast".to_string()],
            billing_multiplier: 0.6,
            context_window: 200_000,
            input_price_per_1k: 0.0011,
            output_price_per_1k: 0.0044,
            is_estimated: false,
            supported_efforts: supported_efforts_for_model("o3-mini", "openai", true),
        },
        ModelSpec {
            id: "deepseek-r1".to_string(),
            name: "DeepSeek R1".to_string(),
            provider: "openai".to_string(),
            tags: vec!["Reasoning".to_string(), "Code".to_string()],
            billing_multiplier: 0.3,
            context_window: 128_000,
            input_price_per_1k: 0.00055,
            output_price_per_1k: 0.00219,
            is_estimated: false,
            supported_efforts: supported_efforts_for_model("deepseek-r1", "openai", true),
        },
        ModelSpec {
            id: "gemini-2.5-pro".to_string(),
            name: "Gemini 2.5 Pro".to_string(),
            provider: "openai".to_string(),
            tags: vec![
                "Reasoning".to_string(),
                "Vision".to_string(),
                "Tools".to_string(),
            ],
            billing_multiplier: 1.2,
            context_window: 1_000_000,
            input_price_per_1k: 0.00125,
            output_price_per_1k: 0.01,
            is_estimated: false,
            supported_efforts: supported_efforts_for_model("gemini-2.5-pro", "openai", true),
        },
    ]
}

pub fn find_model(model_id: &str) -> Option<ModelSpec> {
    known_model_metadata().into_iter().find(|m| m.id == model_id)
}

/// Discovers live models strictly from the configured gateway (`GET {base}/v1/models`),
/// enriching known model IDs with pricing metadata via `find_model()` and synthesizing
/// `is_estimated = true` metadata for unrecognized gateway-returned IDs.
pub async fn sync_gateway_models(
    client: &reqwest::Client,
    config: &GlobalConfig,
) -> AppResult<Vec<ModelSpec>> {
    let base_url = config.gateway_base_url.trim();
    if base_url.is_empty() {
        return Err(AppError::coded(
            "NET-010",
            ErrorClass::UserFixable,
            "Gateway URL is not configured",
        ));
    }
    let api_key = config.api_key.trim();
    if api_key.is_empty() && !kernel::is_loopback_gateway_url(base_url) {
        return Err(AppError::coded(
            "NET-010",
            ErrorClass::UserFixable,
            "API key must be configured before syncing gateway models",
        ));
    }

    let url = resolve_models_url(base_url);
    let mut req = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .header("Accept", "application/json");
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }
    let response = req
        .send()
        .await
        .map_err(|e| AppError::Gateway(format!("Failed to query gateway models at {url}: {e}")))?;

    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let (err_code, class, msg) = match code {
            401 | 403 => (
                "NET-401",
                ErrorClass::UserFixable,
                format!("Gateway rejected credentials (HTTP {code})"),
            ),
            429 => (
                "NET-429",
                ErrorClass::Transient,
                format!("Gateway rate-limited request (HTTP {code})"),
            ),
            400..=499 => (
                "NET-011",
                ErrorClass::UserFixable,
                format!("Gateway /v1/models returned HTTP {code}"),
            ),
            other => (
                "NET-011",
                ErrorClass::Transient,
                format!("Gateway /v1/models returned HTTP {other}"),
            ),
        };
        tracing::warn!(
            code = err_code,
            status = code,
            "Gateway /v1/models returned non-success status (upstream body withheld per D8b)"
        );
        return Err(AppError::coded(err_code, class, msg));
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
            .or_else(|| item.get("max_context_tokens"))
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

pub fn synthesize_model_spec(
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

    let is_reasoning = tags.iter().any(|t| t == "Reasoning");
    let supported_efforts = supported_efforts_for_model(id, &provider, is_reasoning);

    ModelSpec {
        id: id.to_string(),
        name: display_name.unwrap_or(id).to_string(),
        provider,
        tags,
        billing_multiplier,
        context_window,
        input_price_per_1k,
        output_price_per_1k,
        is_estimated: true,
        supported_efforts,
    }
}
