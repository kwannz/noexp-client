//! 职责：留存台账第 2 类（HTTP/WS 拒答等价、有界重试、`AttemptReset` 前缀、`WsPoolKey` 隔离）与第 8 类（Qdrant 分页/索引完整性）属性测试。
//! 边界与依赖：作为 `crates/net` 集成测试运行（`test-gateway`），驱动真实 `HttpModelClient`、`PiGatewayProxy`、`QdrantMemoryStore` 与环回 TCP/WS 对端。
//! 核心不变量/约束：HTTP 与 WS 对 `NET-050..062` 及超窗给出完全一致分类；`retry_after <= 120s` 且重试前必发 `AttemptReset`；`WsPoolKey` 四元组严格无碰撞；Qdrant 分页无截断且游标停滞必报错。

#![cfg(feature = "test-gateway")]

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use kernel::pi::{GatewayCredentials, PiProxyEvent};
use kernel::{
    AppResult, CredentialProvider, ErrorClass, GatewayTransport, GlobalConfig, MemoryEntry,
    MemorySource, MemoryStore, ModelClient, ModelStreamRequest, Secret, CONTEXT_OVERFLOW_CODE,
    DEFAULT_MODEL_ID, MAX_HONORED_RETRY_AFTER,
};
use net::pi_gateway_proxy::{WsLaneKind, WsPoolKey};
use net::{
    effective_first_byte_timeout, parse_retry_after_header, HttpModelClient, PiGatewayProxy,
    PiProxyRunSpec, QdrantMemoryStore, MAX_FIRST_BYTE_TIMEOUT,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

#[path = "../../../tests/support/responses.rs"]
mod responses;

#[derive(Clone, Debug)]
struct PlannedReply {
    status: &'static str,
    content_type: &'static str,
    retry_after: Option<String>,
    body: String,
    ws_in_band: bool,
}

#[derive(Default)]
struct DualGatewayState {
    queue: Mutex<VecDeque<PlannedReply>>,
    requests: AtomicUsize,
}

async fn spawn_dual_gateway() -> (std::net::SocketAddr, Arc<DualGatewayState>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dual gw");
    let addr = listener.local_addr().expect("addr");
    let state = Arc::new(DualGatewayState::default());
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            tokio::spawn(serve_dual_conn(sock, Arc::clone(&st)));
        }
    });
    (addr, state)
}

async fn serve_dual_conn(mut sock: TcpStream, st: Arc<DualGatewayState>) {
    let mut head = Vec::with_capacity(1024);
    let mut one = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if sock.read(&mut one).await.ok().filter(|&n| n == 1).is_none() {
            return;
        }
        head.push(one[0]);
        if head.len() > 32 * 1024 {
            return;
        }
    }
    let head_str = String::from_utf8_lossy(&head);
    let mut content_len = 0_usize;
    let mut is_ws = false;
    let mut ws_key = String::new();
    for line in head_str.lines() {
        let low = line.to_ascii_lowercase();
        if let Some(v) = low.strip_prefix("content-length:") {
            content_len = v.trim().parse().unwrap_or(0);
        } else if low.starts_with("upgrade:") && low.contains("websocket") {
            is_ws = true;
        } else if low.starts_with("sec-websocket-key:") {
            ws_key = line
                .split_once(':')
                .map_or("", |(_, v)| v.trim())
                .to_owned();
        }
    }
    if content_len > 0 {
        let mut body_buf = vec![0_u8; content_len];
        if sock.read_exact(&mut body_buf).await.is_err() {
            return;
        }
    }
    if head_str.starts_with("GET /v1/models ") {
        let dir = responses::directory(&[DEFAULT_MODEL_ID]);
        let pkt = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{dir}",
            dir.len()
        );
        let _ = sock.write_all(pkt.as_bytes()).await;
        return;
    }

    st.requests.fetch_add(1, Ordering::SeqCst);
    let Some(plan) = st.queue.lock().unwrap().pop_front() else {
        return;
    };

    if is_ws && plan.ws_in_band {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::protocol::Role;
        use tokio_tungstenite::tungstenite::Message;

        let accept =
            tokio_tungstenite::tungstenite::handshake::derive_accept_key(ws_key.as_bytes());
        let hs = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if sock.write_all(hs.as_bytes()).await.is_err() {
            return;
        }
        let mut ws =
            tokio_tungstenite::WebSocketStream::from_raw_socket(sock, Role::Server, None).await;
        let _ = ws.next().await;
        for line in plan.body.lines() {
            let frame = line.strip_prefix("data: ").unwrap_or(line);
            if !frame.trim().is_empty()
                && ws
                    .send(Message::Text(frame.to_owned().into()))
                    .await
                    .is_err()
            {
                return;
            }
        }
        let _ = ws.close(None).await;
        return;
    }

    let retry_hdr = plan
        .retry_after
        .as_deref()
        .map_or_else(String::new, |v| format!("Retry-After: {v}\r\n"));
    let pkt = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\n{retry_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        plan.status,
        plan.content_type,
        plan.body.len(),
        plan.body
    );
    let _ = sock.write_all(pkt.as_bytes()).await;
}

#[derive(Clone, Copy, Debug)]
enum RefusalCase {
    FlatCode(&'static str, &'static str, &'static str),
    BillingError,
    InsufficientQuota,
    RateLimitBounded(u64),
    RateLimitOverCeiling(u64),
    RateLimitNoHeader,
    ModelNotFound,
    ContextOverflow413,
    ContextOverflowWording,
    Http200JsonError,
    MalformedSseJson,
    GenericStatus(&'static str, u16),
}

fn refusal_case_strategy() -> impl Strategy<Value = RefusalCase> {
    prop_oneof![
        prop::sample::select(vec![
            ("401 Unauthorized", "API_KEY_REQUIRED", "NET-050"),
            ("401 Unauthorized", "INVALID_API_KEY", "NET-051"),
            ("403 Forbidden", "API_KEY_DISABLED", "NET-052"),
            ("401 Unauthorized", "API_KEY_EXPIRED", "NET-053"),
            ("403 Forbidden", "USER_INACTIVE", "NET-054"),
            ("402 Payment Required", "INSUFFICIENT_BALANCE", "NET-055"),
            ("403 Forbidden", "GROUP_NOT_ALLOWED", "NET-056"),
            ("403 Forbidden", "ACCESS_DENIED", "NET-057"),
        ])
        .prop_map(|(st, raw, code)| RefusalCase::FlatCode(st, raw, code)),
        Just(RefusalCase::BillingError),
        Just(RefusalCase::InsufficientQuota),
        (0_u64..=120).prop_map(RefusalCase::RateLimitBounded),
        (121_u64..=86_400).prop_map(RefusalCase::RateLimitOverCeiling),
        Just(RefusalCase::RateLimitNoHeader),
        Just(RefusalCase::ModelNotFound),
        Just(RefusalCase::ContextOverflow413),
        Just(RefusalCase::ContextOverflowWording),
        Just(RefusalCase::Http200JsonError),
        Just(RefusalCase::MalformedSseJson),
        prop::sample::select(vec![
            ("400 Bad Request", 400_u16),
            ("408 Request Timeout", 408),
            ("429 Too Many Requests", 429),
            ("500 Internal Server Error", 500),
            ("502 Bad Gateway", 502),
            ("503 Service Unavailable", 503),
            ("504 Gateway Timeout", 504),
        ])
        .prop_map(|(s, code)| RefusalCase::GenericStatus(s, code)),
    ]
}

fn build_planned_reply(
    case: RefusalCase,
    msg_tag: &str,
) -> (PlannedReply, Option<&'static str>, u16) {
    match case {
        RefusalCase::FlatCode(status, raw_code, expected) => {
            let sc = status[..3].parse::<u16>().unwrap();
            (
                PlannedReply {
                    status,
                    content_type: "application/json",
                    retry_after: None,
                    body: json!({ "code": raw_code, "message": msg_tag }).to_string(),
                    ws_in_band: false,
                },
                Some(expected),
                sc,
            )
        }
        RefusalCase::BillingError => (
            PlannedReply {
                status: "402 Payment Required",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "error": { "type": "billing_error", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-058"),
            402,
        ),
        RefusalCase::InsufficientQuota => (
            PlannedReply {
                status: "429 Too Many Requests",
                content_type: "application/json",
                retry_after: Some("10".into()),
                body: json!({ "error": { "code": "insufficient_quota", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-059"),
            429,
        ),
        RefusalCase::RateLimitBounded(secs) => (
            PlannedReply {
                status: "429 Too Many Requests",
                content_type: "application/json",
                retry_after: Some(secs.to_string()),
                body: json!({ "error": { "type": "rate_limit_exceeded", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-060"),
            429,
        ),
        RefusalCase::RateLimitOverCeiling(secs) => (
            PlannedReply {
                status: "429 Too Many Requests",
                content_type: "application/json",
                retry_after: Some(secs.to_string()),
                body: json!({ "error": { "type": "rate_limit_exceeded", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-062"),
            429,
        ),
        RefusalCase::RateLimitNoHeader => (
            PlannedReply {
                status: "429 Too Many Requests",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "error": { "type": "rate_limit_exceeded", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-062"),
            429,
        ),
        RefusalCase::ModelNotFound => (
            PlannedReply {
                status: "400 Bad Request",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "error": { "code": "model_not_found", "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some("NET-061"),
            400,
        ),
        RefusalCase::ContextOverflow413 => (
            PlannedReply {
                status: "413 Payload Too Large",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "error": { "message": msg_tag } }).to_string(),
                ws_in_band: false,
            },
            Some(CONTEXT_OVERFLOW_CODE),
            413,
        ),
        RefusalCase::ContextOverflowWording => (
            PlannedReply {
                status: "400 Bad Request",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "error": { "message": format!("This prompt exceeds the context window ({msg_tag})") } }).to_string(),
                ws_in_band: false,
            },
            Some(CONTEXT_OVERFLOW_CODE),
            400,
        ),
        RefusalCase::Http200JsonError => (
            PlannedReply {
                status: "200 OK",
                content_type: "application/json",
                retry_after: None,
                body: json!({ "type": "error", "error": { "code": "overloaded", "type": "server_error", "message": msg_tag } }).to_string(),
                ws_in_band: true,
            },
            None,
            200,
        ),
        RefusalCase::MalformedSseJson => (
            PlannedReply {
                status: "200 OK",
                content_type: "text/event-stream",
                retry_after: None,
                body: "data: {not-valid-json\n\n".into(),
                ws_in_band: true,
            },
            None,
            200,
        ),
        RefusalCase::GenericStatus(status, sc) => (
            PlannedReply {
                status,
                content_type: "application/json",
                retry_after: (sc == 429 || sc == 503).then(|| "3".to_string()),
                body: json!({ "error": { "message": format!("generic-{msg_tag}") } }).to_string(),
                ws_in_band: false,
            },
            None,
            sc,
        ),
    }
}

#[test]
fn prop_http_vs_ws_refusal_parity_and_retry_ceiling() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (addr, gw, http_client, ws_client) = rt.block_on(async {
        let (addr, gw) = spawn_dual_gateway().await;
        let hc = HttpModelClient::for_loopback(addr).expect("http client");
        let wc = HttpModelClient::for_loopback(addr).expect("ws client");
        let seed_cfg = GlobalConfig {
            api_key: "sk-prop-net-seed-1111".into(),
            has_api_key: true,
            gateway_transport: GatewayTransport::Http,
            ..GlobalConfig::default()
        };
        hc.sync_gateway_models(&seed_cfg)
            .await
            .expect("sync http models");
        wc.sync_gateway_models(&seed_cfg)
            .await
            .expect("sync ws models");
        (addr, gw, hc, wc)
    });
    let _ = addr;

    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::default());
    runner
        .run(
            &(refusal_case_strategy(), "[a-z0-9]{4,12}"),
            |(case, tag)| {
                rt.block_on(async {
                    let (plan, expected_code, status_u16) = build_planned_reply(case, &tag);
                    {
                        let mut q = gw.queue.lock().unwrap();
                        q.clear();
                        q.push_back(plan.clone());
                        q.push_back(plan);
                    }
                    let (_tx, mut rx_h) = watch::channel(false);
                    let (_tx2, mut rx_w) = watch::channel(false);

                    let http_cfg = GlobalConfig {
                        api_key: "sk-prop-net-seed-1111".into(),
                        has_api_key: true,
                        gateway_transport: GatewayTransport::Http,
                        ..GlobalConfig::default()
                    };
                    let ws_cfg = GlobalConfig {
                        gateway_transport: GatewayTransport::Websocket,
                        ..http_cfg.clone()
                    };

                    let req_h = ModelStreamRequest::auxiliary(&http_cfg, "sys", "ping");
                    let req_w = ModelStreamRequest::auxiliary(&ws_cfg, "sys", "ping");

                    let h_err = http_client
                        .stream_turn(req_h, &mut rx_h, &|_, _| {})
                        .await
                        .expect_err("HTTP attempt must fail");
                    let w_err = ws_client
                        .stream_turn(req_w, &mut rx_w, &|_, _| {})
                        .await
                        .expect_err("WS attempt must fail");

                    assert_eq!(
                        h_err.error.code(),
                        w_err.error.code(),
                        "HTTP vs WS code mismatch for {case:?}"
                    );
                    assert_eq!(
                        h_err.error.class(),
                        w_err.error.class(),
                        "HTTP vs WS class mismatch for {case:?}"
                    );
                    assert_eq!(
                        h_err.retryable, w_err.retryable,
                        "HTTP vs WS retryable mismatch for {case:?}"
                    );
                    assert_eq!(
                        h_err.retry_after, w_err.retry_after,
                        "HTTP vs WS retry_after mismatch for {case:?}"
                    );

                    if let Some(code) = expected_code {
                        assert_eq!(h_err.error.code(), code);
                    }
                    if h_err.retryable {
                        assert!(
                            matches!(status_u16, 408 | 429 | 500..=599),
                            "retryable error on non-retryable HTTP status {status_u16}: {h_err:?}"
                        );
                        assert_eq!(h_err.error.class(), ErrorClass::Transient);
                    }
                    if h_err.error.code() == "NET-060" {
                        assert!(h_err.retryable);
                        assert!(h_err.retry_after.unwrap() <= MAX_HONORED_RETRY_AFTER);
                    }
                    if matches!(
                        case,
                        RefusalCase::RateLimitOverCeiling(_)
                            | RefusalCase::RateLimitNoHeader
                            | RefusalCase::Http200JsonError
                            | RefusalCase::MalformedSseJson
                    ) {
                        assert!(!h_err.retryable, "{case:?} must NEVER auto-retry");
                    }
                });
                Ok(())
            },
        )
        .expect("prop_http_vs_ws_refusal_parity_and_retry_ceiling");
}

struct StaticLoopbackCreds {
    base_url: String,
}

#[async_trait]
impl CredentialProvider for StaticLoopbackCreds {
    async fn resolve_gateway_credentials(&self) -> AppResult<GatewayCredentials> {
        Ok(GatewayCredentials {
            base_url: self.base_url.clone(),
            api_key: Secret::new("sk-proxy-prop-secret-9999"),
            transport: GatewayTransport::Http,
            extra_headers: Vec::new(),
        })
    }

    async fn resolve_provider_credentials(
        &self,
        _provider_id: &str,
    ) -> AppResult<GatewayCredentials> {
        self.resolve_gateway_credentials().await
    }

    async fn refresh_oauth_if_needed(&self) -> AppResult<bool> {
        Ok(false)
    }
}

#[tokio::test]
async fn prop_pi_proxy_bounded_retry_emits_attempt_reset_prefix_and_rejects_unbounded_wait() {
    let (addr, gw) = spawn_dual_gateway().await;
    let client = HttpModelClient::for_loopback(addr).expect("loopback client");
    let creds = Arc::new(StaticLoopbackCreds {
        base_url: format!("http://{addr}/v1"),
    });
    let proxy = PiGatewayProxy::bind(client, creds)
        .await
        .expect("bind proxy");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    for retry_count in 1_u32..=3 {
        gw.requests.store(0, Ordering::SeqCst);
        {
            let mut q = gw.queue.lock().unwrap();
            q.clear();
            for _ in 0..retry_count {
                q.push_back(PlannedReply {
                    status: "429 Too Many Requests",
                    content_type: "application/json",
                    retry_after: Some("0.002".into()),
                    body: json!({ "error": { "type": "rate_limit_exceeded", "message": "rpm" } })
                        .to_string(),
                    ws_in_band: false,
                });
            }
            q.push_back(PlannedReply {
                status: "200 OK",
                content_type: "text/event-stream",
                retry_after: None,
                body: responses::streamed("resp_recovered", "", &["ok-after-retry"], None),
                ws_in_band: false,
            });
        }
        let (grant, _lease, mut sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: format!("run-retry-{retry_count}"),
                conversation_id: format!("conv-retry-{retry_count}"),
                ..PiProxyRunSpec::default()
            })
            .unwrap();

        let resp = http
            .post(format!("{}/responses", grant.base_url))
            .bearer_auth(&grant.token)
            .json(&json!({
                "model": DEFAULT_MODEL_ID,
                "instructions": "sys",
                "input": [{"role": "user", "content": [{"type": "input_text", "text": "hi"}]}],
                "stream": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);

        let mut resets = Vec::new();
        while let Ok(ev) = sb.try_recv() {
            if let PiProxyEvent::AttemptReset {
                attempt,
                reason_code,
            } = ev
            {
                resets.push((attempt, reason_code));
            }
        }
        let expected_resets: Vec<(u32, String)> = (2..=retry_count + 1)
            .map(|a| (a, "NET-060".to_string()))
            .collect();
        assert_eq!(
            resets, expected_resets,
            "AttemptReset must precede every retry"
        );
    }

    // Retry-After > 120s (`NET-062`) must fail in 1 upstream request with 0 AttemptReset events.
    gw.requests.store(0, Ordering::SeqCst);
    {
        let mut q = gw.queue.lock().unwrap();
        q.clear();
        q.push_back(PlannedReply {
            status: "429 Too Many Requests",
            content_type: "application/json",
            retry_after: Some("121".into()),
            body: json!({ "error": { "type": "rate_limit_exceeded", "message": "daily window" } })
                .to_string(),
            ws_in_band: false,
        });
    }
    let (grant_unbounded, _lease_u, mut sb_u) = proxy
        .issue_run_grant(PiProxyRunSpec {
            run_id: "run-over-120".into(),
            conversation_id: "conv-over-120".into(),
            ..PiProxyRunSpec::default()
        })
        .unwrap();
    let resp_u = http
        .post(format!("{}/responses", grant_unbounded.base_url))
        .bearer_auth(&grant_unbounded.token)
        .json(&json!({
            "model": DEFAULT_MODEL_ID,
            "instructions": "sys",
            "input": [{"role": "user", "content": [{"type": "input_text", "text": "hi"}]}],
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp_u.status(), 429);
    assert_eq!(
        gw.requests.load(Ordering::SeqCst),
        1,
        "NET-062 (>120s) must never retry"
    );
    let mut over_resets = 0;
    while let Ok(ev) = sb_u.try_recv() {
        if matches!(ev, PiProxyEvent::AttemptReset { .. }) {
            over_resets += 1;
        }
    }
    assert_eq!(over_resets, 0);
    proxy.shutdown();
}

proptest! {
    #[test]
    fn prop_parse_retry_after_and_first_byte_timeout_bounds(
        whole_secs in 0_u64..100_000,
        millis in 0_u64..1_000,
        raw_timeout_ms in 0_u64..10_000_000,
        garbage in "[a-zA-Z:/-]{1,16}",
    ) {
        prop_assert_eq!(
            parse_retry_after_header(&format!("  {whole_secs}  ")),
            Some(Duration::from_secs(whole_secs))
        );
        let frac = format!("{whole_secs}.{millis:03}");
        let parsed_frac = parse_retry_after_header(&frac).expect("valid fractional seconds");
        prop_assert_eq!(parsed_frac, Duration::from_millis(whole_secs * 1000 + millis));
        prop_assert_eq!(parse_retry_after_header(&format!("-{}", whole_secs.max(1))), None);
        if garbage.trim().parse::<f64>().is_err() {
            prop_assert_eq!(parse_retry_after_header(&garbage), None);
        }

        let bounded = effective_first_byte_timeout(Duration::from_millis(raw_timeout_ms));
        prop_assert!(bounded <= MAX_FIRST_BYTE_TIMEOUT);
    }

    #[test]
    fn prop_ws_pool_key_strict_four_tuple_isolation(
        host_a in "[a-z]{3,10}\\.example\\.com",
        host_b in "[a-z]{3,10}\\.example\\.org",
        key_a in "sk-ws-a-[A-Za-z0-9]{8,20}",
        key_b in "sk-ws-b-[A-Za-z0-9]{8,20}",
        conv_a in "conv-[a-z0-9]{4,12}",
        conv_b in "conv-[a-z0-9]{4,12}",
        hdr_v1 in "[a-z0-9]{3,10}",
        hdr_v2 in "[a-z0-9]{3,10}",
        side_tag in "[a-z0-9]{3,8}",
    ) {
        let origin_a = format!("https://{host_a}");
        let origin_a_noisy = format!("  HTTPS://{}/  ", host_a.to_ascii_uppercase());
        let h_ab = vec![
            ("X-Trace".to_string(), hdr_v1.clone()),
            ("x-group".to_string(), hdr_v2.clone()),
        ];
        let h_ba = vec![
            ("X-GROUP".to_string(), hdr_v2),
            ("  x-trace ".to_string(), format!(" {hdr_v1} ")),
        ];

        let k1 = WsPoolKey::new(&origin_a, &key_a, &h_ab, &conv_a, WsLaneKind::Main);
        let k1_norm = WsPoolKey::new(&origin_a_noisy, &format!(" {key_a}\n"), &h_ba, &format!(" {conv_a} "), WsLaneKind::Main);
        prop_assert_eq!(&k1, &k1_norm, "canonical origin/header normalization must match");
        prop_assert!(!k1.api_key_hash.contains(&key_a), "raw api_key must never appear in WsPoolKey");
        let debug_k1 = format!("{k1:?}");
        prop_assert!(!debug_k1.contains(&key_a), "Debug format must not contain raw api_key");

        // Changing ANY component of the 4-tuple `(origin, credential, conversation_id, lane)` must isolate!
        let diff_origin = WsPoolKey::new(&format!("https://{host_b}"), &key_a, &h_ab, &conv_a, WsLaneKind::Main);
        prop_assert_ne!(&k1, &diff_origin);

        let diff_key = WsPoolKey::new(&origin_a, &key_b, &h_ab, &conv_a, WsLaneKind::Main);
        prop_assert_ne!(&k1, &diff_key);

        if conv_a != conv_b {
            let diff_conv = WsPoolKey::new(&origin_a, &key_a, &h_ab, &conv_b, WsLaneKind::Main);
            prop_assert_ne!(&k1, &diff_conv);
        }

        for other_lane in [
            WsLaneKind::Auxiliary,
            WsLaneKind::Compaction,
            WsLaneKind::Side(side_tag.clone()),
            WsLaneKind::Side(format!("{side_tag}_other")),
        ] {
            let diff_lane = WsPoolKey::new(&origin_a, &key_a, &h_ab, &conv_a, other_lane);
            prop_assert_ne!(&k1, &diff_lane);
        }
    }
}

// ============================================================================
// Class 8 (Qdrant REST v1): Pagination & server-side index completeness
// ============================================================================

#[derive(Default)]
struct MockQdrantState {
    collections: Mutex<BTreeMap<String, BTreeMap<String, Value>>>,
    indexes: Mutex<BTreeMap<String, Vec<(String, String)>>>,
    page_cap: AtomicUsize,
    stall_next_offset: AtomicBool,
}

fn point_matches_clause(payload: &Value, clause: &Value) -> bool {
    if let Some(sub_should) = clause.get("should").and_then(Value::as_array) {
        return sub_should.iter().any(|c| point_matches_clause(payload, c));
    }
    let Some(key) = clause.get("key").and_then(Value::as_str) else {
        return true;
    };
    let field_val = payload.get(key).and_then(Value::as_str).unwrap_or("");
    if let Some(exact) = clause.pointer("/match/value").and_then(Value::as_str) {
        return field_val == exact;
    }
    if let Some(text) = clause.pointer("/match/text").and_then(Value::as_str) {
        return field_val.to_lowercase().contains(&text.to_lowercase());
    }
    true
}

fn point_matches_filter(payload: &Value, filter: Option<&Value>) -> bool {
    let Some(f) = filter else { return true };
    if let Some(must) = f.get("must").and_then(Value::as_array) {
        if !must.iter().all(|c| point_matches_clause(payload, c)) {
            return false;
        }
    }
    if let Some(should) = f.get("should").and_then(Value::as_array) {
        if !should.iter().any(|c| point_matches_clause(payload, c)) {
            return false;
        }
    }
    true
}

async fn spawn_qdrant_peer() -> (std::net::SocketAddr, Arc<MockQdrantState>) {
    let st = Arc::new(MockQdrantState {
        collections: Mutex::new(BTreeMap::new()),
        indexes: Mutex::new(BTreeMap::new()),
        page_cap: AtomicUsize::new(3),
        stall_next_offset: AtomicBool::new(false),
    });

    let app = Router::new()
        .route(
            "/collections/{name}",
            get(|State(s): State<Arc<MockQdrantState>>, AxumPath(name): AxumPath<String>| async move {
                if s.collections.lock().unwrap().contains_key(&name) {
                    (StatusCode::OK, Json(json!({ "status": "ok", "result": {} })))
                } else {
                    (StatusCode::NOT_FOUND, Json(json!({ "status": { "error": "not found" } })))
                }
            })
            .put(|State(s): State<Arc<MockQdrantState>>, AxumPath(name): AxumPath<String>| async move {
                s.collections.lock().unwrap().entry(name).or_default();
                (StatusCode::OK, Json(json!({ "status": "ok", "result": true })))
            }),
        )
        .route(
            "/collections/{name}/index",
            put(
                |State(s): State<Arc<MockQdrantState>>,
                 AxumPath(name): AxumPath<String>,
                 Json(body): Json<Value>| async move {
                    let f = body["field_name"].as_str().unwrap_or("").to_string();
                    let sch = body["field_schema"].as_str().unwrap_or("").to_string();
                    s.indexes.lock().unwrap().entry(name).or_default().push((f, sch));
                    (StatusCode::OK, Json(json!({ "status": "ok", "result": {} })))
                },
            ),
        )
        .route(
            "/collections/{name}/points",
            put(
                |State(s): State<Arc<MockQdrantState>>,
                 AxumPath(name): AxumPath<String>,
                 Json(body): Json<Value>| async move {
                    let mut cols = s.collections.lock().unwrap();
                    let col = cols.entry(name).or_default();
                    if let Some(pts) = body.get("points").and_then(Value::as_array) {
                        for pt in pts {
                            let id = pt["id"].as_str().unwrap_or("").to_string();
                            col.insert(id, pt["payload"].clone());
                        }
                    }
                    (StatusCode::OK, Json(json!({ "status": "ok", "result": {} })))
                },
            ),
        )
        .route(
            "/collections/{name}/points/scroll",
            post(
                |State(s): State<Arc<MockQdrantState>>,
                 AxumPath(name): AxumPath<String>,
                 Json(body): Json<Value>| async move {
                    let cols = s.collections.lock().unwrap();
                    let Some(col) = cols.get(&name) else {
                        return (
                            StatusCode::NOT_FOUND,
                            Json(json!({ "status": { "error": "gone" } })),
                        );
                    };
                    let req_limit = body.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                    let cap = s.page_cap.load(Ordering::SeqCst).max(1).min(req_limit.max(1));
                    let offset = body.get("offset").and_then(Value::as_str).map(str::to_owned);
                    let filter = body.get("filter");

                    let filtered: Vec<(&String, &Value)> = col
                        .iter()
                        .filter(|(_, p)| point_matches_filter(p, filter))
                        .collect();
                    let start = match &offset {
                        None => 0,
                        Some(off) => filtered.iter().position(|(id, _)| *id == off).unwrap_or(filtered.len()),
                    };
                    let slice = &filtered[start..filtered.len().min(start + cap)];
                    let next_offset = if s.stall_next_offset.load(Ordering::SeqCst) && !slice.is_empty() {
                        Some(Value::String(offset.unwrap_or_else(|| slice[0].0.clone())))
                    } else if start + slice.len() < filtered.len() {
                        Some(Value::String(filtered[start + slice.len()].0.clone()))
                    } else {
                        None
                    };
                    let points: Vec<Value> = slice
                        .iter()
                        .map(|(id, p)| json!({ "id": *id, "payload": *p }))
                        .collect();
                    (
                        StatusCode::OK,
                        Json(json!({ "status": "ok", "result": { "points": points, "next_page_offset": next_offset } })),
                    )
                },
            ),
        )
        .with_state(Arc::clone(&st));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, st)
}

#[test]
fn prop_qdrant_pagination_and_index_completeness() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (addr, peer) = rt.block_on(spawn_qdrant_peer());
    let store = QdrantMemoryStore::single(format!("http://{addr}"), None).expect("qdrant store");

    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(128),
        ..ProptestConfig::default()
    });
    let case_counter = AtomicUsize::new(0);

    runner
        .run(
            &(
                1_usize..=5,
                prop::collection::vec(
                    (
                        prop::sample::select(vec!["arch", "ops", "sec"]),
                        "[a-z]{4,10}",
                    ),
                    4..=14,
                ),
            ),
            |(page_cap, specs)| {
                let seq = case_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let palace_id = format!("p8palace{seq}");
                peer.page_cap.store(page_cap, Ordering::SeqCst);
                peer.stall_next_offset.store(false, Ordering::SeqCst);

                rt.block_on(async {
                    let needle = format!("uniqueNeedle{seq}");
                    let mut expected_ids = Vec::with_capacity(specs.len());
                    for (idx, (room, word)) in specs.iter().enumerate() {
                        let id = format!("entry-{seq}-{idx}");
                        let content = if idx == specs.len() - 1 {
                            format!("{word} {needle} tail")
                        } else {
                            format!("{word} note {idx}")
                        };
                        store
                            .save(&MemoryEntry {
                                id: id.clone(),
                                palace_id: palace_id.clone(),
                                room: (*room).to_string(),
                                content,
                                source: MemorySource::ExplicitUser,
                                conversation_id: None,
                                message_id: None,
                                created_at: format!("2026-12-05T00:00:{idx:02}Z"),
                            })
                            .await
                            .expect("save qdrant entry");
                        expected_ids.push(id);
                    }

                    // 1. Server-side payload indexes (`content`, `room`, `created_at`) were registered.
                    let col_name = net::qdrant_collection_name(&palace_id).unwrap();
                    let idx_list = peer
                        .indexes
                        .lock()
                        .unwrap()
                        .get(&col_name)
                        .cloned()
                        .unwrap_or_default();
                    for req_field in ["content", "room", "created_at"] {
                        assert!(idx_list.iter().any(|(f, _)| f == req_field));
                    }

                    // 2. Multi-page `export_entries` returns 100% of stored entries with zero loss/duplication.
                    let exported = store
                        .export_entries(&palace_id)
                        .await
                        .expect("export_entries");
                    let mut got_ids: Vec<String> = exported.iter().map(|e| e.id.clone()).collect();
                    got_ids.sort();
                    expected_ids.sort();
                    assert_eq!(
                        got_ids, expected_ids,
                        "multi-page export truncated or duplicated"
                    );

                    // 3. `search` finds the needle placed on the last entry regardless of `page_cap`.
                    let hits = store
                        .search(&palace_id, &needle, None, 5)
                        .await
                        .expect("search needle");
                    assert!(
                        hits.iter().any(|h| h.entry.content.contains(&needle)),
                        "search missed needle across multi-page Qdrant dataset"
                    );

                    // 4. Stalled `next_page_offset` fails closed instead of looping forever or returning partial data.
                    peer.stall_next_offset.store(true, Ordering::SeqCst);
                    let stall_err = store
                        .export_entries(&palace_id)
                        .await
                        .expect_err("stalled pagination offset must fail closed");
                    assert_eq!(stall_err.code(), "NET-001");
                    peer.stall_next_offset.store(false, Ordering::SeqCst);
                });
                Ok(())
            },
        )
        .expect("prop_qdrant_pagination_and_index_completeness");
}
