//! 职责：跨 NOEXP + DeepSeek 双环回对端验证多会话、群聊成员与 Fanout 分支按模型独立绑定代理槽位与凭据。
//! 边界与依赖：使用真实 TCP/HTTP SSE 对端、生产 `PiGatewayProxy` 与应用侧 `proxy_binding`；不启动 `pi` 子进程。
//! 核心不变量：每个会话/成员/分支只访问自己的上游并携带自己的密钥；并发回合零跨密钥泄漏。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use std::future::Future;
use std::pin::Pin;

use kernel::pi::GatewayCredentials;
use kernel::{
    AppResult, CredentialProvider, GatewayTransport, GlobalConfig, ModelProviderConfig, Secret,
};
use net::{PiGatewayProxy, PiProxyRunSpec};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[path = "../../../tests/support/responses.rs"]
mod responses;

const NOEXP_KEY: &str = "sk-noexp-app-multi-secret";
const DEEPSEEK_KEY: &str = "sk-deepseek-app-multi-secret";

struct DualCreds {
    noexp_base: String,
    deepseek_base: String,
    refresh_calls: AtomicUsize,
}

impl CredentialProvider for DualCreds {
    fn resolve_gateway_credentials<'a, 'b>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'b>>
    where
        'a: 'b,
        Self: 'b,
    {
        Box::pin(async move {
            Ok(GatewayCredentials {
                base_url: self.noexp_base.clone(),
                api_key: Secret::new(NOEXP_KEY),
                transport: GatewayTransport::Http,
                extra_headers: Vec::new(),
            })
        })
    }

    fn resolve_provider_credentials<'a, 'b, 'c>(
        &'a self,
        provider_id: &'b str,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'c>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        let provider_id = provider_id.to_string();
        Box::pin(async move {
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
        })
    }

    fn refresh_oauth_if_needed<'a, 'b>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = AppResult<bool>> + Send + 'b>>
    where
        'a: 'b,
        Self: 'b,
    {
        Box::pin(async move {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        })
    }
}

fn chat_sse() -> String {
    let frames = [
        r#"data: {"choices":[{"delta":{"reasoning_content":"think"}}]}"#,
        r#"data: {"choices":[{"delta":{"content":"B-ok"}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","function":{"name":"read","arguments":"{}"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":2,"total_tokens":6,"prompt_cache_hit_tokens":1}}"#,
        "data: [DONE]",
    ];
    frames
        .into_iter()
        .map(|frame| format!("{frame}\n\n"))
        .collect()
}

async fn proxy_post(base_url: &str, token: &str, body: &Value) -> (u16, Value) {
    let without_scheme = base_url
        .strip_prefix("http://")
        .expect("loopback proxy URL");
    let (authority, base_path) = without_scheme
        .split_once('/')
        .unwrap_or((without_scheme, ""));
    let target = if base_path.is_empty() {
        "/responses".to_string()
    } else {
        format!("/{}/responses", base_path.trim_end_matches('/'))
    };
    let payload = serde_json::to_string(body).expect("request JSON");
    let request = format!(
        "POST {target} HTTP/1.1\r\nhost: {authority}\r\naccept: */*\r\ncontent-type: application/json\r\nauthorization: Bearer {token}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = TcpStream::connect(authority).await.expect("proxy connect");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("proxy write");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("proxy read");
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response head");
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .expect("response status");
    let body = &raw[split + 4..];
    let body = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body)
    } else {
        body.to_vec()
    };
    let json = serde_json::from_slice(&body).expect("proxy JSON");
    (status, json)
}

fn decode_chunked(mut body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|window| window == b"\r\n")
            .expect("chunk size line");
        let size = std::str::from_utf8(&body[..line_end])
            .expect("chunk size")
            .split(';')
            .next()
            .and_then(|size| usize::from_str_radix(size.trim(), 16).ok())
            .expect("chunk size value");
        body = &body[line_end + 2..];
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
    }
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

#[test]
fn sessions_group_members_and_fanout_branches_route_to_their_own_provider_and_key() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            std::env::set_var("NOEXP_TEST_MODE", "1");
            let a_listener = TcpListener::bind("127.0.0.1:0").await.expect("server A");
            let a_addr = a_listener.local_addr().expect("A addr");
            let b_listener = TcpListener::bind("127.0.0.1:0").await.expect("server B");
            let b_addr = b_listener.local_addr().expect("B addr");
            let a_seen = Arc::new(Mutex::new(Vec::new()));
            let b_seen = Arc::new(Mutex::new(Vec::new()));

            let a_capture = Arc::clone(&a_seen);
            let a_task = tokio::spawn(async move {
                let directory = responses::directory(&["gpt-6.1-terra"]);
                for _ in 0..3 {
                    loop {
                        let (socket, request) = responses::read(&a_listener).await;
                        if request.line == "GET /v1/models HTTP/1.1" {
                            responses::reply(socket, "200 OK", "application/json", &directory)
                                .await;
                            continue;
                        }
                        assert_eq!(request.line, "POST /v1/responses HTTP/1.1");
                        a_capture.lock().expect("A capture").push(request);
                        let body = responses::completed("resp_a", responses::message("A-ok"));
                        responses::reply(socket, "200 OK", "text/event-stream", &body).await;
                        break;
                    }
                }
            });
            let b_capture = Arc::clone(&b_seen);
            let b_task = tokio::spawn(async move {
                for _ in 0..3 {
                    let (socket, request) = responses::read(&b_listener).await;
                    assert_eq!(request.line, "POST /v1/chat/completions HTTP/1.1");
                    b_capture.lock().expect("B capture").push(request);
                    responses::reply(socket, "200 OK", "text/event-stream", &chat_sse()).await;
                }
            });

            let credentials = Arc::new(DualCreds {
                noexp_base: format!("http://{a_addr}/v1"),
                deepseek_base: format!("http://{b_addr}/v1"),
                refresh_calls: AtomicUsize::new(0),
            });
            let client = net::HttpModelClient::for_loopback(a_addr).expect("loopback client");
            let proxy = PiGatewayProxy::bind(client, credentials.clone())
                .await
                .expect("bind proxy");

            let mut config = GlobalConfig {
                gateway_transport: GatewayTransport::Http,
                ..GlobalConfig::default()
            };
            config.providers = vec![ModelProviderConfig {
                id: "deepseek".into(),
                name: "DeepSeek".into(),
                base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
                api_kind: kernel::ProviderApiKind::OpenAiCompletions,
                enabled: true,
                api_key: String::new(),
                has_api_key: true,
            }];

            let slots = [
                ("session-noexp", "gpt-6.1-terra"),
                ("session-deepseek", "deepseek/deepseek-chat"),
                ("group-noexp", "gpt-6.1-terra"),
                ("group-deepseek", "deepseek/deepseek-reasoner"),
                ("fanout-noexp", "gpt-6.1-terra"),
                ("fanout-deepseek", "deepseek/deepseek-chat"),
            ];
            let mut run_tokens = Vec::new();
            let mut leases = Vec::new();
            let mut handles = Vec::new();
            for (run_id, model_id) in slots {
                let (provider_id, allowed_models) = app::pi::proxy_binding(&config, model_id);
                let (grant, lease, _rx) = proxy
                    .issue_run_grant(PiProxyRunSpec {
                        run_id: run_id.into(),
                        conversation_id: format!("conv-{run_id}"),
                        provider_id,
                        allowed_models,
                        ..PiProxyRunSpec::default()
                    })
                    .expect("grant");
                run_tokens.push(grant.token.clone());
                let base_url = grant.base_url.clone();
                let token = grant.token.clone();
                let model = model_id.to_string();
                handles.push((
                    model_id,
                    tokio::spawn(async move {
                        proxy_post(
                            &base_url,
                            &token,
                            &json!({"model":model,"input":"hello","stream":false}),
                        )
                        .await
                    }),
                ));
                leases.push(lease);
            }

            for (model_id, handle) in handles {
                let (status, body) = handle.await.expect("request task");
                assert_eq!(status, 200, "{model_id}: {body}");
                let expected = if model_id.starts_with("deepseek/") {
                    "B-ok"
                } else {
                    "A-ok"
                };
                assert_eq!(output_text(&body), expected, "{model_id}: {body}");
            }
            a_task.await.expect("A server");
            b_task.await.expect("B server");
            drop(leases);
            assert_eq!(credentials.refresh_calls.load(Ordering::SeqCst), 0);

            let a_seen = a_seen.lock().expect("A capture");
            let b_seen = b_seen.lock().expect("B capture");
            assert_eq!(a_seen.len(), 3);
            assert_eq!(b_seen.len(), 3);
            for request in a_seen.iter() {
                assert_eq!(
                    request.authorization.as_deref(),
                    Some(format!("Bearer {NOEXP_KEY}").as_str())
                );
                assert!(!request.raw_body.contains(DEEPSEEK_KEY));
                for token in &run_tokens {
                    assert!(!request.raw_body.contains(token));
                }
            }
            for request in b_seen.iter() {
                assert_eq!(
                    request.authorization.as_deref(),
                    Some(format!("Bearer {DEEPSEEK_KEY}").as_str())
                );
                assert!(!request.raw_body.contains(NOEXP_KEY));
                for token in &run_tokens {
                    assert!(!request.raw_body.contains(token));
                }
            }
        });
}

#[test]
fn prop_proxy_binding_always_allows_both_canonical_and_upstream_model_id() {
    use proptest::test_runner::{Config, TestCaseError, TestRunner};

    let mut runner = TestRunner::new(Config::with_cases(64));
    let strat = ("[a-z][a-z0-9-]{1,12}", "[a-z][a-z0-9._-]{1,20}");
    runner
        .run(&strat, |(provider_id, upstream_id)| {
            if provider_id == kernel::NOEXP_PROVIDER_ID {
                return Ok(());
            }
            let mut config = GlobalConfig::default();
            config.providers.push(ModelProviderConfig {
                id: provider_id.clone(),
                name: "Test Provider".to_string(),
                base_url: format!("https://{provider_id}.example.com/v1"),
                api_kind: kernel::ProviderApiKind::OpenAiCompletions,
                enabled: true,
                api_key: String::new(),
                has_api_key: true,
            });
            let canonical = format!("{provider_id}/{upstream_id}");
            let (bound_provider, allowed) = app::pi::proxy_binding(&config, &canonical);
            if bound_provider != provider_id {
                return Err(TestCaseError::fail(format!(
                    "expected provider {provider_id}, got {bound_provider}"
                )));
            }
            if !allowed.contains(&canonical) || !allowed.contains(&upstream_id) {
                return Err(TestCaseError::fail(format!(
                    "allowed_models {allowed:?} must contain both canonical {canonical} and upstream {upstream_id}"
                )));
            }
            if allowed.contains(&format!("{upstream_id}-other")) {
                return Err(TestCaseError::fail(
                    "allowed_models must not permit unrelated model IDs".to_string(),
                ));
            }
            Ok(())
        })
        .expect("proxy_binding canonical+upstream allowlist property");
}
