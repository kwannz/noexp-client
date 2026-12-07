//! 职责：验证 `PiGatewayProxy` 上游 WebSocket 连接池按 `(origin, api_key_hash, conversation_id, lane)` 严格隔离与跨轮次复用。
//! 边界与依赖：归属 `crates/net/tests/`，驱动真实 TCP/WebSocket 协议对端与 `PiGatewayProxy`，零源码读取或生产替身。
//! 核心不变量/约束：同会话 `Main` 跨独立 `PiProxyRunLease` 复用单条 WS 连接并续接 `previous_response_id`；旁路/压缩/异会话/异密钥零串线且超期自动驱逐。

#![cfg(feature = "test-gateway")]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use kernel::pi::{GatewayCredentials, PiProxyTokenGrant};
use kernel::{AppResult, CredentialProvider, GatewayTransport, Secret};
use net::pi_gateway_proxy::WsLaneKind;
use net::{HttpModelClient, PiGatewayProxy, PiProxyRunSpec};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsReq, Response as WsResp,
};
use tokio_tungstenite::tungstenite::Message;

#[path = "../../../tests/support/responses.rs"]
mod responses;

struct DynamicCreds {
    state: Mutex<GatewayCredentials>,
}

impl DynamicCreds {
    fn new(base_url: String, api_key: &str) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(GatewayCredentials {
                base_url,
                api_key: Secret::new(api_key),
                transport: GatewayTransport::Websocket,
                extra_headers: Vec::new(),
            }),
        })
    }

    fn set_api_key(&self, api_key: &str) {
        self.state.lock().expect("creds lock").api_key = Secret::new(api_key);
    }
}

#[async_trait]
impl CredentialProvider for DynamicCreds {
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
        Ok(false)
    }
}

struct WsGatewayState {
    ws_upgrades: AtomicUsize,
    frames: Mutex<Vec<(usize, String, Value)>>,
    replies: Mutex<VecDeque<String>>,
}

impl WsGatewayState {
    fn push_replies(&self, items: impl IntoIterator<Item = String>) {
        self.replies.lock().expect("replies").extend(items);
    }
}

async fn spawn_ws_gateway() -> (std::net::SocketAddr, Arc<WsGatewayState>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind ws gw");
    let addr = listener.local_addr().expect("local addr");
    let state = Arc::new(WsGatewayState {
        ws_upgrades: AtomicUsize::new(0),
        frames: Mutex::new(Vec::new()),
        replies: Mutex::new(VecDeque::new()),
    });
    let st_loop = Arc::clone(&state);
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            tokio::spawn(handle_ws_conn(sock, Arc::clone(&st_loop)));
        }
    });
    (addr, state)
}

async fn handle_ws_conn(mut sock: TcpStream, st: Arc<WsGatewayState>) {
    let mut peek_buf = [0_u8; 256];
    let n = sock.peek(&mut peek_buf).await.unwrap_or(0);
    let head_preview = String::from_utf8_lossy(&peek_buf[..n]);
    if head_preview.starts_with("GET /v1/models ") {
        let mut req_buf = Vec::new();
        while !req_buf.ends_with(b"\r\n\r\n") {
            let Ok(b) = sock.read_u8().await else { return };
            req_buf.push(b);
        }
        let dir = responses::directory(&[kernel::DEFAULT_MODEL_ID]);
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{dir}",
            dir.len()
        );
        let _ = sock.write_all(reply.as_bytes()).await;
        return;
    }
    let conn_id = st.ws_upgrades.fetch_add(1, Ordering::SeqCst) + 1;
    let auth_holder = Arc::new(Mutex::new(String::new()));
    let auth_cb = Arc::clone(&auth_holder);
    let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(
        sock,
        move |req: &WsReq, resp: WsResp| -> Result<WsResp, ErrorResponse> {
            let auth = req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            *auth_cb.lock().expect("auth lock") = auth;
            Ok(resp)
        },
    )
    .await
    else {
        return;
    };
    let auth = auth_holder.lock().expect("auth lock").clone();
    while let Some(Ok(Message::Text(frame))) = ws.next().await {
        let body: Value = serde_json::from_str(&frame).unwrap_or(Value::Null);
        st.frames
            .lock()
            .expect("frames")
            .push((conn_id, auth.clone(), body));
        let sse = st
            .replies
            .lock()
            .expect("replies")
            .pop_front()
            .unwrap_or_else(|| responses::streamed(&format!("resp_c{conn_id}"), "", &["ok"], None));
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

async fn send_turn(http: &reqwest::Client, grant: &PiProxyTokenGrant, input: Vec<Value>) -> Value {
    http.post(format!("{}/responses", grant.base_url))
        .bearer_auth(&grant.token)
        .json(&json!({
            "model": kernel::DEFAULT_MODEL_ID,
            "instructions": "system-prompt",
            "input": input,
            "stream": false
        }))
        .send()
        .await
        .expect("proxy HTTP send")
        .json()
        .await
        .expect("proxy JSON parse")
}

#[tokio::test]
async fn ws_pool_reuses_across_separate_turn_leases_and_isolates_lanes_conversations_and_keys() {
    let (gw_addr, gw) = spawn_ws_gateway().await;
    let creds = DynamicCreds::new(format!("http://{gw_addr}/v1"), "sk-key-alpha");
    let client = HttpModelClient::for_loopback(gw_addr).expect("loopback client");
    let proxy = PiGatewayProxy::bind(client, Arc::clone(&creds) as Arc<dyn CredentialProvider>)
        .await
        .expect("bind proxy");
    let http = reqwest::Client::builder().no_proxy().build().expect("http");

    gw.push_replies([
        responses::streamed("resp_main_1", "", &["a1"], None),
        responses::streamed("resp_compact_1", "", &["summary"], None),
        responses::streamed("resp_sub_1", "", &["sub-out"], None),
        responses::streamed("resp_main_2", "", &["a2"], None),
        responses::streamed("resp_convb_1", "", &["b1"], None),
        responses::streamed("resp_key2_1", "", &["k2"], None),
    ]);

    let u1 = json!({"role": "user", "content": [{"type": "input_text", "text": "hello 1"}]});
    let a1 = json!({"type": "message", "id": "msg_assistant", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": "a1", "annotations": []}]});
    let u2 = json!({"role": "user", "content": [{"type": "input_text", "text": "hello 2"}]});

    // 1. User Turn 1 on conv-A Main lane; drop lease completely after turn finishes!
    {
        let (grant, _lease, _sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-1".into(),
                conversation_id: "conv-A".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("grant 1");
        let r1 = send_turn(&http, &grant, vec![u1.clone()]).await;
        assert_eq!(r1["status"], "completed");
    }
    assert_eq!(gw.ws_upgrades.load(Ordering::SeqCst), 1);
    assert_eq!(proxy.pooled_ws_lane_count().await, 1);

    // 2. Interleaved Compaction + Sub-run on conv-A MUST use separate WS connections and evict on drop!
    {
        let (c_grant, _c_lease, _sb) = proxy
            .issue_scoped_run_grant(
                PiProxyRunSpec {
                    run_id: "run-compact".into(),
                    conversation_id: "conv-A".into(),
                    ..PiProxyRunSpec::default()
                },
                WsLaneKind::Compaction,
            )
            .expect("compact grant");
        let rc = send_turn(&http, &c_grant, vec![u1.clone()]).await;
        assert_eq!(rc["status"], "completed");
    }
    {
        let (s_grant, _s_lease, _sb) = proxy
            .issue_scoped_run_grant(
                PiProxyRunSpec {
                    run_id: "run-sub-1".into(),
                    conversation_id: "conv-A".into(),
                    ..PiProxyRunSpec::default()
                },
                WsLaneKind::Side("sub:run-sub-1".into()),
            )
            .expect("sub grant");
        let rs = send_turn(&http, &s_grant, vec![u1.clone()]).await;
        assert_eq!(rs["status"], "completed");
    }
    assert_eq!(gw.ws_upgrades.load(Ordering::SeqCst), 3);

    // 3. User Turn 2 on conv-A Main lane with a brand-new lease MUST reuse connection #1 AND chain `resp_main_1`!
    {
        let (grant2, _lease2, _sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-2".into(),
                conversation_id: "conv-A".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("grant 2");
        let r2 = send_turn(&http, &grant2, vec![u1.clone(), a1, u2]).await;
        assert_eq!(r2["status"], "completed");
    }
    assert_eq!(
        gw.ws_upgrades.load(Ordering::SeqCst),
        3,
        "Turn 2 on conv-A Main must reuse pooled connection #1 with zero new WS upgrade"
    );

    // 4. Different conversation (`conv-B`) and rotated API key (`sk-key-beta`) MUST open distinct WS connections.
    {
        let (gb, _lb, _sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-b".into(),
                conversation_id: "conv-B".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("grant B");
        assert_eq!(
            send_turn(&http, &gb, vec![u1.clone()]).await["status"],
            "completed"
        );
    }
    assert_eq!(gw.ws_upgrades.load(Ordering::SeqCst), 4);

    creds.set_api_key("sk-key-beta");
    {
        let (gk, _lk, _sb) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-k2".into(),
                conversation_id: "conv-A".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("grant key 2");
        assert_eq!(send_turn(&http, &gk, vec![u1]).await["status"], "completed");
    }
    assert_eq!(gw.ws_upgrades.load(Ordering::SeqCst), 5);

    let frames = gw.frames.lock().expect("frames").clone();
    assert_eq!(frames.len(), 6);
    assert_eq!(frames[0].0, 1);
    assert_eq!(frames[1].0, 2);
    assert_eq!(frames[2].0, 3);
    assert_eq!(frames[3].0, 1, "conv-A Main turn 2 reused conn #1");
    assert_eq!(frames[3].2["previous_response_id"], "resp_main_1");
    assert!(frames[4].2.get("previous_response_id").is_none());
    assert!(frames[5].2.get("previous_response_id").is_none());
    assert_eq!(frames[5].1, "Bearer sk-key-beta");

    // 5. Explicit conversation eviction & idle TTL cleanup clear pooled lanes.
    proxy.evict_conversation_ws("conv-B").await;
    proxy.set_ws_idle_ttl(Duration::from_millis(20)).await;
    tokio::time::sleep(Duration::from_millis(35)).await;
    assert_eq!(proxy.pooled_ws_lane_count().await, 0);

    // 6. Unix domain socket bridge (#132 #1b): 0600 permissions, Host+Bearer enforcement, and shutdown cleanup.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixStream;

        let uds_path = proxy
            .unix_socket_path()
            .expect("unix socket path")
            .to_path_buf();
        let mode = std::fs::metadata(&uds_path)
            .expect("uds meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "proxy UDS must be strictly 0600");

        let (g_uds, _l_uds, _sb_uds) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-uds".into(),
                conversation_id: "conv-uds".into(),
                ..PiProxyRunSpec::default()
            })
            .expect("uds grant");

        let body = serde_json::json!({
            "model": kernel::DEFAULT_MODEL_ID,
            "input": [{"role": "user", "content": "over uds"}],
            "stream": false
        })
        .to_string();
        let raw_http = format!(
            "POST /v1/responses HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            proxy.port(),
            g_uds.token,
            body.len(),
            body
        );
        let mut stream = UnixStream::connect(&uds_path).await.expect("connect uds");
        stream
            .write_all(raw_http.as_bytes())
            .await
            .expect("write uds");
        let mut resp_bytes = Vec::new();
        stream.read_to_end(&mut resp_bytes).await.expect("read uds");
        let resp_str = String::from_utf8_lossy(&resp_bytes);
        assert!(resp_str.starts_with("HTTP/1.1 200 OK"), "{resp_str}");
        assert!(resp_str.contains("\"status\":\"completed\""), "{resp_str}");

        proxy.shutdown();
        assert!(
            !uds_path.exists(),
            "proxy UDS socket must be removed on shutdown"
        );
    }
}
