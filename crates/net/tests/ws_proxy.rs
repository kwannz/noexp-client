//! 职责：`NET-PROXY-02`/`NET-PROXY-03` 真实套接字代理集成测试（HTTP 与 Responses WebSocket 代理一致性、凭据透传及环回/私网直连旁路）。
//! 边界与依赖：归属 `crates/net/tests/`，独立测试二进制（隔离进程级 `HTTP_PROXY`/`HTTPS_PROXY` 环境变量），驱动真实本地 TCP 代理与服务端。
//! 核心不变量/约束：环回目标（模型网关 HTTP/WS 与本地 Qdrant）零经由代理；公网目标经由代理携带 `Proxy-Authorization` Basic 头且 WebSocket `CONNECT` 隧道一致生效。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(feature = "test-gateway")]
use std::time::Duration;

#[cfg(not(feature = "test-gateway"))]
use kernel::{GlobalConfig, MemoryStore, ModelClient};
#[cfg(feature = "test-gateway")]
use kernel::{GlobalConfig, MemoryStore, ModelClient, ModelStreamRequest, ReasoningEffort};
use net::{HttpModelClient, QdrantMemoryStore};
#[cfg(feature = "test-gateway")]
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
#[cfg(feature = "test-gateway")]
use tokio::sync::watch;

#[cfg(feature = "test-gateway")]
#[path = "../../../tests/support/responses.rs"]
mod responses;

async fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.expect("HTTP head byte"));
    }
    String::from_utf8(head).expect("ASCII HTTP head")
}

fn header<'a>(head: &'a str, name: &str) -> &'a str {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.trim())
}

fn behind_loopback(authority: &str) -> (&'static str, u16) {
    let port = authority.rsplit_once(':').expect("authority port").1;
    ("127.0.0.1", port.parse().expect("numeric port"))
}

/// Real local HTTP/CONNECT proxy recording every request line and `Proxy-Authorization` header.
/// Plain HTTP forward targets are routed to loopback on the target's port; `CONNECT` tunnels to
/// port 443 answer `407 Proxy Authentication Required` so no external connection is ever opened.
async fn run_local_proxy(listener: TcpListener, seen: Arc<Mutex<Vec<String>>>) {
    loop {
        let Ok((mut client, _)) = listener.accept().await else {
            break;
        };
        let seen = Arc::clone(&seen);
        tokio::spawn(async move {
            let head = read_head(&mut client).await;
            let line = head.lines().next().expect("request line").to_owned();
            let mut parts = line.split_whitespace();
            let method = parts.next().expect("HTTP method");
            let target = parts.next().expect("HTTP target");
            seen.lock().expect("record proxy hit").push(format!(
                "{method} {target} {}",
                header(&head, "proxy-authorization")
            ));
            if method == "CONNECT" {
                let (_, port) = behind_loopback(target);
                if port == 443 {
                    let _ = client
                        .write_all(
                            b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    return;
                }
                let mut upstream = TcpStream::connect(("127.0.0.1", port))
                    .await
                    .expect("CONNECT loopback target");
                client
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await
                    .expect("CONNECT 200");
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                return;
            }
            let authority = target
                .strip_prefix("http://")
                .and_then(|rest| rest.split('/').next())
                .expect("absolute-form HTTP proxy target");
            let mut upstream = TcpStream::connect(behind_loopback(authority))
                .await
                .expect("forward target");
            upstream
                .write_all(head.as_bytes())
                .await
                .expect("forward head");
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        });
    }
}

async fn run_local_qdrant_404(listener: TcpListener, reached: Arc<AtomicUsize>) {
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            break;
        };
        reached.fetch_add(1, Ordering::SeqCst);
        let head = read_head(&mut stream).await;
        let length: usize = header(&head, "content-length").parse().unwrap_or(0);
        let mut body = vec![0_u8; length];
        stream.read_exact(&mut body).await.expect("Qdrant body");
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .expect("Qdrant 404 reply");
    }
}

async fn list_qdrant(origin: String) {
    let store = QdrantMemoryStore::single(origin, None).expect("Qdrant client");
    let palace = uuid::Uuid::new_v4().to_string();
    let entries = store
        .list(&palace, None, None, 10)
        .await
        .expect("list empty palace");
    assert!(entries.is_empty());
}

#[cfg(feature = "test-gateway")]
async fn run_loopback_ws_gateway(listener: TcpListener) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (mut directory, _) = listener.accept().await.expect("directory connection");
    let head = read_head(&mut directory).await;
    assert!(
        head.starts_with("GET ") && head.contains("/v1/models "),
        "{head}"
    );
    let body = responses::directory(&[kernel::DEFAULT_MODEL_ID]);
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    directory
        .write_all(reply.as_bytes())
        .await
        .expect("directory reply");
    drop(directory);

    let (tcp, _) = listener.accept().await.expect("WebSocket connection");
    let mut socket = tokio_tungstenite::accept_async(tcp)
        .await
        .expect("WS upgrade");
    let create = socket.next().await.expect("WS frame").expect("WS text");
    assert!(create
        .into_text()
        .expect("UTF-8 frame")
        .contains("response.create"));
    let done = json!({
        "type": "response.completed",
        "response": {
            "id": "resp_proxy_direct",
            "status": "completed",
            "output": [{
                "type": "message",
                "content": [{ "type": "output_text", "text": "direct-ws-ok" }]
            }]
        }
    });
    socket
        .send(Message::Text(done.to_string().into()))
        .await
        .expect("send completed");
    while let Some(Ok(_)) = socket.next().await {}
}

#[tokio::test]
async fn local_destinations_bypass_proxy_while_public_http_and_ws_use_proxy_with_credentials() {
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
    let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(run_local_proxy(proxy_listener, Arc::clone(&seen)));

    for name in [
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
        "http_proxy",
        "https_proxy",
    ] {
        std::env::remove_var(name);
    }
    let proxy_url = format!("http://noexp:tunnel%20pass@127.0.0.1:{proxy_port}");
    std::env::set_var("HTTP_PROXY", &proxy_url);
    std::env::set_var("HTTPS_PROXY", &proxy_url);

    #[cfg(feature = "test-gateway")]
    {
        std::env::set_var("NOEXP_TEST_MODE", "1");
        let gw_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind gw");
        let gw_addr = gw_listener.local_addr().expect("gw addr");
        let gw_task = tokio::spawn(run_loopback_ws_gateway(gw_listener));
        let client = HttpModelClient::for_loopback(gw_addr).expect("loopback client");
        let config = GlobalConfig::default();
        assert_eq!(
            config.gateway_transport,
            kernel::GatewayTransport::Websocket
        );
        let input = [json!({"role": "user", "content": "hello"})];
        let (_keep, mut cancel) = watch::channel(false);
        let output = client
            .stream_turn(
                ModelStreamRequest {
                    directory_wait: Duration::ZERO,
                    on_accepted: None,
                    on_notice: None,
                    config: &config,
                    model: kernel::DEFAULT_MODEL_ID,
                    instructions: "",
                    reasoning_effort: ReasoningEffort::High,
                    input: input.as_slice().into(),
                    tools: &[],
                    prompt_cache_key: None,
                },
                &mut cancel,
                &|_, _| {},
            )
            .await
            .expect("loopback WS turn");
        assert_eq!(output.content, "direct-ws-ok");
        drop(client);
        tokio::time::timeout(Duration::from_secs(5), gw_task)
            .await
            .expect("gw task timeout")
            .expect("gw task join");
        assert!(
            seen.lock().expect("seen").is_empty(),
            "loopback model directory and WebSocket must bypass HTTP_PROXY/HTTPS_PROXY"
        );
    }

    // Loopback Qdrant bypasses the proxy while preserving CE-12 PinnedResolver.
    let qdrant_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind Qdrant");
    let qdrant_port = qdrant_listener.local_addr().expect("Qdrant addr").port();
    let reached = Arc::new(AtomicUsize::new(0));
    tokio::spawn(run_local_qdrant_404(qdrant_listener, Arc::clone(&reached)));

    list_qdrant(format!("http://127.0.0.1:{qdrant_port}")).await;
    assert_eq!(reached.load(Ordering::SeqCst), 1);
    assert!(
        seen.lock().expect("seen").is_empty(),
        "loopback Qdrant must bypass HTTP_PROXY"
    );

    // Public routable IP (RFC 5737 TEST-NET-2, non-private, passes CE-12 SSRF check) goes through
    // the configured HTTP proxy with decoded Basic credentials.
    let expected_auth = "Basic bm9leHA6dHVubmVsIHBhc3M=";
    list_qdrant(format!("http://198.51.100.1:{qdrant_port}")).await;
    assert_eq!(reached.load(Ordering::SeqCst), 2);
    {
        let through = seen.lock().expect("seen").clone();
        assert_eq!(through.len(), 1, "{through:?}");
        assert!(
            through[0].starts_with(&format!(
                "POST http://198.51.100.1:{qdrant_port}/collections/"
            )) && through[0].ends_with(&format!("/points/scroll {expected_auth}")),
            "unexpected proxy request record: {through:?}"
        );
    }

    // Production HTTPS gateway client also routes through HTTPS_PROXY via CONNECT with Basic auth
    // (stopped cleanly at local proxy 407 with zero external network traffic).
    let prod_client = HttpModelClient::production().expect("production client");
    let mut prod_cfg = GlobalConfig::default();
    prod_cfg.api_key = "sk-proxy-tunnel-check".to_owned();
    let _ = prod_client.sync_gateway_models(&prod_cfg).await;
    {
        let through = seen.lock().expect("seen").clone();
        assert!(
            through
                .iter()
                .any(|entry| entry.starts_with("CONNECT ") && entry.ends_with(expected_auth)),
            "expected HTTPS CONNECT tunnel with Basic auth in {through:?}"
        );
    }
}
