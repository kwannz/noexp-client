use super::*;
use kernel::{ErrorClass, GatewayTransport};

/// Serves the model directory, then answers every `GET /v1/responses` WebSocket upgrade with
/// `status`, the given extra headers and a JSON body, as the gateway does when it refuses one.
async fn refusing_upgrade(
    status: &'static str,
    headers: &'static str,
    body: &'static str,
) -> (u16, tokio::sync::oneshot::Sender<()>) {
    spawn_mock_http_server(true, move |req, mut socket| async move {
        assert_eq!((req.method.as_str(), req.path.as_str()), ("GET", "/v1/responses"));
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(reply.as_bytes()).await.expect("upgrade refusal");
        socket.flush().await.expect("flush upgrade refusal");
    })
    .await
}

/// GWA-WS-01: the gateway answers a WebSocket upgrade beyond 64 connections per key with 429 and
/// `Retry-After: 5` (sub2api handler/openai_gateway_handler.go:2578-2582). The attempt must be
/// retryable after that delay, exactly as the same status over HTTP; 503 is retryable without a
/// delay, and a 403 is not retryable.
#[tokio::test]
async fn an_upgrade_refused_with_408_429_or_5xx_is_retryable_and_keeps_retry_after() {
    let cases = [
        (
            "429 Too Many Requests",
            "Retry-After: 5\r\n",
            r#"{"error":{"type":"rate_limit_error","message":"Too many open WebSocket connections, please retry later"}}"#,
            true,
            Some(Duration::from_secs(5)),
            ErrorClass::Transient,
        ),
        (
            "408 Request Timeout",
            "",
            r#"{"error":{"type":"api_error","message":"request timeout"}}"#,
            true,
            None,
            ErrorClass::Transient,
        ),
        (
            "503 Service Unavailable",
            "",
            r#"{"error":{"type":"service_unavailable","message":"WebSocket ingress capacity is temporarily unavailable"}}"#,
            true,
            None,
            ErrorClass::Transient,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"error":{"type":"permission_error","message":"forbidden"}}"#,
            false,
            None,
            ErrorClass::UserFixable,
        ),
    ];
    for (status, headers, body, retryable, retry_after, class) in cases {
        let (port, stop) = refusing_upgrade(status, headers, body).await;
        let client =
            HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback gateway");
        let cfg = GlobalConfig {
            gateway_transport: GatewayTransport::Websocket,
            ..GlobalConfig::default()
        };
        let (_source, mut cancel) = watch::channel(false);
        let error = client
            .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
            .await
            .expect_err("a refused upgrade fails the attempt");
        assert_eq!(
            (
                error.retryable,
                error.retry_after,
                error.upstream_response_class
            ),
            (retryable, retry_after, Some(class)),
            "{status}: {}",
            error.error
        );
        stop.send(()).expect("stop");
    }
}
