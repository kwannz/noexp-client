//! 职责：网关错误分类、上下文超窗识别与结构化参数拒收判定。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`regex`、`serde_json` 与 `crate::sse::is_retryable_status`。
//! 核心不变量/约束：流内错误绝不自动重试；`prompt_cache_key` 拒收仅通过结构化 JSON 参数路径判定，禁止对消息正文做原始子串匹配。
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (The overflow pattern table and the silent-overflow rule follow `isContextOverflow` in
//! `packages/ai/src/utils/overflow.ts`.)

use std::sync::OnceLock;

use kernel::{
    AppError, ErrorClass, GatewayReportedUsage, ModelSpec, StreamAttemptError,
    CONTEXT_OVERFLOW_CODE,
};
use regex::RegexSet;
use serde_json::Value;

use crate::sse::is_retryable_status;

/// pi `OVERFLOW_PATTERNS`: the wording providers use when the input exceeds the model's context
/// window or the request's byte limit. Rust's `regex` has no look-around, so pi's
/// `(?<![a-z0-9_])request_too_large(?![a-z0-9_])` is written with explicit boundaries.
const OVERFLOW_PATTERNS: &[&str] = &[
    r"(?i)prompt (?:is )?too long",
    r"(?i)prompt exceeds max length",
    r"(?i)(?:^|[^a-z0-9_])request_too_large(?:$|[^a-z0-9_])",
    r"(?i)decoded body exceeds \d+ bytes",
    r"(?i)input is too long for requested model",
    r"(?i)exceeds the context window",
    r"(?i)exceeds (?:the )?(?:model'?s )?maximum context length(?: of [\d,]+ tokens?|\s*\([\d,]+\))",
    r"(?i)context window exceeded",
    r"(?i)input token count.*exceeds the maximum",
    r"(?i)maximum prompt length is \d+",
    r"(?i)reduce the length of the messages",
    r"(?i)maximum context length is \d+ tokens",
    r"(?i)exceeds (?:the )?maximum allowed input length of [\d,]+ tokens?",
    r"(?i)input \(\d+ tokens\) is longer than the model'?s context length \(\d+ tokens\)",
    r"(?i)exceeds the limit of \d+",
    r"(?i)exceeds the available context size",
    r"(?i)greater than the context length",
    r"(?i)context window exceeds limit",
    r"(?i)exceeded model token limit",
    r"(?i)too large for model with \d+ maximum context length",
    r"(?i)prompt has [\d,]+ tokens?, but the configured context size is [\d,]+ tokens?",
    r"(?i)model_context_window_exceeded",
    r"(?i)prompt too long; exceeded (?:max )?context length",
    r"(?i)range of input length should be",
    r"(?i)context[_ ]length[_ ]exceeded",
    r"(?i)too many tokens",
    r"(?i)token limit exceeded",
    r"(?i)^(?:[\w -]+ API error \(413\):|413(?:\s|:|$))",
];

/// pi `NON_OVERFLOW_PATTERNS`: throttling wording that would otherwise match ("Too many tokens,
/// please wait") is not an overflow.
const NON_OVERFLOW_PATTERNS: &[&str] = &[
    r"(?i)^(Throttling error|Service unavailable):",
    r"(?i)rate limit",
    r"(?i)too many requests",
];

/// Structured error codes or types that name an overflow.
const OVERFLOW_LABELS: &[&str] = &[
    "context_length_exceeded",
    "request_too_large",
    "model_context_window_exceeded",
];

fn pattern_sets() -> &'static (RegexSet, RegexSet) {
    static SETS: OnceLock<(RegexSet, RegexSet)> = OnceLock::new();
    SETS.get_or_init(|| {
        // The patterns are fixed and covered by tests; failing to compile them is a build defect.
        #[allow(clippy::expect_used)]
        (
            RegexSet::new(OVERFLOW_PATTERNS).expect("overflow patterns compile"),
            RegexSet::new(NON_OVERFLOW_PATTERNS).expect("non-overflow patterns compile"),
        )
    })
}

/// pi `isContextOverflow`, case 1: the gateway's error text says the input is too large.
pub(crate) fn is_context_overflow_message(message: &str) -> bool {
    let (overflow, non_overflow) = pattern_sets();
    !non_overflow.is_match(message) && overflow.is_match(message)
}

/// The error for a request the gateway refused as larger than the model's window; the run
/// engine recognises it by [`CONTEXT_OVERFLOW_CODE`]. The gateway's own words are kept.
pub(crate) fn context_overflow_error(message: String) -> AppError {
    AppError::coded(CONTEXT_OVERFLOW_CODE, ErrorClass::UserFixable, message)
        .with_module(module_path!())
}

/// pi `isContextOverflow`, case 2 (silent overflow): the gateway answered, but the input it
/// reported for the request is larger than the model's published window. An estimated window
/// is not a limit the gateway published, so it never decides this.
pub(crate) fn is_silent_overflow(usage: &GatewayReportedUsage, spec: &ModelSpec) -> bool {
    match (usage.prompt_tokens, spec.context_window) {
        (Some(input), Some(window)) if !spec.is_estimated && window > 0 => input > window,
        _ => false,
    }
}

/// Whether an unlabelled gateway-reported error reads as a passing condition (R-05).
/// This only picks the error class shown to the user; see [`gateway_response_error`].
fn is_transient_gateway_error(err: &AppError) -> bool {
    match err {
        AppError::Gateway(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("rate_limit")
                || lower.contains("rate limit")
                || lower.contains("too many requests")
                || lower.contains("overloaded")
                || lower.contains("temporarily unavailable")
                || lower.contains("server_error")
                || lower.contains("internal_error")
                || lower.contains("timeout")
                || lower.contains("502")
                || lower.contains("503")
                || lower.contains("504")
        }
        AppError::Storage(_)
        | AppError::NotFound(_)
        | AppError::InvalidInput(_)
        | AppError::Browser(_)
        | AppError::ApprovalRejected(_)
        | AppError::Cancelled(_)
        | AppError::LoopBroken(_)
        | AppError::Ssh(_)
        | AppError::Internal(_)
        | AppError::Coded { .. }
        | AppError::Bug { .. } => false,
    }
}

#[derive(Debug)]
pub(crate) struct AttemptFailure {
    pub(crate) error: StreamAttemptError,
    pub(crate) rejected_prompt_cache_key: bool,
}

impl From<StreamAttemptError> for AttemptFailure {
    fn from(error: StreamAttemptError) -> Self {
        Self {
            error,
            rejected_prompt_cache_key: false,
        }
    }
}

fn matches_prompt_cache_key_param(param: &str) -> bool {
    matches!(
        param.trim(),
        "prompt_cache_key" | "body.prompt_cache_key" | "$.prompt_cache_key"
    )
}

fn has_non_param_refusal_type(value: &Value) -> bool {
    [
        value.pointer("/error/type"),
        value.pointer("/response/error/type"),
        value.get("code"),
        value.pointer("/error/code"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .any(|label| {
        matches!(
            label.trim().to_ascii_lowercase().as_str(),
            "insufficient_quota"
                | "quota_exceeded"
                | "invalid_api_key"
                | "authentication_error"
                | "permission_error"
                | "not_found_error"
                | "model_not_found"
        )
    })
}

/// CE-11d: Recognises structured JSON parameter-validation errors naming `prompt_cache_key`
/// (`error.param`, `response.error.param`, top-level `param`, or validation `detail[].loc`),
/// never free-text substrings inside `message` or non-JSON bodies.
pub(crate) fn is_prompt_cache_key_rejected_json(value: &Value) -> bool {
    let Some(root) = value.as_object() else {
        return false;
    };
    if has_non_param_refusal_type(value) {
        return false;
    }
    for candidate in [
        root.get("error").and_then(Value::as_object),
        value.pointer("/response/error").and_then(Value::as_object),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(param) = candidate.get("param").and_then(Value::as_str) {
            return matches_prompt_cache_key_param(param);
        }
    }
    if let Some(param) = root.get("param").and_then(Value::as_str) {
        return matches_prompt_cache_key_param(param);
    }
    if let Some(details) = root.get("detail").and_then(Value::as_array) {
        return details.iter().any(|item| {
            item.get("loc")
                .and_then(Value::as_array)
                .and_then(|loc| loc.last())
                .and_then(Value::as_str)
                .is_some_and(matches_prompt_cache_key_param)
        });
    }
    false
}

/// Both JSON replies and SSE events use the same gateway-reported failure classification.
///
/// B7-01: the gateway answered HTTP 200 and then reported this error in the body, so the
/// request was received and answered. Its code only decides the class (transient or
/// user-fixable); the attempt is never re-sent automatically. Retries are reserved for
/// failures signalled by the HTTP status itself (see `sse::is_retryable_status`).
pub(crate) fn gateway_response_error(
    value: &Value,
    partial_content: &str,
    partial_reasoning: &str,
) -> Option<AttemptFailure> {
    let message = extract_json_error_message(value)?;
    let labels = [
        value.pointer("/error/code"),
        value.pointer("/error/type"),
        value.get("code"),
    ];
    let overflow = labels
        .iter()
        .flatten()
        .filter_map(|field| field.as_str())
        .any(|label| OVERFLOW_LABELS.contains(&label.trim().to_ascii_lowercase().as_str()))
        || is_context_overflow_message(&message);
    if overflow {
        return Some(AttemptFailure::from(StreamAttemptError {
            error: context_overflow_error(message),
            retryable: false,
            upstream_response_class: Some(ErrorClass::UserFixable),
            retry_after: None,
            partial_content: partial_content.to_owned(),
            partial_reasoning: partial_reasoning.to_owned(),
        }));
    }
    let error = AppError::Gateway(message);
    let structured_transient = labels.into_iter().flatten().find_map(|field| {
        if let Some(status @ 400..=599) = field.as_u64() {
            return Some(is_retryable_status(status));
        }
        let label = field.as_str()?.trim().to_ascii_lowercase();
        if matches!(label.as_bytes(), [b'4' | b'5', b'0'..=b'9', b'0'..=b'9']) {
            return Some(is_retryable_status(label.parse().ok()?));
        }
        if matches!(
            label.as_str(),
            "overloaded"
                | "overloaded_error"
                | "rate_limit"
                | "rate_limit_error"
                | "rate_limit_exceeded"
                | "rate_limited"
                | "too_many_requests"
                | "server_error"
                | "internal_error"
                | "internal_server_error"
                | "api_error"
                | "service_unavailable"
                | "temporarily_unavailable"
                | "request_timeout"
                | "gateway_timeout"
        ) {
            return Some(true);
        }
        if matches!(
            label.as_str(),
            "insufficient_quota"
                | "quota_exceeded"
                | "invalid_api_key"
                | "authentication_error"
                | "permission_error"
                | "not_found_error"
                | "model_not_found"
                | "invalid_request_error"
        ) {
            return Some(false);
        }
        None
    });
    let transient = match structured_transient {
        Some(transient) => transient,
        None => is_transient_gateway_error(&error),
    };
    let status_u64 = value
        .get("status")
        .and_then(Value::as_u64)
        .or_else(|| value.pointer("/error/status").and_then(Value::as_u64));
    let rejected_prompt_cache_key = !transient
        && status_u64.is_none_or(|status| matches!(status, 400 | 422))
        && is_prompt_cache_key_rejected_json(value);
    Some(AttemptFailure {
        error: StreamAttemptError {
            error,
            retryable: false,
            upstream_response_class: Some(if transient {
                ErrorClass::Transient
            } else {
                ErrorClass::UserFixable
            }),
            retry_after: None,
            partial_content: partial_content.to_owned(),
            partial_reasoning: partial_reasoning.to_owned(),
        },
        rejected_prompt_cache_key,
    })
}

/// Extracts the message from upstream gateway JSON error envelopes
/// (e.g. `{"error":{"message":"..."}}`, `{"error":"..."}`, `{"type":"error",...}`,
/// or top-level `{"code":"...","message":"..."}`). The request field an OpenAI-style envelope
/// names as invalid (`error.param`) is kept with its message when the message does not name it,
/// so the user sees which field was refused (`prompt_cache_key` rejection itself is detected
/// structurally via [`is_prompt_cache_key_rejected_json`]).
pub(crate) fn extract_json_error_message(value: &Value) -> Option<String> {
    if let Some(msg) = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let param = value
            .pointer("/error/param")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|param| !param.is_empty() && !msg.contains(param));
        return Some(match param {
            Some(param) => format!("{msg} (param: {param})"),
            None => msg.to_string(),
        });
    }
    if let Some(msg) = value
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(msg.to_string());
    }
    if value.get("type").and_then(Value::as_str) == Some("error") {
        if let Some(msg) = value
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(msg.to_string());
        }
        return Some("Unknown gateway error".to_string());
    }
    if value.get("choices").is_none()
        && value.get("content").is_none()
        && value.get("type").and_then(Value::as_str) != Some("message")
    {
        if let Some(msg) = value
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let code_label = value.get("code").and_then(|c| {
                c.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| c.as_i64().map(|n| n.to_string()))
            });
            if let Some(code) = code_label {
                return Some(if msg.contains(&code) {
                    msg.to_string()
                } else {
                    format!("[{code}] {msg}")
                });
            }
            if value.get("status").and_then(Value::as_str) == Some("error") {
                return Some(msg.to_string());
            }
        }
    }
    None
}
