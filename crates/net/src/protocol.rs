use kernel::{AppError, ErrorClass, StreamAttemptError};
use serde_json::Value;

use crate::sse::is_retryable_status;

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
) -> Option<StreamAttemptError> {
    let error = AppError::Gateway(extract_json_error_message(value)?);
    let structured_transient = [
        value.pointer("/error/code"),
        value.pointer("/error/type"),
        value.get("code"),
    ]
    .into_iter()
    .flatten()
    .find_map(|field| {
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
                | "context_length_exceeded"
        ) {
            return Some(false);
        }
        None
    });
    let transient = match structured_transient {
        Some(transient) => transient,
        None => is_transient_gateway_error(&error),
    };
    Some(StreamAttemptError {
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
    })
}

/// Extracts the message from upstream gateway JSON error envelopes
/// (e.g. `{"error":{"message":"..."}}`, `{"error":"..."}`, `{"type":"error",...}`,
/// or top-level `{"code":"...","message":"..."}`).
fn extract_json_error_message(value: &Value) -> Option<String> {
    if let Some(msg) = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(msg.to_string());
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
