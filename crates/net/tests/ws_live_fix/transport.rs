//! 职责：复现 WS-LIVE-FIX-01 握手后断流、陈旧连接与 HTTP SSE 恢复。
//! 边界与依赖：通过真实 TCP/WebSocket 对端驱动生产 HttpModelClient，数据仅驻留测试内存。
//! 核心不变量：零输出才可重发；策略拒绝与已有输出不得重发；续接恢复保留完整输入。

use super::{gateway, http, request, GlobalConfig, HttpModelClient, ModelClient, TERRA};
use futures_util::{SinkExt, StreamExt};
use kernel::{ErrorClass, StreamAttemptError, StreamAttemptOutput};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Notify};
use tokio_tungstenite::tungstenite::{protocol::CloseFrame, Message};

#[derive(Clone)]
enum End {
    Close(u16, String),
    Eof,
    Keep,
}

struct Turn {
    events: Vec<Value>,
    end: End,
}

fn completed(id: &str, text: &str) -> Value {
    json!({"type":"response.completed","response":{"id":id,"status":"completed",
        "output":[{"type":"message","content":[{"type":"output_text","text":text}]}]}})
}

#[derive(Default)]
struct Seen {
    ws: Vec<Value>,
    http: Vec<Value>,
    upgrades: usize,
}

struct Peer {
    client: HttpModelClient,
    seen: Arc<Mutex<Seen>>,
    ended: Arc<Notify>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Peer {
    async fn start(turns: Vec<Turn>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let client = HttpModelClient::for_loopback(listener.local_addr().unwrap()).unwrap();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let ended = Arc::new(Notify::new());
        let captured = seen.clone();
        let closed = ended.clone();
        let turns = Arc::new(Mutex::new(VecDeque::from(turns)));
        let server = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let (socket, _) = accepted.expect("accept");
                        connections.spawn(serve(socket, captured.clone(), turns.clone(), closed.clone()));
                    }
                    result = connections.join_next(), if !connections.is_empty() => {
                        result.expect("connection").expect("peer completed");
                    }
                }
            }
        });
        Self {
            client,
            seen,
            ended,
            server,
        }
    }
}

async fn serve(
    mut tcp: TcpStream,
    seen: Arc<Mutex<Seen>>,
    turns: Arc<Mutex<VecDeque<Turn>>>,
    ended: Arc<Notify>,
) {
    let mut prefix = [0; 16];
    loop {
        let n = tcp.peek(&mut prefix).await.expect("request prefix");
        if n == 0 {
            return;
        }
        if n >= prefix.len() {
            break;
        }
        tokio::task::yield_now().await;
    }
    if !prefix.starts_with(b"GET /v1/response") {
        let req = http::read_http_request(&mut tcp)
            .await
            .expect("HTTP request");
        if req.path == "/v1/models" {
            http::write_response(
                &mut tcp,
                "200 OK",
                "application/json",
                &gateway::directory(&[TERRA]),
            )
            .await;
        } else {
            assert_eq!(
                (req.method.as_str(), req.path.as_str()),
                ("POST", "/v1/responses")
            );
            seen.lock()
                .unwrap()
                .http
                .push(serde_json::from_str(&req.body).unwrap());
            http::write_response(
                &mut tcp,
                "200 OK",
                "text/event-stream",
                &gateway::streamed("resp_http", "", &["OK"], None),
            )
            .await;
        }
        return;
    }
    let mut socket = tokio_tungstenite::accept_async(tcp)
        .await
        .expect("WS upgrade");
    seen.lock().unwrap().upgrades += 1;
    while let Some(Ok(Message::Text(text))) = socket.next().await {
        seen.lock()
            .unwrap()
            .ws
            .push(serde_json::from_str(&text).unwrap());
        let turn = turns.lock().unwrap().pop_front().unwrap_or(Turn {
            events: vec![completed("resp_fresh", "fresh")],
            end: End::Keep,
        });
        for event in turn.events {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .expect("event");
        }
        match turn.end {
            End::Keep => continue,
            End::Close(code, reason) => {
                socket
                    .send(Message::Close(Some(CloseFrame {
                        code: code.into(),
                        reason: reason.into(),
                    })))
                    .await
                    .expect("close frame");
            }
            End::Eof => {
                socket.get_mut().shutdown().await.expect("TCP EOF");
            }
        }
        drop(socket);
        ended.notify_one();
        return;
    }
}

async fn run(
    peer: &Peer,
    history: &[Value],
    cancel: &mut watch::Receiver<bool>,
    notices: &Mutex<Vec<&'static str>>,
    accepted: &AtomicUsize,
    deltas: &Mutex<(String, String)>,
) -> Result<StreamAttemptOutput, StreamAttemptError> {
    let cfg = GlobalConfig::default();
    let observer = |code, _| notices.lock().unwrap().push(code);
    let accept = || {
        accepted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    let mut req = request(&cfg, history, &[]);
    req.on_notice = Some(&observer);
    req.on_accepted = Some(&accept);
    req.prompt_cache_key = Some("ws-live-fix-session");
    tokio::time::timeout(
        Duration::from_secs(5),
        peer.client.stream_turn(req, cancel, &|r, t| {
            let mut output = deltas.lock().unwrap();
            output.0.push_str(r);
            output.1.push_str(t);
        }),
    )
    .await
    .expect("bounded stream")
}

#[tokio::test]
async fn zero_progress_close_falls_back_and_does_not_poison_pool() {
    for end in [
        End::Close(1011, "upstream websocket proxy failed".into()),
        End::Close(1013, "upstream service temporarily unavailable".into()),
        End::Eof,
    ] {
        let peer = Peer::start(vec![Turn {
            events: vec![],
            end,
        }])
        .await;
        let (_tx, mut cancel) = watch::channel(false);
        let history = [json!({"role":"user","content":"Reply with exactly: OK"})];
        let notices = Mutex::new(vec![]);
        let accepted = AtomicUsize::new(0);
        let deltas = Mutex::new((String::new(), String::new()));
        let output = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .expect("zero-progress HTTP recovery");
        assert_eq!(output.content, "OK");
        assert_eq!(deltas.lock().unwrap().1, "OK");
        assert_eq!(*notices.lock().unwrap(), ["NET-015"]);
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
        assert_eq!(peer.client.sessions.pooled_lane_count().await, 0);
        let next = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .unwrap();
        assert_eq!(next.content, "fresh");
        let seen = peer.seen.lock().unwrap();
        assert_eq!((seen.upgrades, seen.http.len()), (2, 1));
        assert_eq!(seen.http[0]["input"], json!(history));
        assert_eq!(seen.http[0]["model"], TERRA);
        assert_eq!(seen.http[0]["reasoning"]["effort"], "high");
        assert_eq!(seen.http[0]["store"], false);
        assert_eq!(seen.http[0]["stream"], true);
        assert_eq!(seen.http[0]["prompt_cache_key"], "ws-live-fix-session");
        assert!(seen.http[0].get("previous_response_id").is_none());
        assert!(seen.ws[1].get("previous_response_id").is_none());
    }
}

#[tokio::test]
async fn stale_reused_socket_recovers_with_full_tool_history() {
    for end in [
        End::Eof,
        End::Close(1000, "".into()),
        End::Close(1001, "idle timeout".into()),
    ] {
        let tool = json!({"type":"function_call","id":"fc_item","call_id":"call_read","name":"read_file","arguments":"{}"});
        let done = json!({"type":"response.completed","response":{"id":"resp_parent","status":"completed","output":[tool]}});
        let peer = Peer::start(vec![Turn {
            events: vec![done],
            end,
        }])
        .await;
        let (_tx, mut cancel) = watch::channel(false);
        let mut history = vec![json!({"role":"user","content":"read"})];
        let notices = Mutex::new(vec![]);
        let accepted = AtomicUsize::new(0);
        let deltas = Mutex::new((String::new(), String::new()));
        let first = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .unwrap();
        peer.ended.notified().await;
        history.extend(first.responses_output);
        history.push(
            json!({"type":"function_call_output","call_id":"call_read","output":"file contents"}),
        );
        let next = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .expect("stale socket recovery");
        assert_eq!(next.content, "OK");
        let seen = peer.seen.lock().unwrap();
        assert_eq!(seen.http[0]["input"], json!(history));
        assert!(seen.http[0].get("previous_response_id").is_none());
        assert_eq!(*notices.lock().unwrap(), ["NET-015"]);
        assert_eq!(seen.upgrades, 1, "stale recovery chooses direct HTTP");
    }
}

#[tokio::test]
async fn policy_close_is_user_fixable_and_preserves_sanitized_reason() {
    let reason =
        "Model X is not available for this group; Authorization: Bearer sk-test-credential";
    let peer = Peer::start(vec![Turn {
        events: vec![],
        end: End::Close(1008, reason.into()),
    }])
    .await;
    let (_tx, mut cancel) = watch::channel(false);
    let history = [json!({"role":"user","content":"hello"})];
    let notices = Mutex::new(vec![]);
    let accepted = AtomicUsize::new(0);
    let deltas = Mutex::new((String::new(), String::new()));
    let failure = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
        .await
        .expect_err("policy refusal");
    assert_eq!(failure.error.class(), ErrorClass::UserFixable);
    assert_eq!(
        failure.upstream_response_class,
        Some(ErrorClass::UserFixable)
    );
    assert!(failure
        .error
        .detail()
        .contains("Model X is not available for this group"));
    assert!(failure.error.detail().contains("1008"));
    assert!(!failure.error.detail().contains("sk-test-credential"));
    assert!(!failure.retryable);
    assert!(notices.lock().unwrap().is_empty());
    assert!(peer.seen.lock().unwrap().http.is_empty());
    assert_eq!(peer.client.sessions.pooled_lane_count().await, 0);
    assert_eq!(
        run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .unwrap()
            .content,
        "fresh"
    );
}

#[tokio::test]
async fn semantic_output_never_replays_after_close_and_keeps_partial_content() {
    for event in [
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"partial"}),
        json!({"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":0,"delta":"thinking"}),
        json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_1","delta":"{"}),
    ] {
        let peer = Peer::start(vec![Turn {
            events: vec![event.clone()],
            end: End::Close(1011, "upstream websocket proxy failed".into()),
        }])
        .await;
        let (_tx, mut cancel) = watch::channel(false);
        let history = [json!({"role":"user","content":"hello"})];
        let notices = Mutex::new(vec![]);
        let accepted = AtomicUsize::new(0);
        let deltas = Mutex::new((String::new(), String::new()));
        let failure = run(&peer, &history, &mut cancel, &notices, &accepted, &deltas)
            .await
            .expect_err("interrupted");
        assert_eq!(failure.error.code(), "NET-001");
        assert!(failure.error.detail().contains("1011"));
        assert!(failure.error.detail().contains("progress_events=1"));
        assert_eq!(failure.partial_content, deltas.lock().unwrap().1);
        assert_eq!(failure.partial_reasoning, deltas.lock().unwrap().0);
        assert!(!failure.retryable);
        assert!(notices.lock().unwrap().is_empty());
        assert!(peer.seen.lock().unwrap().http.is_empty());
        assert_eq!(peer.client.sessions.pooled_lane_count().await, 0);
    }
}

#[tokio::test]
async fn accepted_without_output_falls_back_with_one_acceptance_receipt() {
    let peer = Peer::start(vec![Turn { events: vec![json!({"type":"response.created"}), json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":""})], end: End::Close(1013, "busy".into()) }]).await;
    let (_tx, mut cancel) = watch::channel(false);
    let notices = Mutex::new(vec![]);
    let accepted = AtomicUsize::new(0);
    let deltas = Mutex::new((String::new(), String::new()));
    let output = run(
        &peer,
        &[json!({"role":"user","content":"hello"})],
        &mut cancel,
        &notices,
        &accepted,
        &deltas,
    )
    .await
    .expect("accepted but empty response recovers");
    assert_eq!(output.content, "OK");
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn explicitly_disabled_websocket_marks_only_this_lane_http_only() {
    let peer = Peer::start(vec![Turn {
        events: vec![],
        end: End::Close(1008, "websocket mode is disabled for this account".into()),
    }])
    .await;
    let (_tx, mut cancel) = watch::channel(false);
    let notices = Mutex::new(vec![]);
    let accepted = AtomicUsize::new(0);
    let deltas = Mutex::new((String::new(), String::new()));
    for _ in 0..2 {
        assert_eq!(
            run(
                &peer,
                &[json!({"role":"user","content":"hello"})],
                &mut cancel,
                &notices,
                &accepted,
                &deltas
            )
            .await
            .unwrap()
            .content,
            "OK"
        );
    }
    {
        let seen = peer.seen.lock().unwrap();
        assert_eq!((seen.upgrades, seen.http.len()), (1, 2));
    }
    let other_lane = peer.client.with_ws_scope(
        "another-conversation".into(),
        crate::responses::WsLaneKind::Main,
    );
    let cfg = GlobalConfig::default();
    let history = [json!({"role":"user","content":"hello"})];
    let fresh = tokio::time::timeout(
        Duration::from_secs(5),
        other_lane.stream_turn(request(&cfg, &history, &[]), &mut cancel, &|_, _| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fresh.content, "fresh");
    let seen = peer.seen.lock().unwrap();
    assert_eq!((seen.upgrades, seen.http.len()), (2, 2));
    assert_eq!(*notices.lock().unwrap(), ["NET-015"]);
}

#[tokio::test]
async fn cancellation_at_acceptance_or_fallback_notice_never_posts_http() {
    for cancel_on_accept in [true, false] {
        let peer = Peer::start(vec![Turn {
            events: if cancel_on_accept {
                vec![json!({"type":"response.created"})]
            } else {
                vec![]
            },
            end: End::Close(1013, "upstream service temporarily unavailable".into()),
        }])
        .await;
        let (tx, mut cancel) = watch::channel(false);
        let cfg = GlobalConfig::default();
        let notices = Mutex::new(vec![]);
        let observer = |code, _| {
            notices.lock().unwrap().push(code);
            tx.send(true).unwrap();
        };
        let accept = || {
            if cancel_on_accept {
                tx.send(true).unwrap();
            }
            Ok(())
        };
        let history = [json!({"role":"user","content":"hello"})];
        let mut req = request(&cfg, &history, &[]);
        req.on_notice = Some(&observer);
        req.on_accepted = Some(&accept);
        let out = tokio::time::timeout(
            Duration::from_secs(5),
            peer.client.stream_turn(req, &mut cancel, &|_, _| {
                panic!("cancelled request emitted output")
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(out.cancelled);
        assert!(out.content.is_empty() && out.reasoning.is_empty() && out.tool_calls.is_empty());
        assert_eq!(
            notices.lock().unwrap().len(),
            usize::from(!cancel_on_accept)
        );
        assert!(peer.seen.lock().unwrap().http.is_empty());
        assert_eq!(peer.client.sessions.pooled_lane_count().await, 0);
    }
}

#[tokio::test]
async fn http_fallback_spends_remaining_first_byte_budget() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = HttpModelClient::for_loopback(listener.local_addr().unwrap()).unwrap();
    client.first_byte_timeout = Duration::from_millis(800);
    let server = tokio::spawn(async move {
        http::serve_initial_directory(&listener).await;
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        socket.next().await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        socket
            .send(Message::Close(Some(CloseFrame {
                code: 1011.into(),
                reason: "upstream failure".into(),
            })))
            .await
            .unwrap();
        drop(socket);
        let (mut tcp, _) = listener.accept().await.unwrap();
        let req = http::read_http_request(&mut tcp).await.unwrap();
        assert_eq!(req.method, "POST");
        tokio::time::sleep(Duration::from_millis(600)).await;
        http::write_response(
            &mut tcp,
            "200 OK",
            "text/event-stream",
            &gateway::streamed("resp_late", "", &["late"], None),
        )
        .await;
    });
    let cfg = GlobalConfig::default();
    let (_tx, mut cancel) = watch::channel(false);
    let history = [json!({"role":"user","content":"hello"})];
    let notices = Mutex::new(vec![]);
    let observer = |code, _| notices.lock().unwrap().push(code);
    let mut req = request(&cfg, &history, &[]);
    req.on_notice = Some(&observer);
    let error = tokio::time::timeout(
        Duration::from_secs(5),
        client.stream_turn(req, &mut cancel, &|_, _| panic!("deadline expired")),
    )
    .await
    .unwrap()
    .expect_err("original deadline survives fallback");
    assert!(error.error.detail().contains("timeout"));
    assert_eq!(*notices.lock().unwrap(), ["NET-015"]);
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}
