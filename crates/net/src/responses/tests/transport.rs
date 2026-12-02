use super::*;
use kernel::{ErrorClass, GatewayReportedUsage, GatewayTransport};
use tokio::sync::oneshot;

#[tokio::test]
async fn business_errors_and_unknown_usage_cross_real_http_for_both_response_formats() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let cases = [
        ("application/json", r#"{"error":{"type":"invalid_request_error","message":"invalid credentials"}}"#),
        ("text/event-stream", "data: {\"type\":\"error\",\"code\":\"overloaded_error\",\"message\":\"capacity busy\"}\n\n"),
        ("application/json",r#"{"response_status":"ok","error":{"code":"overloaded_error","message":"capacity busy"}}"#),
        ("text/event-stream","data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"received\"}\n\ndata: {bad}\n\n"),
        ("application/json",r#"{"id":"r","status":"completed","output":[{"type":"function_call","id":"fc_1","call_id":"call_a","name":"one","arguments":"{\"n\":1}"},{"type":"function_call","id":"fc_2","call_id":"call_b","name":"two","arguments":"{}"}],"usage":{"output_tokens":0,"input_tokens_details":{"cached_tokens":99}}}"#),
    ];
    let cursor = Arc::new(AtomicUsize::new(0));
    let upstream = Arc::clone(&cursor);
    let (port, stop) = spawn_mock_http_server(true, move |req, mut socket| {
        let i = upstream.fetch_add(1, Ordering::SeqCst);
        async move {
            assert_eq!(req.path, "/v1/responses");
            assert!(!req.headers.contains_key("authorization"));
            assert!(!req.headers.contains_key("x-api-key"));
            let (mime, body) = cases[i];
            write_response(&mut socket, "200 OK", mime, body).await;
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("local model endpoint");
    let cfg = GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        ..Default::default()
    };
    let (_source, mut cancel) = watch::channel(false);
    let receipts = AtomicUsize::new(0);
    let accept = || {
        receipts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    for (class, retryable, partial) in [
        (ErrorClass::UserFixable, false, ""),
        (ErrorClass::Transient, false, ""),
        (ErrorClass::Transient, false, ""),
        (ErrorClass::Bug, false, "received"),
    ] {
        let before = receipts.load(Ordering::SeqCst);
        let mut req = request(&cfg, &[], &[]);
        req.on_accepted = Some(&accept);
        let e = client
            .stream_turn(req, &mut cancel, &|_, _| {})
            .await
            .expect_err("wire error must reach caller");
        assert_eq!(
            receipts.load(Ordering::SeqCst) - before,
            usize::from(!partial.is_empty())
        );
        assert_eq!(
            (
                e.upstream_response_class,
                e.retryable,
                e.partial_content.as_str()
            ),
            (Some(class), retryable, partial)
        );
    }
    let before = receipts.load(Ordering::SeqCst);
    let mut req = request(&cfg, &[], &[]);
    req.on_accepted = Some(&accept);
    let result = client
        .stream_turn(req, &mut cancel, &|_, _| {})
        .await
        .expect("ordered JSON calls");
    assert_eq!(
        receipts.load(Ordering::SeqCst) - before,
        1,
        "a valid JSON response acknowledges a request once for both output items"
    );
    let ids: Vec<_> = result
        .tool_calls
        .iter()
        .map(|call| {
            (
                call.id.as_str(),
                call.name.as_str(),
                call.arguments.as_str(),
            )
        })
        .collect();
    assert_eq!(
        ids,
        [("call_a", "one", r#"{"n":1}"#), ("call_b", "two", "{}")]
    );
    assert_eq!(
        result.reported_usage,
        GatewayReportedUsage {
            prompt_tokens: None,
            completion_tokens: Some(0),
            total_tokens: None,
            cached_tokens: Some(99),
            reasoning_tokens: None,
        }
    );
    assert_eq!(cursor.load(Ordering::SeqCst), cases.len());
    stop.send(()).expect("stop");
}

#[tokio::test]
async fn first_event_timeout_and_partial_idle_timeout_keep_the_original_deadline() {
    for idle in [false, true] {
        let (arrived, received) = oneshot::channel();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listen");
        let address = listener.local_addr().expect("address");
        let upstream = tokio::spawn(async move {
            http::serve_initial_directory(&listener).await;
            let (mut socket, _) = listener.accept().await.expect("read incoming connection");
            use tokio::io::AsyncReadExt;
            let mut req = [0u8; 4096];
            assert!(socket.read(&mut req).await.expect("request") > 0);
            arrived.send(()).expect("connected");
            if idle {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"partial\"}\n\n").await.expect("send real partial");
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        });
        let mut client = HttpModelClient::for_loopback(address).expect("test gateway");
        client.first_byte_timeout = Duration::from_millis(150);
        client.chunk_idle_timeout = Duration::from_millis(110);
        let cfg = GlobalConfig {
            gateway_transport: GatewayTransport::Http,
            ..Default::default()
        };
        let (source, mut cancel) = watch::channel(false);
        let closer = tokio::spawn(async move {
            received.await.expect("connected");
            drop(source)
        });
        let started = std::time::Instant::now();
        let error = client
            .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
            .await
            .expect_err("deadline");
        assert!(!error.retryable);
        assert_eq!(error.upstream_response_class, None);
        assert_eq!(error.partial_content, if idle { "partial" } else { "" });
        assert!(started.elapsed() < Duration::from_secs(1));
        closer.await.expect("close cancel sender");
        upstream.abort();
    }
}

#[tokio::test]
async fn http_429_retains_real_retry_after_and_redirect_keeps_bearer_at_its_origin() {
    let next = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("redirect listener");
    let address = next.local_addr().expect("address");
    let directory_attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (port,stop)=spawn_mock_http_server(false, move |req,mut socket| {
        let directory_attempts = Arc::clone(&directory_attempts);
        async move {
        assert_eq!(req.headers.get("authorization").map(String::as_str),Some("Bearer local-fixture-only"));
        if req.path == "/v1/models" && directory_attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            write_response(&mut socket, "200 OK", "application/json", &gateway::directory(&[TERRA])).await;
        } else if req.path == "/v1/models" {
            let head=format!("HTTP/1.1 302 Found\r\nLocation: http://{address}/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            socket.write_all(head.as_bytes()).await.expect("redirect");
        } else {
            socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.expect("429");
        }
    }}).await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("test gateway");
    let cfg = GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        api_key: "local-fixture-only".into(),
        ..Default::default()
    };
    let (_source, mut cancel) = watch::channel(false);
    let error = client
        .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
        .await
        .expect_err("429");
    assert!(error.retryable);
    assert_eq!(error.retry_after, Some(Duration::from_secs(3)));
    assert!(error.error.detail().contains("retry-after: 3s"));
    let e = client
        .sync_gateway_models(&cfg)
        .await
        .expect_err("redirect refused");
    assert!(e.detail().contains("302"));
    assert!(
        tokio::time::timeout(Duration::from_millis(80), next.accept())
            .await
            .is_err()
    );
    stop.send(()).expect("stop server");
}
