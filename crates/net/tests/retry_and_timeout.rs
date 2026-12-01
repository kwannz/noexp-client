use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use kernel::{AppError, GlobalConfig, ModelClient, ModelStreamRequest, ReasoningEffort};
use net::{
    effective_first_byte_timeout, is_protocol_error_retryable, parse_retry_after_header,
    HttpModelClient, DEFAULT_FIRST_BYTE_TIMEOUT, MAX_FIRST_BYTE_TIMEOUT,
};

fn test_config(base_url: String) -> GlobalConfig {
    GlobalConfig {
        gateway_base_url: base_url,
        api_key: "sk-test".to_string(),
        default_model: "gpt-4.1".to_string(),
        ..Default::default()
    }
}

#[tokio::test]
async fn r05_corrupted_sse_json_is_non_retryable_bug_and_single_attempt() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&hit_count);

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        hits.fetch_add(1, Ordering::SeqCst);
        let mut buf = vec![0_u8; 4096];
        let _ = socket.read(&mut buf).await;
        let body = "data: {not-valid-json\n\n";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://{addr}/v1"));
    let messages = vec![json!({ "role": "user", "content": "hi" })];
    let (_tx, mut cancel_rx) = watch::channel(false);

    let err = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &messages,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect_err("corrupted SSE JSON must fail");

    assert!(
        !err.retryable,
        "R-05: deterministic SSE JSON corruption must NOT be retryable"
    );
    assert!(
        matches!(err.error, AppError::Bug { .. }),
        "R-05: corrupted SSE JSON should classify as AppError::Bug, got {:?}",
        err.error
    );
    assert_eq!(hit_count.load(Ordering::SeqCst), 1);
    server.await.expect("server join");
}

#[test]
fn r05_protocol_error_classification_separates_transient_from_deterministic() {
    assert!(!is_protocol_error_retryable(&AppError::bug(
        "NET-020",
        "Invalid OpenAI SSE JSON chunk",
        file!(),
        line!(),
    )));
    assert!(!is_protocol_error_retryable(&AppError::Gateway(
        "Gateway stream error: invalid_api_key".to_string()
    )));
    assert!(!is_protocol_error_retryable(&AppError::Gateway(
        "Claude stream error: context_length_exceeded".to_string()
    )));
    assert!(is_protocol_error_retryable(&AppError::Gateway(
        "Claude stream error: overloaded_error, please retry".to_string()
    )));
    assert!(is_protocol_error_retryable(&AppError::Gateway(
        "Gateway stream error: rate_limit_exceeded".to_string()
    )));
}

#[tokio::test]
async fn r06_http_429_parses_retry_after_header_and_marks_retryable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0_u8; 4096];
        let _ = socket.read(&mut buf).await;
        let body = r#"{"error":{"message":"Rate limit exceeded"}}"#;
        let resp = format!(
            "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nRetry-After: 3\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://{addr}/v1"));
    let messages = vec![json!({ "role": "user", "content": "hi" })];
    let (_tx, mut cancel_rx) = watch::channel(false);

    let err = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &messages,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect_err("429 should error");

    assert!(err.retryable, "429 must be retryable");
    assert!(
        err.error.to_string().contains("retry-after: 3s"),
        "expected parsed Retry-After tag in error, got: {}",
        err.error
    );
    server.await.expect("server join");
}

#[test]
fn r06_parse_retry_after_header_handles_seconds_floats_and_clamping() {
    assert_eq!(parse_retry_after_header("5"), Some(Duration::from_secs(5)));
    assert_eq!(
        parse_retry_after_header("0.25"),
        Some(Duration::from_millis(250))
    );
    assert_eq!(
        parse_retry_after_header("99999"),
        Some(Duration::from_secs(120))
    );
    assert_eq!(parse_retry_after_header("not-a-date"), None);
}

#[tokio::test]
async fn r07_first_byte_timeout_triggers_promptly_when_gateway_hangs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0_u8; 4096];
        let _ = socket.read(&mut buf).await;
        // Hang intentionally longer than the client's first-byte timeout.
        tokio::time::sleep(Duration::from_millis(600)).await;
    });

    let client = HttpModelClient::with_default_client_timeouts(
        Duration::from_millis(90),
        Duration::from_millis(90),
    );
    let cfg = test_config(format!("http://{addr}/v1"));
    let messages = vec![json!({ "role": "user", "content": "hi" })];
    let (_tx, mut cancel_rx) = watch::channel(false);

    let start = Instant::now();
    let err = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &messages,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect_err("hanging gateway should hit first-byte timeout");

    let elapsed = start.elapsed();
    assert!(!err.retryable, "B9: the first-byte wait budget must not restart through retries");
    assert!(
        err.error.to_string().contains("first-byte timeout"),
        "expected first-byte timeout message, got: {}",
        err.error
    );
    assert!(
        elapsed < Duration::from_millis(450),
        "first-byte timeout took too long: {elapsed:?}"
    );
    server.abort();
}

#[tokio::test]
async fn r07_chunk_idle_timeout_stops_retries_and_preserves_partial_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0_u8; 4096];
        let _ = socket.read(&mut buf).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
        socket.write_all(headers.as_bytes()).await.expect("headers");
        let chunk = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
        let frame = format!("{:x}\r\n{}\r\n", chunk.len(), chunk);
        socket.write_all(frame.as_bytes()).await.expect("chunk");
        socket.flush().await.expect("flush");
        // Stall mid-stream without sending [DONE] or closing the socket.
        tokio::time::sleep(Duration::from_millis(600)).await;
    });

    let client = HttpModelClient::with_default_client_timeouts(
        Duration::from_millis(250),
        Duration::from_millis(90),
    );
    let cfg = test_config(format!("http://{addr}/v1"));
    let messages = vec![json!({ "role": "user", "content": "hi" })];
    let (_tx, mut cancel_rx) = watch::channel(false);

    let start = Instant::now();
    let err = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &messages,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect_err("stalled SSE stream should hit idle timeout");

    let elapsed = start.elapsed();
    assert!(!err.retryable, "B8: the idle wait budget must not restart through retries");
    assert_eq!(err.partial_content, "partial");
    assert!(
        err.error.to_string().contains("stream idle timeout"),
        "expected stream idle timeout message, got: {}",
        err.error
    );
    assert!(
        elapsed < Duration::from_millis(450),
        "idle timeout took too long: {elapsed:?}"
    );
    server.abort();
}

#[test]
fn r07_first_byte_wait_is_bounded_and_preserves_shorter_overrides() {
    assert_eq!(effective_first_byte_timeout(DEFAULT_FIRST_BYTE_TIMEOUT), DEFAULT_FIRST_BYTE_TIMEOUT);
    assert_eq!(effective_first_byte_timeout(Duration::from_secs(180)), MAX_FIRST_BYTE_TIMEOUT);
    let shorter = Duration::from_millis(80);
    assert_eq!(effective_first_byte_timeout(shorter), shorter);
}

#[tokio::test]
async fn b9_stream_options_fallback_shares_the_first_byte_deadline() {
    const FIRST_BYTE_BUDGET: Duration = Duration::from_millis(200);
    const REJECTION_DELAY: Duration = Duration::from_millis(150);
    const WALL_LIMIT: Duration = Duration::from_millis(300);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = hits.clone();
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let mut buf = [0_u8; 4096];
        assert!(first.read(&mut buf).await.unwrap() > 0);
        server_hits.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(REJECTION_DELAY).await;
        let body = r#"{"error":{"message":"stream_options unsupported"}}"#;
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        first.write_all(response.as_bytes()).await.unwrap();
        let (mut second, _) = listener.accept().await.unwrap();
        assert!(second.read(&mut buf).await.unwrap() > 0);
        server_hits.fetch_add(1, Ordering::SeqCst);
        // A real second connection that never receives response headers.
        let mut remaining = Vec::new();
        second.read_to_end(&mut remaining).await.unwrap();
    });
    let client = HttpModelClient::with_default_client_timeouts(FIRST_BYTE_BUDGET, FIRST_BYTE_BUDGET);
    let config = test_config(format!("http://{addr}/v1"));
    let messages = [json!({"role":"user", "content":"hello"})];
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let started = Instant::now();
    let result = client.stream_turn(ModelStreamRequest {
        is_claude: false, config: &config, model_id: "gpt-4.1", enable_thinking: false,
        reasoning_effort: ReasoningEffort::Default,
        openai_messages: &messages, openai_tools: &[], claude_system: "",
        claude_messages: &[], claude_tools: &[],
    }, &mut cancel_rx, &|_, _| {}).await;
    let elapsed = started.elapsed();
    server.await.unwrap();
    assert!(result.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(elapsed < WALL_LIMIT, "B9: compatibility fallback restarted the first-byte budget: {elapsed:?}");
}

#[tokio::test]
async fn timeouts_keep_the_original_deadline_when_cancel_sender_closes() {
    const WAIT_BUDGET: Duration = Duration::from_millis(200);
    const SENDER_CLOSE_DELAY: Duration = Duration::from_millis(150);
    const WALL_LIMIT: Duration = Duration::from_millis(300);
    for streaming in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            if streaming {
                let body = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n", body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            let mut remaining = Vec::new();
            socket.read_to_end(&mut remaining).await.unwrap();
        });
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let close_sender = tokio::spawn(async move {
            tokio::time::sleep(SENDER_CLOSE_DELAY).await;
            drop(cancel_tx);
        });
        let config = test_config(format!("http://{addr}/v1"));
        let client = HttpModelClient::with_default_client_timeouts(WAIT_BUDGET, WAIT_BUDGET);
        let messages = [json!({"role":"user", "content":"hello"})];
        let started = Instant::now();
        let err = client.stream_turn(ModelStreamRequest {
            is_claude: false, config: &config, model_id: "gpt-4.1", enable_thinking: false,
            reasoning_effort: ReasoningEffort::Default,
            openai_messages: &messages, openai_tools: &[], claude_system: "",
            claude_messages: &[], claude_tools: &[],
        }, &mut cancel_rx, &|_, _| {}).await.unwrap_err();
        let elapsed = started.elapsed();
        server.await.unwrap();
        close_sender.await.unwrap();
        assert_eq!(err.partial_content, if streaming { "partial" } else { "" });
        assert!(elapsed < WALL_LIMIT, "streaming={streaming}: closing the cancel sender restarted the deadline: {elapsed:?}");
    }
}
