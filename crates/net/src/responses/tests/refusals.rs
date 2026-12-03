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

/// GWA-ERR-01: each refusal the gateway really sends for `/v1/responses` (status, body and, for
/// a rate limit, Retry-After as in sub2api) reaches the caller under its own noexp code and class,
/// with the gateway's message kept, over HTTP and on the WebSocket upgrade alike. The gateway's
/// `rate_limit_exceeded` is a short per-minute limit only when it sends a Retry-After the run
/// engine honours; without one (the key's 5h/1d/7d windows) or with a longer one (platform
/// quotas, sub2api handler/gateway_handler.go:2544-2569) it is a used-up limit, not retried.
#[tokio::test]
async fn gateway_refusals_reach_the_caller_as_their_own_codes_over_both_transports() {
    let cases: [(&str, &str, &str, &str, ErrorClass, bool); 22] = [
        (
            "401 Unauthorized",
            "",
            r#"{"code":"API_KEY_REQUIRED","message":"API key is required in Authorization header (Bearer scheme), x-api-key header, or x-goog-api-key header"}"#,
            "NET-050",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "401 Unauthorized",
            "",
            r#"{"code":"INVALID_API_KEY","message":"Invalid API key"}"#,
            "NET-051",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "401 Unauthorized",
            "",
            r#"{"code":"API_KEY_DISABLED","message":"API key is disabled"}"#,
            "NET-052",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"API_KEY_EXPIRED","message":"API key 已过期"}"#,
            "NET-053",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "401 Unauthorized",
            "",
            r#"{"code":"USER_INACTIVE","message":"User account is not active"}"#,
            "NET-054",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"INSUFFICIENT_BALANCE","message":"Insufficient account balance"}"#,
            "NET-055",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"GROUP_NOT_ALLOWED","message":"API Key 所属专属分组不再允许当前用户使用"}"#,
            "NET-056",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"ACCESS_DENIED","message":"Access denied. Your IP is 127.0.0.1"}"#,
            "NET-057",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"error":{"type":"billing_error","message":"insufficient account balance"}}"#,
            "NET-058",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "429 Too Many Requests",
            "",
            r#"{"error":{"message":"API key 额度已用完","type":"insufficient_quota","param":null,"code":"insufficient_quota"}}"#,
            "NET-059",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "429 Too Many Requests",
            "Retry-After: 7\r\n",
            r#"{"error":{"type":"rate_limit_exceeded","message":"group RPM limit exceeded"}}"#,
            "NET-060",
            ErrorClass::Transient,
            true,
        ),
        (
            "429 Too Many Requests",
            "",
            r#"{"error":{"type":"rate_limit_exceeded","message":"API key 7d rate limit exceeded"}}"#,
            "NET-062",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "429 Too Many Requests",
            "Retry-After: 86400\r\n",
            r#"{"error":{"type":"rate_limit_exceeded","message":"daily platform quota exhausted"}}"#,
            "NET-062",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "404 Not Found",
            "",
            r#"{"error":{"type":"model_not_found","message":"Model \"gpt-6.1-terra\" is not supported by any configured account in this group"}}"#,
            "NET-061",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "404 Not Found",
            "",
            r#"{"error":{"message":"Model \"gpt-6.1-terra\" is not available for this group","type":"invalid_request_error","code":"model_not_found"}}"#,
            "NET-061",
            ErrorClass::UserFixable,
            false,
        ),
        // GWA-ERR-02: the rest of the API key middleware's flat refusals
        // (sub2api server/middleware/api_key_auth.go:43, 158, 215, 260-268; 417-457).
        (
            "429 Too Many Requests",
            "",
            r#"{"code":"USAGE_LIMIT_EXCEEDED","message":"daily usage limit exceeded"}"#,
            "NET-062",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"SUBSCRIPTION_NOT_FOUND","message":"No active subscription found for this group"}"#,
            "NET-063",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"SUBSCRIPTION_INVALID","message":"subscription has expired"}"#,
            "NET-063",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"GROUP_DELETED","message":"API Key 所属分组已删除"}"#,
            "NET-064",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "403 Forbidden",
            "",
            r#"{"code":"GROUP_DISABLED","message":"API Key 所属分组已停用"}"#,
            "NET-064",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "401 Unauthorized",
            "",
            r#"{"code":"USER_NOT_FOUND","message":"User associated with API key not found"}"#,
            "NET-065",
            ErrorClass::UserFixable,
            false,
        ),
        (
            "429 Too Many Requests",
            "Retry-After: 7\r\n",
            r#"{"code":"INVALID_AUTH_RATE_LIMITED","message":"Too many invalid authentication attempts; retry later"}"#,
            "NET-066",
            ErrorClass::Transient,
            true,
        ),
    ];
    for transport in [GatewayTransport::Http, GatewayTransport::Websocket] {
        for (status, headers, body, code, class, retryable) in cases {
            // 404 on the upgrade means "no WebSocket here" and falls back to HTTP, so the HTTP
            // reply is what reaches the caller either way.
            let (port, stop) = spawn_mock_http_server(true, move |_req, mut socket| async move {
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.expect("refusal");
                socket.flush().await.expect("flush refusal");
            })
            .await;
            let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into())
                .expect("loopback gateway");
            let cfg = GlobalConfig {
                gateway_transport: transport,
                ..GlobalConfig::default()
            };
            let (_source, mut cancel) = watch::channel(false);
            let error = client
                .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
                .await
                .expect_err("a refusal fails the attempt");
            let message: Value = serde_json::from_str(body).expect("body JSON");
            let said = message
                .pointer("/error/message")
                .or_else(|| message.get("message"))
                .and_then(Value::as_str)
                .expect("gateway message");
            assert_eq!(
                (
                    error.error.code(),
                    error.error.class(),
                    error.upstream_response_class,
                    error.retryable
                ),
                (code, class, Some(class), retryable),
                "{transport:?} {status} {body}: {}",
                error.error
            );
            assert!(error.error.to_string().contains(said), "{}", error.error);
            if retryable {
                assert_eq!(error.retry_after, Some(Duration::from_secs(7)));
            }
            stop.send(()).expect("stop");
        }
    }
}

/// GWA-ERR-03: `GET /v1/models` sits behind the same API key middleware (sub2api
/// server/routes/gateway.go:204, 227), so a key with no balance, a disabled key or group, or a
/// used-up key quota is refused there first, on every turn while the directory is not cached.
/// The refusal it names reaches the caller under the same code as on `/v1/responses`, with the
/// gateway's words; a 401/403 the table does not know stays NET-401.
#[tokio::test]
async fn a_refused_model_directory_reports_the_refusal_the_gateway_names() {
    let cases: [(&str, &str, &str, &str, ErrorClass); 5] = [
        (
            "403 Forbidden",
            r#"{"code":"INSUFFICIENT_BALANCE","message":"Insufficient account balance"}"#,
            "Insufficient account balance",
            "NET-055",
            ErrorClass::UserFixable,
        ),
        (
            "401 Unauthorized",
            r#"{"code":"API_KEY_DISABLED","message":"API key is disabled"}"#,
            "API key is disabled",
            "NET-052",
            ErrorClass::UserFixable,
        ),
        (
            // Not an OpenAI-compatible path, so the key quota is the flat code
            // (server/middleware/api_key_auth.go:317-324).
            "429 Too Many Requests",
            r#"{"code":"API_KEY_QUOTA_EXHAUSTED","message":"API key 额度已用完"}"#,
            "API key 额度已用完",
            "NET-059",
            ErrorClass::UserFixable,
        ),
        (
            "403 Forbidden",
            r#"{"code":"GROUP_DISABLED","message":"API Key 所属分组已停用"}"#,
            "API Key 所属分组已停用",
            "NET-064",
            ErrorClass::UserFixable,
        ),
        (
            "401 Unauthorized",
            r#"{"error":"unauthorized"}"#,
            "unauthorized",
            "NET-401",
            ErrorClass::UserFixable,
        ),
    ];
    for (status, body, said, code, class) in cases {
        let (port, stop) = spawn_mock_http_server(false, move |req, mut socket| async move {
            assert_eq!(
                (req.method.as_str(), req.path.as_str()),
                ("GET", "/v1/models")
            );
            write_response(&mut socket, status, "application/json", body).await;
        })
        .await;
        let client =
            HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback gateway");
        let cfg = GlobalConfig {
            gateway_transport: GatewayTransport::Http,
            ..GlobalConfig::default()
        };
        let (_source, mut cancel) = watch::channel(false);
        let error = client
            .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
            .await
            .expect_err("a refused directory fails the attempt");
        assert_eq!(
            (error.error.code(), error.error.class(), error.retryable),
            (code, class, false),
            "{status} {body}: {}",
            error.error
        );
        assert!(error.error.to_string().contains(said), "{}", error.error);
        stop.send(()).expect("stop");
    }
}

/// GWA-ERR-04: while a request waits for a user concurrency slot, the gateway keeps the stream
/// alive with SSE pings; a billing refusal after the wait then arrives as `response.failed`
/// with `error.code` = its error type (sub2api handler/openai_gateway_handler.go:613-643,
/// 4053-4075; handler/stream_error_event.go:60-80, 160-179). It gets the same code as the same
/// refusal before the stream, and is not re-sent (B7-01). Mid-stream `rate_limit_exceeded` is
/// also what an upstream 429 becomes (openai_gateway_handler.go:4022), and no Retry-After can
/// follow a started stream, so it keeps the generic transient classification.
#[tokio::test]
async fn a_refusal_sent_as_response_failed_after_pings_gets_its_own_code() {
    let cases: [(&str, &str, &str, ErrorClass); 3] = [
        (
            "billing_error",
            "Insufficient account balance",
            "NET-058",
            ErrorClass::UserFixable,
        ),
        (
            "model_not_found",
            "Model \"gpt-6.1-terra\" is not supported by any configured account in this group",
            "NET-061",
            ErrorClass::UserFixable,
        ),
        (
            "rate_limit_exceeded",
            "Upstream rate limit exceeded, please retry later",
            "NET-001",
            ErrorClass::Transient,
        ),
    ];
    for (label, said, code, class) in cases {
        let (port, stop) = spawn_mock_http_server(true, move |req, mut socket| async move {
            assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/v1/responses"));
            let failed = json!({
                "type": "response.failed",
                "sequence_number": 0,
                "response": {
                    "id": "resp_x", "object": "response", "created_at": 1, "model": TERRA,
                    "status": "failed", "output": [],
                    "error": {"code": label, "message": said}
                }
            });
            let wire = format!(": ping\n\n: ping\n\nevent: response.failed\ndata: {failed}\n\n");
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wire.len()
            );
            socket.write_all(head.as_bytes()).await.expect("head");
            socket.write_all(wire.as_bytes()).await.expect("stream");
            socket.flush().await.expect("flush");
        })
        .await;
        let client =
            HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback gateway");
        let cfg = GlobalConfig {
            gateway_transport: GatewayTransport::Http,
            ..GlobalConfig::default()
        };
        let (_source, mut cancel) = watch::channel(false);
        let error = client
            .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
            .await
            .expect_err("a failed response fails the attempt");
        assert_eq!(
            (
                error.error.code(),
                error.error.class(),
                error.upstream_response_class,
                error.retryable
            ),
            (code, class, Some(class), false),
            "{label}: {}",
            error.error
        );
        assert!(error.error.to_string().contains(said), "{}", error.error);
        stop.send(()).expect("stop");
    }
}
