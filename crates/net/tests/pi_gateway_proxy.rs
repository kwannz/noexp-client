//! 职责：`PiGatewayProxy` 真实环回套接字集成测试（Host/Origin/常量时间可吊销 Bearer 边界、`NET-050..062` HTTP/WS 等价、`NET-060` 重试与零密钥泄漏）。
//! 边界与依赖：归属 `crates/net/tests/`，仅驱动真实 TCP 监听（`PiGatewayProxy` 与本地协议对端），零 Mock 替身。
//! 核心不变量/约束：任何 `Origin` 或非法 `Host` 必返 `403`；吊销后令牌立返 `401`；`AttemptReset` 严格早于重试增量；任何路径零回显原始密钥。
use async_trait::async_trait;
use kernel::pi::{GatewayCredentials, PiProxyEvent};
use kernel::{AppResult, CredentialProvider, GatewayTransport, Secret};
use net::{PiGatewayProxy, PiProxyRunSpec};
#[cfg(feature = "test-gateway")]
use serde_json::{json, Value};
#[cfg(feature = "test-gateway")]
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(feature = "test-gateway")]
use std::time::Duration;
#[cfg(feature = "test-gateway")]
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(feature = "test-gateway")]
use tokio::net::TcpListener;
use tokio::net::TcpStream;
#[cfg(feature = "test-gateway")]
use tokio::sync::Notify;
#[cfg(feature = "test-gateway")]
#[path = "../../../tests/support/responses.rs"]
mod responses;
const RAW_API_KEY: &str = "sk-noexp-live-top-secret-key-998877";
const EXTRA_HEADER_SECRET: &str = "x-sec-tenant-secret-445566";

struct TestCredentialProvider {
    state: Mutex<GatewayCredentials>,
    next_refresh_key: Mutex<Option<String>>,
    refresh_calls: AtomicUsize,
}

impl TestCredentialProvider {
    fn new(base_url: String, api_key: &str, transport: GatewayTransport) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(GatewayCredentials {
                base_url,
                api_key: Secret::new(api_key),
                transport,
                extra_headers: vec![("x-noexp-tenant".into(), EXTRA_HEADER_SECRET.into())],
            }),
            next_refresh_key: Mutex::new(None),
            refresh_calls: AtomicUsize::new(0),
        })
    }

    #[cfg(feature = "test-gateway")]
    fn set_transport(&self, transport: GatewayTransport) {
        self.state.lock().expect("creds lock").transport = transport;
    }

    #[cfg(feature = "test-gateway")]
    fn arm_oauth_refresh(&self, fresh_key: &str) {
        *self.next_refresh_key.lock().expect("refresh lock") = Some(fresh_key.to_owned());
    }
}

#[async_trait]
impl CredentialProvider for TestCredentialProvider {
    async fn resolve_gateway_credentials(&self) -> AppResult<GatewayCredentials> {
        Ok(self.state.lock().expect("creds lock").clone())
    }

    async fn resolve_provider_credentials(
        &self,
        _provider_id: &str,
    ) -> AppResult<GatewayCredentials> {
        self.resolve_gateway_credentials().await
    }

    async fn refresh_oauth_if_needed(&self) -> AppResult<bool> {
        self.refresh_calls.fetch_add(1, Ordering::SeqCst);
        let Some(fresh) = self.next_refresh_key.lock().expect("refresh lock").take() else {
            return Ok(false);
        };
        self.state.lock().expect("creds lock").api_key = Secret::new(fresh);
        Ok(true)
    }
}

async fn send_raw_http(addr: std::net::SocketAddr, raw_req: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).await.expect("connect proxy");
    stream
        .write_all(raw_req.as_bytes())
        .await
        .expect("write raw HTTP");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read HTTP reply");
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").expect("HTTP head/body split");
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .expect("HTTP status code");
    (status, head.to_owned(), body.to_owned())
}

fn assert_zero_secret_leak(haystack: &str, run_token: &str) {
    for secret in [RAW_API_KEY, EXTRA_HEADER_SECRET, run_token] {
        assert!(!haystack.contains(secret), "secret leaked: {haystack}");
    }
}

#[tokio::test]
async fn security_boundary_enforces_host_origin_constant_time_bearer_and_revocation() {
    let foreign_gw = "https://evil-foreign-gateway.example/v1".into();
    let creds = TestCredentialProvider::new(foreign_gw, RAW_API_KEY, GatewayTransport::Http);
    let proxy = PiGatewayProxy::new(creds).await.expect("bind proxy");
    let (addr, port) = (proxy.local_addr(), proxy.port());
    assert!(addr.ip().is_loopback() && port > 0);
    assert_eq!(proxy.base_url(), format!("http://127.0.0.1:{port}/v1"));

    let spec = PiProxyRunSpec {
        run_id: "run-sec-1".into(),
        conversation_id: "conv-sec-1".into(),
        ..PiProxyRunSpec::default()
    };
    let (grant, lease, mut sideband_rx) = proxy.issue_run_grant(spec).expect("issue grant");
    assert_eq!(lease.grant().run_id, "run-sec-1");
    let dbg_grant = format!("{grant:?}");
    assert!(dbg_grant.contains("[REDACTED]") && !dbg_grant.contains(&grant.token));

    // 1. Disallowed, portless, wrong-port, or duplicate Host headers -> 403 NET-071
    let dup_host = format!("Host: 127.0.0.1:{port}\r\nHost: localhost:{port}\r\n");
    for bad_host_hdr in [
        "".to_owned(),
        format!("Host: evil.rebind.example:{port}\r\n"),
        "Host: 127.0.0.1\r\n".to_owned(),
        "Host: localhost:1\r\n".to_owned(),
        dup_host,
    ] {
        let req = format!(
            "GET /v1/models HTTP/1.1\r\n{bad_host_hdr}Authorization: Bearer {}\r\nConnection: close\r\n\r\n",
            grant.token
        );
        let (status, _, body) = send_raw_http(addr, &req).await;
        assert_eq!(status, 403, "expected 403 for Host {bad_host_hdr:?}");
        assert!(body.contains("NET-071"), "{body}");
    }

    // 2. Any Origin header (including null, loopback, or OPTIONS preflight) -> 403 NET-071
    let loop_origin = format!("http://127.0.0.1:{port}");
    for (method, origin_val) in [
        ("POST", "https://evil.example"),
        ("POST", "null"),
        ("GET", loop_origin.as_str()),
        ("OPTIONS", "https://app.evil.example"),
    ] {
        let req = format!(
            "{method} /v1/responses HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin_val}\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            grant.token
        );
        let (status, head, body) = send_raw_http(addr, &req).await;
        assert_eq!(status, 403);
        assert!(!head.to_ascii_lowercase().contains("access-control-allow"));
        assert!(body.contains("NET-071"));
    }

    // 3. Missing, non-Bearer, or mutated Bearer token -> 401 NET-072
    let mut flipped = grant.token.clone().into_bytes();
    *flipped.last_mut().expect("non-empty") ^= 0x01;
    let mutated_token = String::from_utf8(flipped).expect("ascii");
    for auth_hdr in [
        "".to_owned(),
        format!("Authorization: Basic {}\r\n", grant.token),
        "Authorization: Bearer wrong-token\r\n".to_owned(),
        format!("Authorization: Bearer {mutated_token}\r\n"),
    ] {
        let req = format!(
            "GET /v1/models HTTP/1.1\r\nHost: localhost:{port}\r\n{auth_hdr}Connection: close\r\n\r\n"
        );
        let (status, _, body) = send_raw_http(addr, &req).await;
        assert_eq!(status, 401);
        assert!(body.contains("NET-072"));
    }

    // 4. Valid Host (localhost:<port>) + valid Bearer reaches handler; foreign gateway fails closed
    // with NET-010 and leaks zero secret material.
    let payload = r#"{"model":"gpt-6.1-terra","input":"hi","stream":false}"#;
    let valid_req = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        grant.token,
        payload.len()
    );
    let (status, head, body) = send_raw_http(addr, &valid_req).await;
    assert_eq!(status, 400);
    assert!(body.contains("NET-010"), "{body}");
    assert_zero_secret_leak(&format!("{head}\n{body}"), &grant.token);
    let ev = sideband_rx.recv().await.expect("sideband terminal event");
    match ev {
        PiProxyEvent::TerminalError {
            code,
            detail,
            upstream_accepted,
        } => {
            assert_eq!(code, "NET-010");
            assert!(!upstream_accepted);
            assert_zero_secret_leak(&detail, &grant.token);
        }
        other => panic!("expected TerminalError, got {other:?}"),
    }

    // 5. Revocation via lease.revoke(), proxy.revoke_run(), and Drop immediately yields 401.
    assert!(lease.revoke() && !lease.revoke());
    assert_eq!(send_raw_http(addr, &valid_req).await.0, 401);

    let spec2 = PiProxyRunSpec {
        run_id: "run-sec-2".into(),
        ..PiProxyRunSpec::default()
    };
    let (grant2, _lease2, _) = proxy.issue_run_grant(spec2).expect("grant2");
    assert!(proxy.revoke_run("run-sec-2"));
    let req2 = format!("GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n", grant2.token);
    assert_eq!(send_raw_http(addr, &req2).await.0, 401);

    let tok3 = proxy
        .issue_run_grant(PiProxyRunSpec::default())
        .expect("grant3")
        .0
        .token;
    let req3 = format!("GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {tok3}\r\nConnection: close\r\n\r\n");
    assert_eq!(send_raw_http(addr, &req3).await.0, 401);
    proxy.shutdown();
}

#[cfg(feature = "test-gateway")]
mod e2e_gateway {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use net::HttpModelClient;
    use tokio_tungstenite::tungstenite::{
        handshake::server::{ErrorResponse, Request as WsReq, Response as WsResp},
        http::StatusCode as WsStatus,
        Message,
    };

    #[derive(Clone)]
    enum FakeStep {
        Refusal {
            status: u16,
            retry_after: Option<String>,
            body: String,
        },
        Sse(String),
        GatedChunks {
            first: String,
            second: String,
            first_seen: Arc<Notify>,
            release_second: Arc<Notify>,
        },
    }

    #[derive(Default)]
    struct FakeGateway {
        steps: Mutex<VecDeque<FakeStep>>,
        models_401_once: AtomicUsize,
        captured: Mutex<Vec<(String, Vec<(String, String)>, Value)>>,
    }

    impl FakeGateway {
        fn push_steps(&self, items: impl IntoIterator<Item = FakeStep>) {
            let mut q = self.steps.lock().expect("steps lock");
            q.clear();
            q.extend(items);
            self.captured.lock().expect("captured lock").clear();
        }

        fn captured_count(&self) -> usize {
            self.captured.lock().expect("captured lock").len()
        }
    }

    fn reason_phrase(code: u16) -> &'static str {
        match code {
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Payload Too Large",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "OK",
        }
    }

    async fn write_http_reply(
        sock: &mut TcpStream,
        status: u16,
        mime: &str,
        extra_hdr: Option<&str>,
        body: &str,
    ) {
        let extra = extra_hdr.unwrap_or("");
        let pkt = format!(
            "HTTP/1.1 {status} {}\r\nContent-Type: {mime}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            reason_phrase(status),
            body.len()
        );
        let _ = sock.write_all(pkt.as_bytes()).await;
        let _ = sock.flush().await;
    }

    async fn spawn_fake_gateway() -> (std::net::SocketAddr, Arc<FakeGateway>) {
        std::env::set_var("NOEXP_TEST_MODE", "1");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake gw");
        let addr = listener.local_addr().expect("gw addr");
        let state = Arc::new(FakeGateway::default());
        let st = Arc::clone(&state);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let st_conn = Arc::clone(&st);
                tokio::spawn(async move {
                    serve_fake_connection(socket, st_conn).await;
                });
            }
        });
        (addr, state)
    }

    async fn serve_fake_connection(sock: TcpStream, st: Arc<FakeGateway>) {
        let mut peek_buf = [0_u8; 2048];
        let Ok(n) = sock.peek(&mut peek_buf).await else {
            return;
        };
        let preview = String::from_utf8_lossy(&peek_buf[..n]);
        if preview.to_ascii_lowercase().contains("upgrade: websocket") {
            serve_ws_upgrade(sock, st).await;
            return;
        }
        let mut reader = BufReader::new(sock);
        let mut req_line = String::new();
        if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
            return;
        }
        let mut headers = Vec::new();
        let mut content_len = 0_usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some((k, v)) = line.trim_end().split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_owned();
                if key == "content-length" {
                    content_len = val.parse().unwrap_or(0);
                }
                headers.push((key, val));
            }
        }
        let mut raw_body = vec![0_u8; content_len];
        if content_len > 0 && reader.read_exact(&mut raw_body).await.is_err() {
            return;
        }
        let mut sock = reader.into_inner();
        if req_line.starts_with("GET /v1/models ") {
            if st.models_401_once.swap(0, Ordering::SeqCst) == 1 {
                let auth = headers
                    .iter()
                    .find(|(k, _)| k == "authorization")
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("");
                let body = json!({ "code": "INVALID_API_KEY", "message": format!("bad {auth}") })
                    .to_string();
                write_http_reply(&mut sock, 401, "application/json", None, &body).await;
                return;
            }
            let dir = responses::directory(&[kernel::DEFAULT_MODEL_ID]);
            write_http_reply(&mut sock, 200, "application/json", None, &dir).await;
            return;
        }
        let parsed_body: Value = serde_json::from_slice(&raw_body).unwrap_or(Value::Null);
        st.captured
            .lock()
            .expect("cap")
            .push(("http".into(), headers, parsed_body));
        let step = st.steps.lock().expect("steps").pop_front();
        match step {
            Some(FakeStep::Refusal {
                status,
                retry_after,
                body,
            }) => {
                let hdr = retry_after.map(|r| format!("Retry-After: {r}\r\n"));
                write_http_reply(&mut sock, status, "application/json", hdr.as_deref(), &body)
                    .await;
            }
            Some(FakeStep::Sse(sse)) => {
                write_http_reply(&mut sock, 200, "text/event-stream", None, &sse).await;
            }
            Some(FakeStep::GatedChunks {
                first,
                second,
                first_seen,
                release_second,
            }) => {
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                let f1 = format!(
                    "data: {}\n\n",
                    json!({"type":"response.output_text.delta","item_id":"m1","output_index":0,"content_index":0,"delta":first})
                );
                write_chunk(&mut sock, f1.as_bytes()).await;
                first_seen.notify_one();
                release_second.notified().await;
                let full = format!("{first}{second}");
                let rest = format!(
                    "data: {}\n\ndata: {}\n\n",
                    json!({"type":"response.output_text.delta","item_id":"m1","output_index":0,"content_index":0,"delta":second}),
                    json!({"type":"response.completed","response":{"id":"r_gate","status":"completed","output":[{"type":"message","id":"m1","role":"assistant","status":"completed","content":[{"type":"output_text","text":full,"annotations":[]}]}],"usage":{"input_tokens":11,"output_tokens":7,"total_tokens":18}}})
                );
                write_chunk(&mut sock, rest.as_bytes()).await;
                let _ = sock.write_all(b"0\r\n\r\n").await;
            }
            None => {
                let sse = responses::streamed("r_def", "", &["ok"], None);
                write_http_reply(&mut sock, 200, "text/event-stream", None, &sse).await;
            }
        }
    }

    async fn write_chunk(sock: &mut TcpStream, bytes: &[u8]) {
        let head = format!("{:X}\r\n", bytes.len());
        let _ = sock.write_all(head.as_bytes()).await;
        let _ = sock.write_all(bytes).await;
        let _ = sock.write_all(b"\r\n").await;
        let _ = sock.flush().await;
    }

    async fn serve_ws_upgrade(sock: TcpStream, st: Arc<FakeGateway>) {
        let immediate_refusal = {
            let mut q = st.steps.lock().expect("steps");
            match q.front().cloned() {
                // Keep 404 queued so WS 404 fallback to HTTP hits the 404 model_not_found step!
                Some(FakeStep::Refusal {
                    status: 404,
                    retry_after,
                    body,
                }) => Some((404, retry_after, body, false)),
                Some(FakeStep::Refusal {
                    status,
                    retry_after,
                    body,
                }) => {
                    q.pop_front();
                    Some((status, retry_after, body, true))
                }
                _ => None,
            }
        };
        let st_hdr = Arc::clone(&st);
        let ws_res = tokio_tungstenite::accept_hdr_async(
            sock,
            move |req: &WsReq, resp: WsResp| -> Result<WsResp, ErrorResponse> {
                let hdrs: Vec<(String, String)> = req
                    .headers()
                    .iter()
                    .filter_map(|(k, v)| {
                        Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_owned()))
                    })
                    .collect();
                if let Some((status, retry_after, body, record_hit)) = immediate_refusal {
                    if record_hit {
                        st_hdr.captured.lock().expect("cap").push((
                            "ws-upgrade".into(),
                            hdrs,
                            Value::Null,
                        ));
                    }
                    let mut builder = tokio_tungstenite::tungstenite::http::Response::builder()
                        .status(WsStatus::from_u16(status).unwrap_or(WsStatus::BAD_REQUEST))
                        .header("Content-Type", "application/json");
                    if let Some(ra) = retry_after {
                        builder = builder.header("Retry-After", ra);
                    }
                    return Err(builder.body(Some(body)).expect("err resp"));
                }
                Ok(resp)
            },
        )
        .await;
        let Ok(mut ws) = ws_res else {
            return;
        };
        while let Some(Ok(Message::Text(frame))) = ws.next().await {
            let body: Value = serde_json::from_str(&frame).unwrap_or(Value::Null);
            st.captured
                .lock()
                .expect("cap")
                .push(("ws".into(), Vec::new(), body));
            let step = st.steps.lock().expect("steps").pop_front();
            if let Some(FakeStep::Sse(sse)) = step {
                for data in sse.lines().filter_map(|l| l.strip_prefix("data: ")) {
                    if ws
                        .send(Message::Text(data.to_owned().into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn refusal_parity_across_http_and_ws_for_net_050_through_062() {
        let (gw_addr, gw) = spawn_fake_gateway().await;
        let creds = TestCredentialProvider::new(
            format!("http://{gw_addr}/v1"),
            RAW_API_KEY,
            GatewayTransport::Http,
        );
        let client = HttpModelClient::for_loopback(gw_addr).expect("loopback client");
        let proxy = PiGatewayProxy::bind(client, Arc::clone(&creds) as Arc<dyn CredentialProvider>)
            .await
            .expect("bind proxy");
        let http = reqwest::Client::builder().no_proxy().build().expect("http");

        let cases: &[(u16, bool, &str, Option<&str>, &str)] = &[
            (401, true, "API_KEY_REQUIRED", None, "NET-050"),
            (401, true, "INVALID_API_KEY", None, "NET-051"),
            (401, true, "API_KEY_DISABLED", None, "NET-052"),
            (403, true, "API_KEY_EXPIRED", None, "NET-053"),
            (401, true, "USER_INACTIVE", None, "NET-054"),
            (403, true, "INSUFFICIENT_BALANCE", None, "NET-055"),
            (403, true, "GROUP_NOT_ALLOWED", None, "NET-056"),
            (403, true, "ACCESS_DENIED", None, "NET-057"),
            (403, false, "billing_error", None, "NET-058"),
            (429, false, "insufficient_quota", None, "NET-059"),
            (404, false, "model_not_found", None, "NET-061"),
            (429, false, "rate_limit_exceeded", None, "NET-062"),
            (429, false, "rate_limit_exceeded", Some("121"), "NET-062"),
            (429, false, "rate_limit_exceeded", Some("86400"), "NET-062"),
        ];

        for &(status_code, flat, label, retry_after, expected_code) in cases {
            let err_body = if flat {
                json!({ "code": label, "message": format!("refused {RAW_API_KEY}") }).to_string()
            } else {
                json!({ "error": { "type": label, "message": format!("refused {RAW_API_KEY}") } })
                    .to_string()
            };
            let mut results = Vec::new();
            for transport in [GatewayTransport::Http, GatewayTransport::Websocket] {
                creds.set_transport(transport);
                gw.push_steps([FakeStep::Refusal {
                    status: status_code,
                    retry_after: retry_after.map(str::to_owned),
                    body: err_body.clone(),
                }]);
                let (grant, _lease, mut sideband) = proxy
                    .issue_run_grant(PiProxyRunSpec::default())
                    .expect("grant");
                let req_body = json!({"model": kernel::DEFAULT_MODEL_ID, "input": "check refusal", "stream": true});
                let resp = http
                    .post(format!("{}/responses", grant.base_url))
                    .bearer_auth(&grant.token)
                    .json(&req_body)
                    .send()
                    .await
                    .expect("proxy HTTP reply");
                let got_status = resp.status().as_u16();
                let got_text = resp.text().await.expect("body text");
                assert_zero_secret_leak(&got_text, &grant.token);
                let parsed: Value = serde_json::from_str(&got_text).expect("error JSON");
                assert_eq!(parsed["error"]["code"], expected_code);
                assert_eq!(got_status, status_code);
                assert_eq!(gw.captured_count(), 1, "must not retry {expected_code}");

                let mut events = Vec::new();
                while let Ok(ev) = sideband.try_recv() {
                    events.push(ev);
                }
                if matches!(transport, GatewayTransport::Websocket) && status_code == 404 {
                    assert!(matches!(
                        events.remove(0),
                        PiProxyEvent::Notice { code, detail }
                            if code == "NET-015"
                                && detail == "WebSocket unavailable. Switching to Responses over HTTP."
                    ));
                }
                assert_eq!(events.len(), 1, "{events:?}");
                let PiProxyEvent::TerminalError {
                    code,
                    detail,
                    upstream_accepted,
                } = &events[0]
                else {
                    panic!("unexpected sideband event {:?}", events[0]);
                };
                assert_eq!(code, expected_code);
                assert!(!upstream_accepted);
                assert_zero_secret_leak(detail, &grant.token);
                results.push((got_status, code.clone()));
            }
            assert_eq!(
                results[0], results[1],
                "HTTP/WS parity mismatch for {expected_code}"
            );
        }
    }

    #[tokio::test]
    async fn net_060_bounded_retry_emits_attempt_reset_before_deltas_and_midstream_503_never_retries(
    ) {
        let (gw_addr, gw) = spawn_fake_gateway().await;
        let creds = TestCredentialProvider::new(
            format!("http://{gw_addr}/v1"),
            RAW_API_KEY,
            GatewayTransport::Http,
        );
        let client = HttpModelClient::for_loopback(gw_addr).expect("loopback client");
        let proxy = PiGatewayProxy::bind(client, Arc::clone(&creds) as Arc<dyn CredentialProvider>)
            .await
            .expect("bind proxy");
        let http = reqwest::Client::builder().no_proxy().build().expect("http");

        for transport in [GatewayTransport::Http, GatewayTransport::Websocket] {
            creds.set_transport(transport);
            gw.push_steps([
                FakeStep::Refusal {
                    status: 429,
                    retry_after: Some("0.02".into()),
                    body: json!({ "error": { "type": "rate_limit_exceeded", "message": "rpm" } })
                        .to_string(),
                },
                FakeStep::Sse(responses::streamed(
                    "r_ok",
                    "think-1",
                    &["rpm-", "recovered"],
                    Some(json!({ "input_tokens": 12, "output_tokens": 5, "total_tokens": 17 })),
                )),
            ]);
            let (grant, _lease, mut sideband) = proxy
                .issue_run_grant(PiProxyRunSpec::default())
                .expect("grant");
            let mut resp = http
                .post(format!("{}/responses", grant.base_url))
                .bearer_auth(&grant.token)
                .json(&json!({"model": kernel::DEFAULT_MODEL_ID, "input": "retry me", "stream": true}))
                .send()
                .await
                .expect("send retry turn");
            assert_eq!(resp.status().as_u16(), 200);

            // TransientError(NET-060) & AttemptReset MUST already be queued before any delta is read!
            let ev1 = sideband.try_recv().expect("TransientError already emitted");
            let ev2 = sideband.try_recv().expect("AttemptReset already emitted");
            assert!(
                matches!(ev1, PiProxyEvent::TransientError { ref code, .. } if code == "NET-060"),
                "{ev1:?}"
            );
            assert_eq!(
                ev2,
                PiProxyEvent::AttemptReset {
                    attempt: 2,
                    reason_code: "NET-060".into()
                }
            );

            let mut sse_body = String::new();
            while let Some(chunk) = resp.chunk().await.expect("SSE chunk") {
                sse_body.push_str(&String::from_utf8_lossy(&chunk));
            }
            assert!(
                sse_body.contains("rpm-")
                    && sse_body.contains("recovered")
                    && sse_body.contains("response.completed")
            );
            let ev3 = sideband.recv().await.expect("Usage event");
            assert!(matches!(ev3, PiProxyEvent::Usage(u) if u.total_tokens == Some(17)));
            assert_eq!(gw.captured_count(), 2);

            // Mid-stream 503 after first delta: NO retry, upstream_accepted == true, SSE error frame!
            let partial_503 = format!(
                "data: {}\n\ndata: {}\n\n",
                json!({"type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0,"delta":"partial-kept"}),
                json!({"type":"error","status":503,"error":{"type":"service_unavailable","code":"server_error","message":format!("boom {EXTRA_HEADER_SECRET}")}})
            );
            gw.push_steps([FakeStep::Sse(partial_503)]);
            let (grant2, _lease2, mut sb2) = proxy
                .issue_run_grant(PiProxyRunSpec::default())
                .expect("grant2");
            let mid_text = http
                .post(format!("{}/responses", grant2.base_url))
                .bearer_auth(&grant2.token)
                .json(&json!({ "model": kernel::DEFAULT_MODEL_ID, "input": "mid503", "stream": true }))
                .send()
                .await
                .expect("midstream response")
                .text()
                .await
                .expect("midstream text");
            assert_eq!(gw.captured_count(), 1, "mid-stream error must never retry");
            assert!(mid_text.contains("partial-kept") && mid_text.contains("event: error"));
            assert_zero_secret_leak(&mid_text, &grant2.token);
            let PiProxyEvent::TerminalError {
                upstream_accepted,
                detail,
                ..
            } = sb2.recv().await.expect("term")
            else {
                panic!("expected TerminalError");
            };
            assert!(upstream_accepted);
            assert_zero_secret_leak(&detail, &grant2.token);
        }
    }

    async fn post_json(
        http: &reqwest::Client,
        grant: &kernel::pi::PiProxyTokenGrant,
        body: Value,
    ) -> Value {
        http.post(format!("{}/responses", grant.base_url))
            .bearer_auth(&grant.token)
            .json(&body)
            .send()
            .await
            .expect("responses call")
            .json()
            .await
            .expect("responses json")
    }

    #[tokio::test]
    async fn live_sse_streaming_legacy_tool_aliases_oauth_refresh_and_ce11_ws_reuse() {
        let (gw_addr, gw) = spawn_fake_gateway().await;
        let creds = TestCredentialProvider::new(
            format!("http://{gw_addr}/v1"),
            "oauth-expired-key-000",
            GatewayTransport::Http,
        );
        // Use PiGatewayProxy::new() directly to verify loopback GatewayCredentials.base_url support!
        let proxy = PiGatewayProxy::new(Arc::clone(&creds) as Arc<dyn CredentialProvider>)
            .await
            .expect("new proxy");
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("direct test client");

        // 1. OAuth 401 refresh on /v1/models
        gw.models_401_once.store(1, Ordering::SeqCst);
        creds.arm_oauth_refresh(RAW_API_KEY);
        let (grant, _lease, mut sideband) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-live".into(),
                conversation_id: "conv-cache-1".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("grant");
        let models_resp: Value = http
            .get(format!("{}/models", grant.base_url))
            .bearer_auth(&grant.token)
            .send()
            .await
            .expect("models call")
            .json()
            .await
            .expect("models json");
        assert_eq!(creds.refresh_calls.load(Ordering::SeqCst), 1);
        assert_eq!(models_resp["data"][0]["id"], kernel::DEFAULT_MODEL_ID);

        // 2. Real-time unbuffered SSE streaming (chunk 1 arrives before upstream releases chunk 2)
        let first_seen = Arc::new(Notify::new());
        let release_second = Arc::new(Notify::new());
        gw.push_steps([FakeStep::GatedChunks {
            first: "live-chunk-1-".into(),
            second: "live-chunk-2".into(),
            first_seen: Arc::clone(&first_seen),
            release_second: Arc::clone(&release_second),
        }]);
        let mut live_resp = http
            .post(format!("{}/responses", grant.base_url))
            .bearer_auth(&grant.token)
            .json(&json!({ "model": kernel::DEFAULT_MODEL_ID, "input": "stream live", "stream": true }))
            .send()
            .await
            .expect("live response");
        first_seen.notified().await;
        let mut acc_sse = String::new();
        while !acc_sse.contains("live-chunk-1-") {
            let ch = tokio::time::timeout(Duration::from_secs(2), live_resp.chunk())
                .await
                .expect("chunk 1 arrived without waiting for chunk 2")
                .expect("chunk ok")
                .expect("bytes");
            acc_sse.push_str(&String::from_utf8_lossy(&ch));
        }
        release_second.notify_one();
        while let Some(ch) = live_resp.chunk().await.expect("rest chunks") {
            acc_sse.push_str(&String::from_utf8_lossy(&ch));
        }
        assert!(acc_sse.contains("live-chunk-2") && acc_sse.contains("response.completed"));
        let _ = sideband.recv().await;

        // 3. Legacy contract tool-name normalization (workspace_terminal_exec -> bash when undeclared)
        gw.push_steps([
            FakeStep::Sse(responses::tool_call(
                "call_legacy",
                "workspace_terminal_exec",
                r#"{"command":"pwd"}"#,
            )),
            FakeStep::Sse(responses::tool_call(
                "call_explicit",
                "workspace_terminal_exec",
                r#"{"command":"ls"}"#,
            )),
        ]);
        let norm_json = post_json(
            &http,
            &grant,
            json!({
                "model": kernel::DEFAULT_MODEL_ID,
                "input": "run tool",
                "tools": [{"type": "function", "name": "bash"}, {"type": "function", "name": "read"}],
                "stream": false
            }),
        )
        .await;
        assert_eq!(norm_json["output"][0]["name"], "bash");

        let explicit_json = post_json(
            &http,
            &grant,
            json!({
                "model": kernel::DEFAULT_MODEL_ID,
                "input": "run explicit",
                "tools": [{"type": "function", "name": "workspace_terminal_exec"}, {"type": "function", "name": "bash"}],
                "stream": false
            }),
        )
        .await;
        assert_eq!(
            explicit_json["output"][0]["name"],
            "workspace_terminal_exec"
        );

        // 4. CE-11 WebSocket previous_response_id reuse across two turns of the same run lease
        creds.set_transport(GatewayTransport::Websocket);
        gw.push_steps([
            FakeStep::Sse(responses::streamed("resp_turn_1", "", &["first"], None)),
            FakeStep::Sse(responses::streamed("resp_turn_2", "", &["second"], None)),
        ]);
        let msg1 = json!({"role": "user", "content": [{"type": "input_text", "text": "t1"}]});
        let msg_a1 = json!({"type": "message", "id": "msg_assistant", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": "first", "annotations": []}]});
        let msg2 = json!({"role": "user", "content": [{"type": "input_text", "text": "t2"}]});
        for inp in [vec![msg1.clone()], vec![msg1, msg_a1, msg2]] {
            let r = post_json(
                &http,
                &grant,
                json!({"model": kernel::DEFAULT_MODEL_ID, "instructions": "same", "input": inp, "stream": false}),
            )
            .await;
            assert_eq!(r["status"], "completed");
        }
        let captured = gw.captured.lock().expect("cap").clone();
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[1].2["previous_response_id"], "resp_turn_1");
        assert_eq!(captured[1].2["prompt_cache_key"], "conv-cache-1");

        // 5. CE-11d structured prompt_cache_key parameter rejection automatically retries without key
        creds.set_transport(GatewayTransport::Http);
        gw.push_steps([
            FakeStep::Refusal {
                status: 400,
                retry_after: None,
                body: json!({"error": {"param": "prompt_cache_key", "message": "unknown param"}})
                    .to_string(),
            },
            FakeStep::Sse(responses::streamed(
                "resp_nokey",
                "",
                &["fallback-ok"],
                None,
            )),
        ]);
        let fallback_resp = post_json(
            &http,
            &grant,
            json!({
                "model": kernel::DEFAULT_MODEL_ID,
                "input": "cache-key-fallback",
                "prompt_cache_key": "explicit-cache-key",
                "stream": false
            }),
        )
        .await;
        assert_eq!(
            fallback_resp["output"][0]["content"][0]["text"],
            "fallback-ok"
        );
        let cap2 = gw.captured.lock().expect("cap").clone();
        assert_eq!(cap2.len(), 2);
        assert_eq!(cap2[0].2["prompt_cache_key"], "explicit-cache-key");
        assert!(cap2[1].2.get("prompt_cache_key").is_none());
    }

    #[tokio::test]
    async fn request_scoped_disconnect_and_model_tool_allowlists_isolate_sibling_turns() {
        let (gw_addr, gw) = spawn_fake_gateway().await;
        let creds = TestCredentialProvider::new(
            format!("http://{gw_addr}/v1"),
            RAW_API_KEY,
            GatewayTransport::Http,
        );
        let client = HttpModelClient::for_loopback(gw_addr).expect("loopback client");
        let proxy = PiGatewayProxy::bind(client, creds).await.expect("bind");
        let http = reqwest::Client::builder().no_proxy().build().expect("http");

        let (grant, lease, _sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                declared_tools: vec!["bash".into(), "read".into()],
                ..PiProxyRunSpec::default()
            })
            .expect("grant");
        lease.restrict_models(vec![kernel::DEFAULT_MODEL_ID.to_owned()]);
        let url = format!("{}/responses", grant.base_url);

        // 1. Undeclared tool, unauthorized model, & malformed model rejected 400 NET-073 before upstream hit.
        for bad_body in [
            json!({"model": kernel::DEFAULT_MODEL_ID, "input": "x", "tools": [{"type": "function", "name": "write"}], "stream": false}),
            json!({"model": "unpinned-other-model", "input": "x", "stream": false}),
            json!({"model": "../bad model", "input": "x", "stream": false}),
        ] {
            let r = http
                .post(&url)
                .bearer_auth(&grant.token)
                .json(&bad_body)
                .send()
                .await
                .unwrap();
            assert_eq!(r.status().as_u16(), 400, "{bad_body}");
        }
        assert_eq!(gw.captured_count(), 0);

        // 2. Pre-header client disconnect aborts Retry-After sleep without firing retry #2.
        gw.push_steps([
            FakeStep::Refusal {
                status: 429,
                retry_after: Some("0.20".into()),
                body: json!({"error": {"type": "rate_limit_exceeded", "message": "rpm"}})
                    .to_string(),
            },
            FakeStep::Sse(responses::streamed("r_unwanted", "", &["wasted"], None)),
        ]);
        let _ = tokio::time::timeout(
            Duration::from_millis(45),
            http.post(&url).bearer_auth(&grant.token).json(&json!({"model": kernel::DEFAULT_MODEL_ID, "input": "drop-pre-head", "stream": true})).send(),
        ).await;
        tokio::time::sleep(Duration::from_millis(260)).await;
        assert_eq!(
            gw.captured_count(),
            1,
            "pre-header disconnect must stop upstream retry"
        );

        // 3. Mid-stream client disconnect cancels ONLY that request; sibling turn on same grant succeeds!
        let (s1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        gw.push_steps([
            FakeStep::GatedChunks {
                first: "c1".into(),
                second: "c2".into(),
                first_seen: Arc::clone(&s1),
                release_second: Arc::clone(&r2),
            },
            FakeStep::Sse(responses::streamed("r_sib", "", &["sibling-alive"], None)),
        ]);
        let resp_aborted = http
            .post(&url)
            .bearer_auth(&grant.token)
            .json(&json!({"model": kernel::DEFAULT_MODEL_ID, "input": "abort-me", "stream": true}))
            .send()
            .await
            .unwrap();
        s1.notified().await;
        drop(resp_aborted);
        tokio::time::sleep(Duration::from_millis(25)).await;
        r2.notify_one();

        let sib: Value = http.post(&url).bearer_auth(&grant.token).json(&json!({"model": kernel::DEFAULT_MODEL_ID, "input": "sib", "tools": [{"type": "function", "name": "read"}], "stream": false})).send().await.unwrap().json().await.unwrap();
        assert_eq!(
            sib["output"][0]["content"][0]["text"], "sibling-alive",
            "{sib}"
        );
    }
}
