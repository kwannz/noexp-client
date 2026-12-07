#![cfg(feature = "test-gateway")]
//! 职责：双环回真实对端验证 `PiGatewayProxy` 的 NOEXP Responses 与 DeepSeek Chat Completions 并行路由、凭据隔离与 401 不误刷 OAuth。
//! 边界与依赖：仅使用真实 TCP/HTTP、`tests/support/responses` 协议服务器与生产 `HttpModelClient`；零 Mock 适配器。
//! 核心不变量：每个 run slot 只使用自己的供应商密钥；DeepSeek 401 不调用 NOEXP OAuth；错误与响应中不出现任何原始密钥。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use kernel::pi::GatewayCredentials;
use kernel::{AppResult, CredentialProvider, GatewayTransport, Secret};
use net::{PiGatewayProxy, PiProxyRunSpec};
use serde_json::{json, Value};
use tokio::net::TcpListener;

#[path = "../../../tests/support/responses.rs"]
mod responses;

const NOEXP_KEY: &str = "sk-noexp-dual-source-secret";
const DEEPSEEK_KEY: &str = "sk-deepseek-dual-source-secret";

struct DualCreds {
    noexp_base: String,
    deepseek_base: String,
    refresh_calls: AtomicUsize,
}

#[async_trait]
impl CredentialProvider for DualCreds {
    async fn resolve_gateway_credentials(&self) -> AppResult<GatewayCredentials> {
        Ok(GatewayCredentials {
            base_url: self.noexp_base.clone(),
            api_key: Secret::new(NOEXP_KEY),
            transport: GatewayTransport::Http,
            extra_headers: Vec::new(),
        })
    }

    async fn resolve_provider_credentials(
        &self,
        provider_id: &str,
    ) -> AppResult<GatewayCredentials> {
        if provider_id == "deepseek" {
            Ok(GatewayCredentials {
                base_url: self.deepseek_base.clone(),
                api_key: Secret::new(DEEPSEEK_KEY),
                transport: GatewayTransport::Http,
                extra_headers: Vec::new(),
            })
        } else {
            Err(kernel::AppError::NotFound(format!(
                "Unknown provider {provider_id}"
            )))
        }
    }

    async fn refresh_oauth_if_needed(&self) -> AppResult<bool> {
        self.refresh_calls.fetch_add(1, Ordering::SeqCst);
        Ok(true)
    }
}

fn chat_sse() -> String {
    [
        r#"data: {"choices":[{"delta":{"reasoning_content":"think"}}]}"#,
        r#"data: {"choices":[{"delta":{"content":"B-ok"}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","function":{"name":"read","arguments":"{}"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":8,"completion_tokens":3,"total_tokens":11,"prompt_cache_hit_tokens":2}}"#,
        "data: [DONE]",
    ]
    .into_iter()
    .map(|frame| format!("{frame}\n\n"))
    .collect()
}

fn output_text(body: &Value) -> String {
    body["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter_map(|part| part["text"].as_str())
        .collect()
}

#[tokio::test]
async fn dual_provider_proxy_routes_parallel_turns_isolates_keys_and_rejects_oauth_refresh_for_deepseek_401(
) {
    std::env::set_var("NOEXP_TEST_MODE", "1");
    let a_listener = TcpListener::bind("127.0.0.1:0").await.expect("server A");
    let a_addr = a_listener.local_addr().expect("A addr");
    let b_listener = TcpListener::bind("127.0.0.1:0").await.expect("server B");
    let b_addr = b_listener.local_addr().expect("B addr");

    let a_task = tokio::spawn(async move {
        let directory = responses::directory(&["gpt-6.1-terra"]);
        let (socket, request) = responses::accept_with(&a_listener, &directory).await;
        let body = responses::completed("resp_a", responses::message("A-ok"));
        responses::reply(socket, "200 OK", "text/event-stream", &body).await;
        request
    });
    let b_task = tokio::spawn(async move {
        let mut captured = Vec::new();
        let (socket, request) = responses::read(&b_listener).await;
        captured.push(request);
        responses::reply(socket, "200 OK", "text/event-stream", &chat_sse()).await;
        let (socket, request) = responses::read(&b_listener).await;
        captured.push(request);
        let error = json!({"error":{"message":format!("invalid key {DEEPSEEK_KEY}"),"type":"authentication_error"}}).to_string();
        responses::reply(socket, "401 Unauthorized", "application/json", &error).await;
        captured
    });

    let credentials = Arc::new(DualCreds {
        noexp_base: format!("http://{a_addr}/v1"),
        deepseek_base: format!("http://{b_addr}/v1"),
        refresh_calls: AtomicUsize::new(0),
    });
    let client = net::HttpModelClient::for_loopback(a_addr).expect("loopback model client");
    let proxy = PiGatewayProxy::bind(client, credentials.clone())
        .await
        .expect("bind proxy");
    let http = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("http client");

    let (noexp_grant, _noexp_lease, _) = proxy
        .issue_run_grant(PiProxyRunSpec {
            run_id: "run-noexp".into(),
            conversation_id: "conv-noexp".into(),
            provider_id: "noexp".into(),
            allowed_models: vec!["gpt-6.1-terra".into()],
            ..PiProxyRunSpec::default()
        })
        .expect("noexp grant");
    let (deepseek_grant, _deepseek_lease, _) = proxy
        .issue_run_grant(PiProxyRunSpec {
            run_id: "run-deepseek".into(),
            conversation_id: "conv-deepseek".into(),
            provider_id: "deepseek".into(),
            allowed_models: vec!["deepseek/deepseek-chat".into()],
            ..PiProxyRunSpec::default()
        })
        .expect("deepseek grant");

    let (a_resp, b_resp) = tokio::join!(
        http.post(format!("{}/responses", noexp_grant.base_url))
            .bearer_auth(&noexp_grant.token)
            .json(&json!({"model":"gpt-6.1-terra","input":"hi","stream":false}))
            .send(),
        http.post(format!("{}/responses", deepseek_grant.base_url))
            .bearer_auth(&deepseek_grant.token)
            .json(&json!({"model":"deepseek/deepseek-chat","input":"hi","stream":false}))
            .send(),
    );
    let a_resp = a_resp.expect("A request");
    let b_resp = b_resp.expect("B request");
    let a_status = a_resp.status();
    let b_status = b_resp.status();
    let a_text = a_resp.text().await.expect("A body");
    let b_text = b_resp.text().await.expect("B body");
    assert_eq!(a_status, reqwest::StatusCode::OK, "A body: {a_text}");
    assert_eq!(b_status, reqwest::StatusCode::OK, "B body: {b_text}");
    let a_body: Value = serde_json::from_str(&a_text).expect("A json");
    let b_body: Value = serde_json::from_str(&b_text).expect("B json");
    assert_eq!(output_text(&a_body), "A-ok");
    assert_eq!(output_text(&b_body), "B-ok");
    let b_call = b_body["output"]
        .as_array()
        .expect("B output")
        .iter()
        .find(|item| item["type"] == "function_call")
        .expect("B function call");
    assert_eq!(b_call["name"], "read");

    // A DeepSeek 401 must not trigger the NOEXP OAuth refresh and must redact its key.
    let (deepseek_401, _deepseek_401_lease, _) = proxy
        .issue_run_grant(PiProxyRunSpec {
            run_id: "run-deepseek-401".into(),
            conversation_id: "conv-deepseek-401".into(),
            provider_id: "deepseek".into(),
            allowed_models: vec!["deepseek/deepseek-chat".into()],
            ..PiProxyRunSpec::default()
        })
        .expect("deepseek 401 grant");
    let refused = http
        .post(format!("{}/responses", deepseek_401.base_url))
        .bearer_auth(&deepseek_401.token)
        .json(&json!({"model":"deepseek/deepseek-chat","input":"hi","stream":false}))
        .send()
        .await
        .expect("401 request");
    assert_eq!(refused.status(), reqwest::StatusCode::UNAUTHORIZED);
    let refused_body = refused.text().await.expect("401 body");
    assert!(
        !refused_body.contains(DEEPSEEK_KEY),
        "DeepSeek key leaked in error frame: {refused_body}"
    );
    assert_eq!(
        credentials.refresh_calls.load(Ordering::SeqCst),
        0,
        "DeepSeek 401 must never refresh NOEXP OAuth"
    );

    let a_request = a_task.await.expect("server A");
    let b_requests = b_task.await.expect("server B");
    assert_eq!(a_request.line, "POST /v1/responses HTTP/1.1");
    assert_eq!(b_requests[0].line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(
        a_request.authorization.as_deref(),
        Some(format!("Bearer {NOEXP_KEY}").as_str())
    );
    assert_eq!(
        b_requests[0].authorization.as_deref(),
        Some(format!("Bearer {DEEPSEEK_KEY}").as_str())
    );
    assert!(!a_request.raw_body.contains(DEEPSEEK_KEY));
    assert!(!b_requests[0].raw_body.contains(NOEXP_KEY));
    assert!(!b_requests[1].raw_body.contains(NOEXP_KEY));
    assert!(!b_requests[1].raw_body.contains(DEEPSEEK_KEY));
}
