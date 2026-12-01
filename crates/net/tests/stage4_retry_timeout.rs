use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use kernel::{AppError, GlobalConfig, ModelClient, ModelStreamRequest};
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
    assert!(err.retryable, "timeout must be retryable");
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
fn r07_large_prompt_scales_first_byte_timeout_up_to_cap() {
    let small = effective_first_byte_timeout(DEFAULT_FIRST_BYTE_TIMEOUT, 2_048);
    assert_eq!(small, DEFAULT_FIRST_BYTE_TIMEOUT);

    let medium = effective_first_byte_timeout(DEFAULT_FIRST_BYTE_TIMEOUT, 1_000_000);
    assert!(medium > DEFAULT_FIRST_BYTE_TIMEOUT);
    assert!(medium < MAX_FIRST_BYTE_TIMEOUT);

    let huge = effective_first_byte_timeout(DEFAULT_FIRST_BYTE_TIMEOUT, 10_000_000);
    assert_eq!(huge, MAX_FIRST_BYTE_TIMEOUT);
}
