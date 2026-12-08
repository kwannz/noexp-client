//! 职责：将脱敏后的客户端故障诊断摘要提交到 NOEXP 官方支持接口（`POST /api/v1/support/requests`），实现快速工单回执与问题定位。
//! 边界与依赖：归属 `crates/net`，复用 `HttpModelClient` 的共享 `reqwest::Client`（含代理与 TLS）与 `kernel::redact`。
//! 核心不变量/约束：严禁携带对话正文或密钥；消息体严格经二次脱敏并截断至 `<= 960` 字符（满足服务端 `8..=1000` 校验）；相同 `request_id` 天然幂等。

use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::{Uuid, Variant};

const SUPPORT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_CLIENT_EMAIL: &str = "client-feedback@noexp.net";
const MAX_SUPPORT_MESSAGE_CHARS: usize = 960;

#[derive(Debug, Clone)]
pub struct SupportFeedbackInput {
    pub request_id: String,
    pub title: String,
    pub description: String,
    pub contact_email: Option<String>,
    pub error_code: Option<String>,
    pub source_file: Option<String>,
    pub source_line: Option<u32>,
    pub module_path: Option<String>,
    pub run_id: Option<String>,
    pub app_version: String,
    pub platform: String,
    pub tags: Vec<String>,
    pub recent_summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportUploadReceipt {
    pub ticket_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SupportRequestBody {
    topic: &'static str,
    email: String,
    message: String,
    request_id: String,
}

#[derive(Deserialize)]
struct SupportAcceptedResponse {
    id: String,
}

fn infer_support_topic(tags: &[String], error_code: Option<&str>) -> &'static str {
    let has_tag = |needle: &str| tags.iter().any(|t| t.eq_ignore_ascii_case(needle));
    if has_tag("billing") || has_tag("quota") || has_tag("topup") || has_tag("refund") {
        return "billing";
    }
    if has_tag("account")
        || has_tag("login")
        || has_tag("auth")
        || error_code.is_some_and(|c| c.starts_with("ACC-"))
    {
        return "account";
    }
    if error_code.is_some()
        || has_tag("api")
        || has_tag("net")
        || has_tag("model")
        || has_tag("bug")
    {
        return "api";
    }
    "other"
}

/// Normalizes any caller-provided request ID into a deterministic RFC 4122 UUID v4
/// matching the production support intake schema (`z.uuidv4()`).
pub fn normalize_support_request_id(raw: &str) -> String {
    let trimmed = raw.trim();
    for candidate in [trimmed, trimmed.strip_prefix("fb-").unwrap_or("")] {
        if !candidate.is_empty() {
            if let Ok(u) = Uuid::parse_str(candidate) {
                if u.get_version_num() == 4 && u.get_variant() == Variant::RFC4122 {
                    return u.hyphenated().to_string();
                }
            }
        }
    }
    let digest = Sha256::digest(trimmed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes).hyphenated().to_string()
}

fn is_valid_email_local(local: &str) -> bool {
    !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b))
}

fn is_valid_email_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return false;
    }
    let mut labels = domain.split('.');
    let mut last = "";
    for label in &mut labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
        last = label;
    }
    last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic())
}

fn sanitize_contact_email(raw: Option<&str>) -> String {
    let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_CLIENT_EMAIL.to_string();
    };
    if candidate.len() <= 254
        && candidate.is_ascii()
        && candidate.split_once('@').is_some_and(|(local, domain)| {
            !domain.contains('@') && is_valid_email_local(local) && is_valid_email_domain(domain)
        })
    {
        candidate.to_string()
    } else {
        DEFAULT_CLIENT_EMAIL.to_string()
    }
}

fn truncate_utf16_units(text: &str, max_units: usize) -> String {
    if text.encode_utf16().count() <= max_units {
        return text.to_string();
    }
    let keep = max_units.saturating_sub(3);
    let mut out = String::new();
    let mut units = 0usize;
    for ch in text.chars() {
        let len = ch.len_utf16();
        if units + len > keep {
            break;
        }
        out.push(ch);
        units += len;
    }
    out.push_str("...");
    out
}

fn format_support_message(input: &SupportFeedbackInput) -> String {
    let mut header_parts = vec![format!(
        "[noexp v{} {}]",
        input.app_version.trim(),
        input.platform.trim()
    )];
    if let Some(code) = input
        .error_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        header_parts.push(format!("code={}", kernel::redact(code)));
    }
    if let Some(file) = input
        .source_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let loc = match input.source_line.filter(|&l| l > 0) {
            Some(line) => format!("{file}:{line}"),
            None => file.to_string(),
        };
        header_parts.push(format!("loc={}", kernel::redact(&loc)));
    }
    if let Some(module) = input
        .module_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        header_parts.push(format!("mod={}", kernel::redact(module)));
    }
    if let Some(run_id) = input
        .run_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        header_parts.push(format!("run={}", kernel::redact(run_id)));
    }

    let header = truncate_utf16_units(&header_parts.join(" "), 320);
    let title = kernel::redact(input.title.trim());
    let desc = kernel::redact(input.description.trim());
    let mut body = format!("{header}\n{title}");
    if !desc.is_empty() {
        body.push('\n');
        body.push_str(&desc);
    }
    if let Some(summary) = input
        .recent_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let clean = truncate_utf16_units(&kernel::redact(summary), 200);
        body.push_str("\ntrace: ");
        body.push_str(&clean);
    }
    let final_msg = truncate_utf16_units(body.trim(), MAX_SUPPORT_MESSAGE_CHARS);
    if final_msg.trim().encode_utf16().count() < 8 {
        format!("{} (noexp report)", final_msg.trim())
    } else {
        final_msg.trim().to_string()
    }
}

/// Submits a redacted client feedback payload using the caller's shared proxy-aware HTTP client.
pub async fn submit_support_request(
    client: &reqwest::Client,
    endpoint: &str,
    input: &SupportFeedbackInput,
) -> AppResult<SupportUploadReceipt> {
    let payload = SupportRequestBody {
        topic: infer_support_topic(&input.tags, input.error_code.as_deref()),
        email: sanitize_contact_email(input.contact_email.as_deref()),
        message: format_support_message(input),
        request_id: normalize_support_request_id(&input.request_id),
    };

    let response = client
        .post(endpoint)
        .timeout(SUPPORT_TIMEOUT)
        .header("Accept", "application/json")
        .json(&payload)
        .send()
        .await
        .map_err(|e| {
            AppError::coded(
                "NET-001",
                ErrorClass::Transient,
                format!("Could not reach NOEXP support endpoint: {e}"),
            )
        })?;

    let status = response.status().as_u16();
    if status == 429 {
        return Err(AppError::coded(
            "NET-092",
            ErrorClass::Transient,
            "Support submission rate limit reached; try again shortly",
        ));
    }
    if status == 400 {
        let body = match response.text().await {
            Ok(text) => truncate_utf16_units(&kernel::redact(text.trim()), 200),
            Err(_) => String::new(),
        };
        let detail = if body.is_empty() {
            "Support endpoint rejected the payload format".to_string()
        } else {
            format!("Support endpoint rejected payload: {body}")
        };
        return Err(AppError::coded("NET-091", ErrorClass::UserFixable, detail));
    }
    if status != 202 && !(200..300).contains(&status) {
        let body = match response.text().await {
            Ok(text) => truncate_utf16_units(&kernel::redact(text.trim()), 200),
            Err(_) => String::new(),
        };
        let detail = if body.is_empty() {
            format!("NOEXP support endpoint returned HTTP {status}")
        } else {
            format!("NOEXP support endpoint returned HTTP {status}: {body}")
        };
        return Err(AppError::coded("NET-093", ErrorClass::Transient, detail));
    }

    let accepted: SupportAcceptedResponse = response.json().await.map_err(|e| {
        AppError::coded(
            "NET-094",
            ErrorClass::Transient,
            format!("Invalid support receipt JSON: {e}"),
        )
    })?;
    let ticket_id = accepted.id.trim().to_string();
    if ticket_id.is_empty() {
        return Err(AppError::coded(
            "NET-094",
            ErrorClass::Transient,
            "Support endpoint returned an empty ticket id",
        ));
    }
    Ok(SupportUploadReceipt { ticket_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::StatusCode, routing::post, Json, Router};
    use proptest::prelude::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn submits_redacted_feedback_and_returns_ticket_id() {
        let app = Router::new().route(
            "/api/v1/support/requests",
            post(|Json(body): Json<serde_json::Value>| async move {
                assert_eq!(body["topic"], "api");
                assert_eq!(body["email"], "dev@example.com");
                assert_eq!(body["requestId"], normalize_support_request_id("fb-test-1"));
                let msg = body["message"].as_str().unwrap();
                assert!(msg.contains("code=NET-015"));
                assert!(msg.contains("loc=crates/net/src/sse.rs:42"));
                assert!(msg.contains("trace: ws fallback"));
                assert!(!msg.contains("sk-secret1234567890abcdef"));
                (
                    StatusCode::ACCEPTED,
                    Json(serde_json::json!({ "id": "sup_12345" })),
                )
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        crate::ensure_rustls_provider();
        let client = reqwest::Client::builder().build().unwrap();
        let receipt = submit_support_request(
            &client,
            &format!("http://127.0.0.1:{}/api/v1/support/requests", addr.port()),
            &SupportFeedbackInput {
                request_id: "fb-test-1".into(),
                title: "Stream closed early".into(),
                description: "Key was sk-secret1234567890abcdef during test".into(),
                contact_email: Some("dev@example.com".into()),
                error_code: Some("NET-015".into()),
                source_file: Some("crates/net/src/sse.rs".into()),
                source_line: Some(42),
                module_path: Some("net::sse".into()),
                run_id: Some("run-99".into()),
                app_version: "0.1.0".into(),
                platform: "macos/aarch64".into(),
                tags: vec!["net".into()],
                recent_summary: Some("ws fallback".into()),
            },
        )
        .await
        .expect("upload ok");
        server.abort();
        assert_eq!(receipt.ticket_id, "sup_12345");
    }

    proptest! {
        #[test]
        fn support_message_never_exceeds_limit_and_redacts_api_keys(
            title in ".{1,200}",
            desc in ".{0,2500}",
            secret_suffix in "[A-Za-z0-9]{20,40}",
            line in 1u32..5000u32
        ) {
            let secret = format!("sk-{secret_suffix}");
            let msg = format_support_message(&SupportFeedbackInput {
                request_id: "fb-prop".into(),
                title: format!("{title} {secret}"),
                description: format!("{desc} Bearer {secret}"),
                contact_email: None,
                error_code: Some("NET-500".into()),
                source_file: Some("crates/app/src/dispatch_ops.rs".into()),
                source_line: Some(line),
                module_path: Some("app::dispatch_ops".into()),
                run_id: Some("run-prop".into()),
                app_version: "0.1.0".into(),
                platform: "macos/aarch64".into(),
                tags: vec![],
                recent_summary: Some(format!("err {secret}")),
            });
            let units = msg.trim().encode_utf16().count();
            prop_assert!((8..=MAX_SUPPORT_MESSAGE_CHARS).contains(&units));
            prop_assert!(!msg.contains(&secret));
            prop_assert!(msg.contains("code=NET-500"));
            let expected_loc = format!("loc=crates/app/src/dispatch_ops.rs:{line}");
            prop_assert!(msg.contains(&expected_loc));
        }

        #[test]
        fn prop_support_request_id_and_email_always_satisfy_zod_contract(
            raw_id in ".{0,80}",
            raw_email in prop::option::of(".{0,120}"),
            uuid_bytes in any::<[u8; 16]>(),
        ) {
            let norm = normalize_support_request_id(&raw_id);
            let parsed = Uuid::parse_str(&norm).expect("valid uuid");
            prop_assert_eq!(parsed.get_version_num(), 4);
            prop_assert_eq!(parsed.get_variant(), Variant::RFC4122);
            prop_assert_eq!(norm.len(), 36);
            prop_assert_eq!(normalize_support_request_id(&norm), norm);

            let mut v4_bytes = uuid_bytes;
            v4_bytes[6] = (v4_bytes[6] & 0x0f) | 0x40;
            v4_bytes[8] = (v4_bytes[8] & 0x3f) | 0x80;
            let orig = Uuid::from_bytes(v4_bytes);
            let fb_id = format!("fb-{}", orig.simple());
            prop_assert_eq!(normalize_support_request_id(&fb_id), orig.hyphenated().to_string());

            let email = sanitize_contact_email(raw_email.as_deref());
            prop_assert!(email.len() <= 254 && email.is_ascii());
            let (local, domain) = email.split_once('@').expect("at sign");
            prop_assert!(is_valid_email_local(local));
            prop_assert!(is_valid_email_domain(domain));
        }
    }
}
