//! 职责：将脱敏后的客户端故障诊断摘要提交到 NOEXP 官方支持接口（`POST /api/v1/support/requests`），实现快速工单回执与问题定位。
//! 边界与依赖：归属 `crates/net`，复用 `HttpModelClient` 的共享 `reqwest::Client`（含代理与 TLS）与 `kernel::redact`。
//! 核心不变量/约束：严禁携带对话正文或密钥；消息体严格经二次脱敏并截断至 `<= 960` 字符（满足服务端 `8..=1000` 校验）；相同 `request_id` 天然幂等。

use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass};
use serde::{Deserialize, Serialize};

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

fn sanitize_contact_email(raw: Option<&str>) -> String {
    let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_CLIENT_EMAIL.to_string();
    };
    if candidate.len() <= 254
        && !candidate.chars().any(char::is_whitespace)
        && candidate.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        })
    {
        candidate.to_string()
    } else {
        DEFAULT_CLIENT_EMAIL.to_string()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = text.chars().take(keep).collect();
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

    let header = truncate_chars(&header_parts.join(" "), 320);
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
        let clean = truncate_chars(&kernel::redact(summary), 200);
        body.push_str("\ntrace: ");
        body.push_str(&clean);
    }
    let final_msg = truncate_chars(&body, MAX_SUPPORT_MESSAGE_CHARS);
    if final_msg.chars().count() < 8 {
        format!("{final_msg} (noexp report)")
    } else {
        final_msg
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
        request_id: input.request_id.clone(),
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
            Ok(text) => truncate_chars(&kernel::redact(text.trim()), 200),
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
            Ok(text) => truncate_chars(&kernel::redact(text.trim()), 200),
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
                assert_eq!(body["requestId"], "fb-test-1");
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
            let chars = msg.chars().count();
            prop_assert!((8..=MAX_SUPPORT_MESSAGE_CHARS).contains(&chars));
            prop_assert!(!msg.contains(&secret));
            prop_assert!(msg.contains("code=NET-500"));
            let expected_loc = format!("loc=crates/app/src/dispatch_ops.rs:{line}");
            prop_assert!(msg.contains(&expected_loc));
        }
    }
}
