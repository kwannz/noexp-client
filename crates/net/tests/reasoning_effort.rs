use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::{GlobalConfig, ModelClient, ModelStreamRequest, ReasoningEffort};
use net::{find_model, synthesize_model_spec, HttpModelClient};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

fn test_config(base_url: String) -> GlobalConfig {
    GlobalConfig {
        gateway_base_url: base_url,
        api_key: "sk-test-effort".to_string(),
        has_api_key: true,
        default_model: "o3-mini".to_string(),
        ..GlobalConfig::default()
    }
}

async fn read_http_json_body(socket: &mut tokio::net::TcpStream) -> Value {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut content_length: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = socket.read(&mut buf).await.expect("read request");
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&raw[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse().ok();
                        }
                    }
                }
            }
        }
        if let (Some(h_end), Some(c_len)) = (header_end, content_length) {
            if raw.len() >= h_end + c_len {
                break;
            }
        }
    }
    let h_end = header_end.expect("http header separator");
    let body = String::from_utf8_lossy(&raw[h_end..]);
    serde_json::from_str(body.trim()).expect("valid request JSON")
}

#[test]
fn r14b_catalog_populates_supported_efforts_per_model() {
    let claude = find_model("claude-sonnet-4").expect("claude known");
    assert_eq!(
        claude.supported_efforts,
        vec![
            ReasoningEffort::Default,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Max,
        ]
    );

    let gpt41 = find_model("gpt-4.1").expect("gpt-4.1 known");
    assert_eq!(gpt41.supported_efforts, vec![ReasoningEffort::Default]);

    let o3_mini = find_model("o3-mini").expect("o3-mini known");
    assert_eq!(
        o3_mini.supported_efforts,
        vec![
            ReasoningEffort::Default,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
        ]
    );

    let o3_pro = synthesize_model_spec("o3-pro", None, None, None);
    assert!(o3_pro.supported_efforts.contains(&ReasoningEffort::Max));

    let plain = synthesize_model_spec("custom-chat-mini", None, None, None);
    assert_eq!(plain.supported_efforts, vec![ReasoningEffort::Default]);
}

#[tokio::test]
async fn r14b_openai_maps_efforts_and_retries_once_on_400_with_net014_within_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_server = Arc::clone(&seen);

    let server = tokio::spawn(async move {
        // Request 1: o3-mini High -> succeeds
        // Request 2: o3-mini Max -> maps to "high"
        // Request 3: o3-pro Max -> maps to "xhigh"
        // Request 4: legacy-openai High -> returns HTTP 400 unknown field reasoning_effort
        // Request 5: legacy-openai retry without reasoning_effort -> succeeds
        for idx in 0..5 {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let body = read_http_json_body(&mut socket).await;
            seen_server.lock().unwrap().push(body);
            if idx == 3 {
                let err = r#"{"error":{"message":"Unknown field: reasoning_effort"}}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err}",
                    err.len()
                );
                socket.write_all(resp.as_bytes()).await.expect("write 400");
            } else {
                let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                    sse.len()
                );
                socket.write_all(resp.as_bytes()).await.expect("write 200");
            }
        }
    });

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://{addr}/v1"));
    let msgs = [json!({"role": "user", "content": "ping"})];
    let (_tx, mut rx) = watch::channel(false);

    for (model_id, effort) in [
        ("o3-mini", ReasoningEffort::High),
        ("o3-mini", ReasoningEffort::Max),
        ("o3-pro", ReasoningEffort::Max),
    ] {
        let out = client
            .stream_turn(
                ModelStreamRequest {
                    is_claude: false,
                    config: &cfg,
                    model_id,
                    enable_thinking: true,
                    reasoning_effort: effort,
                    openai_messages: &msgs,
                    openai_tools: &[],
                    claude_system: "",
                    claude_messages: &[],
                    claude_tools: &[],
                },
                &mut rx,
                &|_, _| {},
            )
            .await
            .expect("effort stream ok");
        assert_eq!(out.content, "ok");
        assert!(out.warnings.is_empty());
    }

    let retry_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "legacy-openai",
                enable_thinking: true,
                reasoning_effort: ReasoningEffort::High,
                openai_messages: &msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect("400 reasoning_effort fallback succeeds");
    assert_eq!(retry_out.content, "ok");
    assert!(
        retry_out.warnings.iter().any(|w| w.contains("NET-014")),
        "expected NET-014 warning on retry, got {:?}",
        retry_out.warnings
    );

    server.await.expect("server join");
    let captured = seen.lock().unwrap();
    assert_eq!(captured.len(), 5);
    assert_eq!(captured[0]["reasoning_effort"], json!("high"));
    assert_eq!(captured[1]["reasoning_effort"], json!("high"));
    assert_eq!(captured[2]["reasoning_effort"], json!("xhigh"));
    assert_eq!(captured[3]["reasoning_effort"], json!("high"));
    assert!(
        captured[4].get("reasoning_effort").is_none(),
        "retry request must strip reasoning_effort: {}",
        captured[4]
    );
}

#[tokio::test]
async fn r14b_openai_reasoning_effort_retry_shares_first_byte_deadline() {
    const FIRST_BYTE_BUDGET: Duration = Duration::from_millis(200);
    const REJECTION_DELAY: Duration = Duration::from_millis(140);
    const WALL_LIMIT: Duration = Duration::from_millis(320);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.expect("accept 1");
        let _body1 = read_http_json_body(&mut first).await;
        tokio::time::sleep(REJECTION_DELAY).await;
        let err = r#"{"error":{"message":"Unknown field: reasoning_effort"}}"#;
        let resp = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err}",
            err.len()
        );
        first.write_all(resp.as_bytes()).await.expect("write 400");

        let (mut second, _) = listener.accept().await.expect("accept 2");
        let _body2 = read_http_json_body(&mut second).await;
        let mut remaining = Vec::new();
        let _closed = second.read_to_end(&mut remaining).await;
    });

    let client = HttpModelClient::with_default_client_timeouts(FIRST_BYTE_BUDGET, FIRST_BYTE_BUDGET);
    let cfg = test_config(format!("http://{addr}/v1"));
    let msgs = [json!({"role": "user", "content": "ping"})];
    let (_tx, mut rx) = watch::channel(false);

    let started = Instant::now();
    let res = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "o3-mini",
                enable_thinking: true,
                reasoning_effort: ReasoningEffort::High,
                openai_messages: &msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await;
    let elapsed = started.elapsed();
    server.await.expect("server join");
    assert!(res.is_err());
    assert!(
        elapsed < WALL_LIMIT,
        "B9: reasoning_effort fallback exceeded shared first-byte deadline: {elapsed:?}"
    );
}

#[tokio::test]
async fn r14b_claude_maps_thinking_budgets_and_max_tokens() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_server = Arc::clone(&seen);

    let cases = [
        (ReasoningEffort::Default, false, None, 4096u64),
        (ReasoningEffort::Default, true, Some(2048u64), 8192u64),
        (ReasoningEffort::Low, true, Some(1024u64), 8192u64),
        (ReasoningEffort::Medium, true, Some(2048u64), 8192u64),
        (ReasoningEffort::High, true, Some(8192u64), 12288u64),
        (ReasoningEffort::Max, true, Some(16384u64), 20480u64),
    ];

    let server = tokio::spawn(async move {
        for _ in 0..6 {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let body = read_http_json_body(&mut socket).await;
            seen_server.lock().unwrap().push(body);
            let sse = "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                sse.len()
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        }
    });

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://{addr}/v1/messages"));
    let msgs = [json!({"role": "user", "content": "ping"})];
    let (_tx, mut rx) = watch::channel(false);

    for (effort, enable_thinking, _, _) in cases {
        let out = client
            .stream_turn(
                ModelStreamRequest {
                    is_claude: true,
                    config: &cfg,
                    model_id: "claude-sonnet-4",
                    enable_thinking,
                    reasoning_effort: effort,
                    openai_messages: &[],
                    openai_tools: &[],
                    claude_system: "sys",
                    claude_messages: &msgs,
                    claude_tools: &[],
                },
                &mut rx,
                &|_, _| {},
            )
            .await
            .expect("claude stream ok");
        assert_eq!(out.content, "ok");
    }

    server.await.expect("server join");
    let captured = seen.lock().unwrap();
    assert_eq!(captured.len(), cases.len());
    for (idx, (_, _, expected_budget, expected_max)) in cases.iter().enumerate() {
        assert_eq!(captured[idx]["max_tokens"], json!(*expected_max));
        match expected_budget {
            Some(budget) => {
                assert_eq!(
                    captured[idx]["thinking"],
                    json!({ "type": "enabled", "budget_tokens": *budget })
                );
            }
            None => {
                assert!(captured[idx].get("thinking").is_none());
            }
        }
    }
}
