//! 职责：验证 Responses 的真实 HTTP SSE、WebSocket 请求与流式输出契约。
//! 边界与依赖：仅在测试中运行，复用环回协议对端与生产 HttpModelClient。
//! 核心不变量：请求、续接、错误与取消均经过真实套接字，禁止替换被测传输实现。

#[path = "tests/availability.rs"]
mod availability;
#[path = "tests/cache_key.rs"]
mod cache_key;
#[path = "tests/continuation.rs"]
mod continuation;
#[path = "../../tests/http/mod.rs"]
mod http;
#[path = "tests/overflow.rs"]
mod overflow;
#[path = "tests/refusals.rs"]
mod refusals;
#[path = "tests/transport.rs"]
mod transport;
#[path = "../../tests/ws_live_fix/transport.rs"]
mod ws_live_fix;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::HttpModelClient;
use http::{gateway, spawn_mock_http_server, write_response};
use kernel::{GlobalConfig, ModelClient, ModelStreamRequest, ReasoningEffort};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

const TERRA: &str = "gpt-6.1-terra";

fn request<'a>(
    config: &'a GlobalConfig,
    messages: &'a [Value],
    tools: &'a [Value],
) -> ModelStreamRequest<'a> {
    ModelStreamRequest {
        directory_wait: Duration::ZERO,
        on_accepted: None,
        on_notice: None,
        config,
        model: TERRA,
        instructions: "",
        reasoning_effort: ReasoningEffort::High,
        input: messages.into(),
        tools,
        prompt_cache_key: None,
    }
}

#[tokio::test]
async fn responses_encodes_messages_image_and_tools_and_emits_each_delta_once() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::clone(&received);
    let (port, shutdown) = spawn_mock_http_server(true, move |req, mut socket| {
        let store = Arc::clone(&store);
        async move {
            if req.method != "POST" || req.path != "/v1/responses" {
                write_response(&mut socket,"404 Not Found","application/json",r#"{"error":{"message":"unexpected model endpoint"}}"#).await;
                return;
            }
            let body: Value = serde_json::from_str(&req.body).expect("request JSON");
            store.lock().expect("capture").push(body);
            let text_item = json!({"id":"msg_1","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"你好","annotations":[]}]});
            let tool = json!({"id":"fc_7","type":"function_call","call_id":"call_9","name":"read_file","arguments":"{\"path\":\"note.txt\"}","status":"completed"});
            let reasoning = json!({"id":"rs_2","type":"reasoning","summary":[{"type":"summary_text","text":"摘要"}],"encrypted_content":"opaque-local-item"});
            let events = [
                json!({"type":"response.created","response":{"id":"resp_1","status":"in_progress"}}),
                json!({"type":"response.reasoning_summary_text.delta","item_id":"rs_2","output_index":0,"summary_index":0,"delta":"摘要"}),
                json!({"type":"response.output_text.delta","item_id":"msg_1","output_index":1,"content_index":0,"delta":"你"}),
                json!({"type":"response.output_text.done","item_id":"msg_1","output_index":1,"content_index":0,"text":"你好"}),
                json!({"type":"response.output_item.added","output_index":2,"item":{"type":"function_call","id":"fc_7","call_id":"call_9","name":"read_file","arguments":""}}),
                json!({"type":"response.function_call_arguments.delta","item_id":"fc_7","output_index":2,"delta":"{\"path\":"}),
                json!({"type":"response.function_call_arguments.done","item_id":"fc_7","output_index":2,"arguments":"{\"path\":\"note.txt\"}"}),
                json!({"type":"response.output_item.done","output_index":2,"item":tool}),
                json!({"type":"response.completed","response":{"id":"resp_1","status":"completed","output":[reasoning,text_item,tool],"usage":{"input_tokens":11,"output_tokens":4,"total_tokens":15,"input_tokens_details":{"cached_tokens":6},"output_tokens_details":{"reasoning_tokens":2}}}}),
            ];
            let wire: String = events.iter().map(|event| format!("event: {}\r\ndata: {event}\r\n\r\n",event["type"].as_str().expect("event type"))).collect();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",wire.len());
            socket.write_all(head.as_bytes()).await.expect("HTTP response");
            for bytes in wire.as_bytes().chunks(7) { socket.write_all(bytes).await.expect("write frame bytes"); }
        }
    }).await;
    let cfg = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let input = [
        json!({"role":"user","content":[{"type":"input_text","text":"Read it"},{"type":"input_image","image_url":"data:image/png;base64,iVBORw0KGgo="}]}),
    ];
    let specs = [
        json!({"type":"function","name":"read_file","description":"Read a file","parameters":{"type":"object","properties":{"path":{"type":"string"}}},"strict":false}),
    ];
    let deltas = Mutex::new((String::new(), String::new()));
    let (_tx, mut rx) = watch::channel(false);
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into())
        .expect("explicit loopback gateway");
    let result = client
        .stream_turn(
            ModelStreamRequest {
                instructions: "work with files",
                ..request(&cfg, &input, &specs)
            },
            &mut rx,
            &|r, t| {
                let mut deltas = deltas.lock().expect("collect deltas");
                deltas.0.push_str(r);
                deltas.1.push_str(t);
            },
        )
        .await
        .expect("Responses stream");
    assert_eq!(
        (result.reasoning.as_str(), result.content.as_str()),
        ("摘要", "你好")
    );
    assert_eq!(
        deltas.into_inner().expect("deltas"),
        ("摘要".into(), "你好".into())
    );
    assert_eq!(result.tool_calls.len(), 1);
    assert_eq!(
        (
            result.tool_calls[0].id.as_str(),
            result.tool_calls[0].name.as_str(),
            result.tool_calls[0].arguments.as_str()
        ),
        ("call_9", "read_file", r#"{"path":"note.txt"}"#)
    );
    assert_eq!(
        (
            result.reported_usage.prompt_tokens,
            result.reported_usage.completion_tokens,
            result.reported_usage.total_tokens,
            result.reported_usage.cached_tokens,
            result.reported_usage.reasoning_tokens
        ),
        (Some(11), Some(4), Some(15), Some(6), Some(2)),
        "cached and reasoning tokens come from the usage details (CTX-ACCT-01)"
    );
    let captured = received.lock().expect("real upstream request");
    assert_eq!(captured.len(), 1);
    let body = &captured[0];
    assert_eq!(body["model"], TERRA);
    assert_eq!(body["stream"], true);
    assert_eq!(body["store"], false);
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(body["reasoning"]["effort"], "high");
    assert_eq!(body["instructions"], "work with files");
    assert_eq!(body["tools"][0]["name"], "read_file");
    assert_eq!(
        body["input"][0]["content"][1]["image_url"],
        "data:image/png;base64,iVBORw0KGgo="
    );
    shutdown.send(()).expect("stop TCP gateway");
}

#[tokio::test]
async fn websocket_reuses_one_upgrade_and_recovers_missing_previous_id_with_complete_tool_context()
{
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let address = listener.local_addr().expect("address");
    let client = HttpModelClient::for_loopback(address).expect("explicit loopback");
    let server = tokio::spawn(async move {
        http::serve_initial_directory(&listener).await;
        let (tcp, _) = listener.accept().await.expect("single upgrade");
        let mut socket = tokio_tungstenite::accept_async(tcp)
            .await
            .expect("real WebSocket upgrade");
        let mut requests = Vec::new();
        for step in 0..3 {
            let frame = socket
                .next()
                .await
                .expect("create")
                .expect("text frame")
                .into_text()
                .expect("json");
            let request: Value = serde_json::from_str(&frame).expect("create request");
            requests.push(request);
            if step != 1 {
                for kind in ["response.created", "response.in_progress"] {
                    socket
                        .send(Message::Text(json!({"type":kind}).to_string().into()))
                        .await
                        .expect("accept create");
                }
            }
            let event = match step {
                0 => {
                    json!({"type":"response.completed","response":{"id":"resp_parent","status":"completed","output":[{"id":"rs_1","type":"reasoning","summary":[],"encrypted_content":"opaque-wire-state"},{"type":"function_call","id":"fc_item","call_id":"call_semantic","name":"read_file","arguments":"{}"}]}})
                }
                1 => {
                    json!({"type":"error","status":400,"error":{"code":"previous_response_not_found","message":"previous context unavailable"}})
                }
                2 => {
                    json!({"type":"response.completed","response":{"id":"resp_final","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"resolved"}]}],"usage":{"input_tokens":0,"output_tokens":0,"total_tokens":0}}})
                }
                other => panic!("unexpected request {other}"),
            };
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .expect("send response");
        }
        requests
    });
    let cfg = GlobalConfig::default();
    let (_tx, mut rx) = watch::channel(false);
    let mut history = vec![json!({"role":"user","content":"read it"})];
    let receipts = AtomicUsize::new(0);
    let accept = || {
        receipts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    let mut first_request = request(&cfg, &history, &[]);
    first_request.on_accepted = Some(&accept);
    let first = client
        .stream_turn(first_request, &mut rx, &|_, _| {})
        .await
        .expect("first turn");
    assert_eq!(receipts.load(Ordering::SeqCst), 1);
    assert_eq!(first.reported_usage.total_tokens, None);
    assert_eq!(first.tool_calls[0].id, "call_semantic");
    history.extend(first.responses_output);
    history
        .push(json!({"type":"function_call_output","call_id":"call_semantic","output":"real tool result"}));
    let notices = Mutex::new(Vec::new());
    let observer = |code, _| notices.lock().expect("observer").push(code);
    let mut continuation = request(&cfg, &history, &[]);
    continuation.on_notice = Some(&observer);
    continuation.on_accepted = Some(&accept);
    let last = client
        .stream_turn(continuation, &mut rx, &|_, _| {})
        .await
        .expect("tool continuation");
    assert_eq!(
        receipts.load(Ordering::SeqCst),
        2,
        "the rejected previous ID gets no receipt and its accepted replacement gets one"
    );
    assert_eq!(last.content, "resolved");
    assert_eq!(last.reported_usage.total_tokens, Some(0));
    assert_eq!(*notices.lock().expect("notices"), ["NET-016"]);
    let observed = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("three frames over one socket")
        .expect("server");
    assert!(observed.iter().all(|r| r["type"] == "response.create"
        && r.get("stream").is_none()
        && r.get("background").is_none()));
    assert_eq!(observed[1]["previous_response_id"], "resp_parent");
    assert_eq!(
        observed[1]["input"],
        json!([{"type":"function_call_output","call_id":"call_semantic","output":"real tool result"}])
    );
    assert!(observed[2].get("previous_response_id").is_none());
    assert_eq!(
        observed[2]["input"][1]["encrypted_content"],
        "opaque-wire-state"
    );
    assert_eq!(observed[2]["input"][2]["call_id"], "call_semantic");
}

#[tokio::test]
async fn real_sse_failure_and_cancellation_preserve_partial_text_and_withhold_tools() {
    let (port, shutdown)=spawn_mock_http_server(true, |req,mut socket| async move {
        let body:Value=serde_json::from_str(&req.body).expect("request");
        let kind=body["input"][0]["content"][0]["text"].as_str().expect("test case");
        let first=r#"{"type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0,"delta":"partial"}"#;
        let prefix=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {first}\n\n");
        socket.write_all(prefix.as_bytes()).await.expect("first delta");
        if kind=="cancel" {
            use tokio::io::AsyncReadExt;
            let mut byte=[0];
            assert_eq!(socket.read(&mut byte).await.expect("client close"),0);
        } else if kind=="failed" {
            let event=json!({"type":"response.failed","response":{"status":"failed","error":{"code":"overloaded_error","message":"busy"}}});
            socket.write_all(format!("data: {event}\n\n").as_bytes()).await.expect("failure");
        }
    }).await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    for kind in ["failed", "eof", "cancel"] {
        let (tx, mut rx) = watch::channel(false);
        let history = [json!({"role":"user","content":[{"type":"input_text","text":kind}]})];
        let output = tokio::time::timeout(
            Duration::from_secs(3),
            client.stream_turn(request(&cfg, &history, &[]), &mut rx, &|_, text| {
                if kind == "cancel" && text == "partial" {
                    tx.send(true).expect("cancel run");
                }
            }),
        )
        .await
        .expect("operation concludes");
        if kind == "cancel" {
            let result = output.expect("cancelled turn");
            assert!(result.cancelled);
            assert_eq!(result.content, "partial");
            assert!(result.tool_calls.is_empty());
        } else {
            let error = output.expect_err("failed or interrupted turn");
            assert_eq!(error.partial_content, "partial");
            assert!(!error.retryable);
        }
    }
    shutdown.send(()).expect("stop fixture");
}

#[tokio::test]
async fn websocket_upgrade_downgrade_is_visible_once_and_never_changes_model_or_effort() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&seen);
    let (port,shutdown)=spawn_mock_http_server(true, move |req,mut socket| {
        let captured=Arc::clone(&captured);
        async move {
            captured.lock().expect("capture").push(req.method.clone());
            if req.method=="GET" {
                assert_eq!(req.headers.get("upgrade").map(String::as_str),Some("websocket"));
                write_response(&mut socket,"426 Upgrade Required","text/plain","WebSocket disabled").await;
            } else {
                let body:Value=serde_json::from_str(&req.body).expect("create body");
                let reply=json!({"id":"r","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":format!("{} {}",body["model"].as_str().expect("model"),body["reasoning"]["effort"].as_str().expect("effort"))}]}]});
                write_response(&mut socket,"200 OK","application/json",&reply.to_string()).await;
            }
        }
    }).await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = GlobalConfig::default();
    let (_tx, mut rx) = watch::channel(false);
    let messages = [json!({"role":"user","content":"say the model and effort"})];
    for expected_notices in [1, 0] {
        let notices = Mutex::new(Vec::new());
        let observer = |code, _| notices.lock().expect("observer").push(code);
        let mut turn = request(&cfg, &messages, &[]);
        turn.on_notice = Some(&observer);
        let result = client
            .stream_turn(turn, &mut rx, &|_, _| {})
            .await
            .expect("HTTP fallback");
        assert_eq!(notices.lock().expect("notices").len(), expected_notices);
        assert_eq!(result.content, "gpt-6.1-terra high");
    }
    assert_eq!(*seen.lock().expect("requests"), vec!["GET", "POST", "POST"]);
    shutdown.send(()).expect("stop");
}

#[tokio::test]
async fn websocket_cancellation_closes_the_real_connection() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio_tungstenite::tungstenite::Message;
    for accepted in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listen");
        let client = HttpModelClient::for_loopback(listener.local_addr().expect("address"))
            .expect("loopback");
        let (tx, mut rx) = watch::channel(false);
        let when_requested = tx.clone();
        let server = tokio::spawn(async move {
            http::serve_initial_directory(&listener).await;
            let (tcp, _) = listener.accept().await.expect("socket");
            let mut socket = tokio_tungstenite::accept_async(tcp).await.expect("upgrade");
            socket.next().await.expect("create").expect("message");
            if accepted {
                let event = json!({"type":"response.output_text.delta","item_id":"msg","output_index":0,"content_index":0,"delta":"partial"});
                socket
                    .send(Message::Text(event.to_string().into()))
                    .await
                    .expect("delta");
            } else {
                when_requested
                    .send(true)
                    .expect("cancel before the peer replies");
            }
            let end = socket.next().await;
            assert!(
                !matches!(end, Some(Ok(Message::Text(_)))),
                "cancelled request was replayed"
            );
        });
        let cfg = GlobalConfig::default();
        let messages = [json!({"role":"user","content":"cancel after first text"})];
        let receipts = AtomicUsize::new(0);
        let accept = || {
            receipts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        let mut req = request(&cfg, &messages, &[]);
        req.on_accepted = Some(&accept);
        let out = client
            .stream_turn(req, &mut rx, &|_, text| {
                if text == "partial" {
                    tx.send(true).expect("cancel running turn");
                }
            })
            .await
            .expect("cancel turn");
        assert!(out.cancelled);
        assert_eq!(out.content, if accepted { "partial" } else { "" });
        assert_eq!(receipts.load(Ordering::SeqCst), usize::from(accepted));
        assert!(out.tool_calls.is_empty());
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .expect("connection actually closed")
            .expect("server");
    }
}

#[tokio::test]
async fn preserves_the_five_wire_efforts_and_omits_default() {
    let (port, shutdown) = spawn_mock_http_server(true, |req, mut socket| async move {
        assert_eq!(req.path, "/v1/responses");
        let body: Value = serde_json::from_str(&req.body).expect("request JSON");
        let received = body.pointer("/reasoning/effort").and_then(Value::as_str);
        let output = json!({"id":"r", "status":"completed", "output":[{"id":"m","type":"message","role":"assistant","content":[{"type":"output_text","text":received.unwrap_or("omitted")}]}]});
        write_response(&mut socket,"200 OK","application/json",&output.to_string()).await;
    }).await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..Default::default()
    };
    for (effort, expected) in [
        (ReasoningEffort::Default, "omitted"),
        (ReasoningEffort::Low, "low"),
        (ReasoningEffort::Medium, "medium"),
        (ReasoningEffort::High, "high"),
        (ReasoningEffort::XHigh, "xhigh"),
        (ReasoningEffort::Max, "max"),
    ] {
        let mut input = request(&config, &[], &[]);
        input.reasoning_effort = effort;
        let (_cancel, mut rx) = watch::channel(false);
        let result = client
            .stream_turn(input, &mut rx, &|_, _| {})
            .await
            .expect("gateway Response");
        assert_eq!(result.content, expected);
        assert_eq!(
            result.reported_usage,
            kernel::GatewayReportedUsage::default()
        );
    }
    shutdown.send(()).expect("stop gateway");
}

/// The live NOEXP directory as observed on 2026-12-02: seven GPT-6 text models and three image models.
const LIVE_TEXT: [&str; 7] = [
    "gpt-6-luna",
    "gpt-6.1-terra",
    "gpt-6-sol",
    "gpt-6.1-sol",
    "gpt-6.2-sol",
    "gpt-6.2-astra",
    "gpt-6-astra",
];
const LIVE_IMAGE: [&str; 3] = [
    "gpt-image-2",
    "gpt-image-2.6-flare",
    "gpt-image-2.6-sunburst",
];

#[tokio::test]
async fn model_directory_offers_every_text_and_image_model() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let n = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    let (port, shutdown) = spawn_mock_http_server(false, move |req, mut socket| {
        let n = Arc::clone(&n);
        let seen = Arc::clone(&seen);
        async move {
            if req.method == "POST" {
                seen.lock().expect("bodies").push(serde_json::from_str::<Value>(&req.body).expect("JSON"));
                let done = json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[]}});
                write_response(&mut socket, "200 OK", "text/event-stream", &format!("data: {done}\n\n")).await;
                return;
            }
            assert_eq!((req.method.as_str(), req.path.as_str()), ("GET", "/v1/models"));
            let body = match n.fetch_add(1, Ordering::SeqCst) {
                0 => {
                    let ids: Vec<&str> = LIVE_TEXT.iter().chain(LIVE_IMAGE.iter()).copied().collect();
                    let mut directory: Value = serde_json::from_str(&gateway::directory(&ids)).expect("directory");
                    directory["data"][0]["display_name"] = json!("GPT-6 Luna");
                    directory.to_string()
                }
                _ => gateway::directory(&["tts-1", "text-embedding-3-small"]),
            };
            write_response(&mut socket, "200 OK", "application/json", &body).await;
        }
    }).await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let models = client
        .sync_gateway_models(&config)
        .await
        .expect("directory");
    let expected_ids: Vec<&str> = LIVE_TEXT.iter().chain(LIVE_IMAGE.iter()).copied().collect();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        expected_ids
    );
    assert_eq!(models[0].name, "GPT-6 Luna");
    assert_eq!(
        models[1].name, TERRA,
        "a model without its own display name keeps its id"
    );
    for model in models.iter().filter(|m| m.kind == kernel::ModelKind::Chat) {
        assert_eq!(
            (model.context_window, model.is_estimated),
            (Some(1_050_000), false),
            "{}",
            model.id
        );
        assert_eq!(
            model.supported_efforts,
            ReasoningEffort::ALL,
            "{}",
            model.id
        );
    }
    let luna = client
        .model_spec(&config, "gpt-6-luna", false)
        .await
        .expect("cached luna");
    assert_eq!(luna.name, "GPT-6 Luna");
    let image = client
        .model_spec(&config, "gpt-image-2", false)
        .await
        .expect("image models are offered with ModelKind::Image");
    assert_eq!(image.kind, kernel::ModelKind::Image);
    assert_eq!(image.supported_efforts, vec![ReasoningEffort::Default]);

    // The Responses request names the conversation's model, not a fixed one.
    let (_keep, mut cancel) = watch::channel(false);
    let req = ModelStreamRequest {
        model: "gpt-6.2-astra",
        ..request(&config, &[], &[])
    };
    client
        .stream_turn(req, &mut cancel, &|_, _| {})
        .await
        .expect("astra generation");
    assert_eq!(bodies.lock().expect("bodies")[0]["model"], "gpt-6.2-astra");

    let only_images = client
        .sync_gateway_models(&config)
        .await
        .expect_err("a directory with no chat model");
    assert_eq!(only_images.code(), "NET-011");
    let retried = client
        .model_spec(&config, TERRA, false)
        .await
        .expect_err("a failed refresh invalidates the cached list");
    assert_eq!(retried.code(), "NET-011");
    shutdown.send(()).expect("stop gateway");
}

#[tokio::test]
async fn reports_fallback_before_http_even_if_http_fails() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let notified = Arc::new(AtomicBool::new(false));
    let checked = Arc::clone(&notified);
    let (port, shutdown) = spawn_mock_http_server(true, move |req, mut socket| {
        let checked = Arc::clone(&checked);
        async move {
            if req.method == "GET" {
                write_response(
                    &mut socket,
                    "426 Upgrade Required",
                    "text/plain",
                    "unsupported upgrade",
                )
                .await;
            } else {
                let status = if checked.load(Ordering::SeqCst) {
                    "503 Unavailable"
                } else {
                    "409 Missing Notice"
                };
                write_response(
                    &mut socket,
                    status,
                    "application/json",
                    r#"{"error":{"message":"unavailable"}}"#,
                )
                .await;
            }
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let config = GlobalConfig::default();
    let observer = |code, _| {
        assert_eq!(code, "NET-015");
        notified.store(true, Ordering::SeqCst);
    };
    let mut turn = request(&config, &[], &[]);
    turn.on_notice = Some(&observer);
    let (_owner, mut cancel) = watch::channel(false);
    let error = client
        .stream_turn(turn, &mut cancel, &|_, _| {})
        .await
        .expect_err("fallback HTTP must fail");
    assert!(error.error.detail().contains("HTTP 503"));
    assert!(error.retryable);
    shutdown.send(()).expect("stop");
}

#[path = "pe10_utf8_tests.rs"]
mod pe10_utf8;
