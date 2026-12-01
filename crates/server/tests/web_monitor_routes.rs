use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::time::Duration;

use app::AppContext;
use kernel::{RunEvent, RunPhase, RunPhasePayload};
use serde_json::{json, Value};
use server::{resolve_dist_dir_with, start_server, start_server_with_context, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

struct RawHttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn send_raw_http(
    port: u16,
    method: &str,
    path: &str,
    host_header: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect to server");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    if let Some(host) = host_header {
        req.push_str(&format!("Host: {host}\r\n"));
    }
    req.push_str("Connection: close\r\n");
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut full_req = req.into_bytes();
    full_req.extend_from_slice(body_bytes);
    stream.write_all(&full_req).await.expect("write req");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read resp");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body_part) = text
        .split_once("\r\n\r\n")
        .expect("valid HTTP response with headers");
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse::<u16>()
        .expect("numeric status");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    RawHttpResponse {
        status,
        headers,
        body: body_part.to_string(),
    }
}

fn extract_cookie_pair(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .expect("cookie key=value")
        .trim()
        .to_string()
}

#[tokio::test]
async fn goal_p1_ipv6_origin_null_preview_access_code_unlock_and_spa_fallback() {
    let tmp = tempdir().expect("tempdir");
    let dist_dir = tmp.path().join("dist");
    fs::create_dir_all(&dist_dir).expect("mkdir dist");
    fs::write(dist_dir.join("index.html"), "<!doctype html><html><body>noexp-web</body></html>")
        .expect("write index.html");

    // 1. Verify dist dir resolution priority (`NOEXP_DIST_DIR` and exe-relative fallback).
    assert_eq!(
        resolve_dist_dir_with(Some(OsStr::new("/custom/dist")), None),
        std::path::PathBuf::from("/custom/dist")
    );
    let nested_exe = tmp.path().join("target").join("release").join("server");
    fs::create_dir_all(nested_exe.parent().expect("parent")).expect("mkdir exe");
    let resolved_rel = resolve_dist_dir_with(None, Some(&nested_exe));
    // If cwd has no `dist`, exe-relative probe finds `tmp/dist`.
    assert!(resolved_rel == dist_dir || resolved_rel == std::path::PathBuf::from("dist"));

    let srv = start_server(ServerConfig {
        db_path: tmp.path().join("noexp.db"),
        dist_dir: dist_dir.clone(),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = srv.port();
    let ipv6_host = format!("[::1]:{port}");
    let ipv6_origin = format!("http://[::1]:{port}");

    // 2. IPv6 `[::1]:<port>` Host + Origin is allowed.
    let ipv6_spa = send_raw_http(
        port,
        "GET",
        "/monitor/hotspots",
        Some(&ipv6_host),
        &[("Origin", &ipv6_origin)],
        None,
    )
    .await;
    assert_eq!(ipv6_spa.status, 200);
    assert!(ipv6_spa.body.contains("noexp-web"));
    assert!(ipv6_spa.headers.contains_key("content-security-policy"));

    // Unknown `/api/*` never falls back to SPA index.html (returns 404 JSON).
    let api_404 = send_raw_http(port, "GET", "/api/does-not-exist", Some(&ipv6_host), &[], None).await;
    assert_eq!(api_404.status, 404);
    assert!(api_404.body.contains("not_found"));

    // 3. `Origin: null` is permitted ONLY on `GET /__preview_sandbox` and REJECTED (403) on `/api/*`.
    let preview_ok = send_raw_http(
        port,
        "GET",
        "/__preview_sandbox",
        Some(&ipv6_host),
        &[("Origin", "null")],
        None,
    )
    .await;
    assert_eq!(preview_ok.status, 200);

    let api_null_origin = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&ipv6_host),
        &[("Origin", "null")],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(api_null_origin.status, 403);

    let monitor_null_origin = send_raw_http(
        port,
        "GET",
        "/api/monitor/summary",
        Some(&ipv6_host),
        &[("Origin", "null")],
        None,
    )
    .await;
    assert_eq!(monitor_null_origin.status, 403);

    // 4. Single-use bootstrap token succeeds once, then replay returns 401.
    let boot_body = json!({ "token": srv.bootstrap_token() }).to_string();
    let boot_ok = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&ipv6_host),
        &[("Origin", &ipv6_origin)],
        Some(&boot_body),
    )
    .await;
    assert_eq!(boot_ok.status, 200);

    let boot_replay = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&ipv6_host),
        &[("Origin", &ipv6_origin)],
        Some(&boot_body),
    )
    .await;
    assert_eq!(boot_replay.status, 401);

    // 5. Session-scoped manual unlock `access_code` works for unlocking multiple Web tabs!
    let code_body = json!({ "token": srv.access_code() }).to_string();
    let unlock1 = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&ipv6_host),
        &[("Origin", &ipv6_origin)],
        Some(&code_body),
    )
    .await;
    assert_eq!(unlock1.status, 200);
    let set_cookie = unlock1.headers.get("set-cookie").expect("set-cookie");
    assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Strict"));
    let parsed1: Value = serde_json::from_str(&unlock1.body).expect("json");
    assert!(parsed1["csrfToken"].as_str().is_some_and(|s| !s.is_empty()));

    let unlock2 = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&ipv6_host),
        &[("Origin", &ipv6_origin)],
        Some(&code_body),
    )
    .await;
    assert_eq!(unlock2.status, 200);

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn goal_p1_monitor_ingest_endpoints_csrf_protection_and_dashboard_aggregation() {
    let tmp = tempdir().expect("tempdir");
    let srv = start_server(ServerConfig {
        db_path: tmp.path().join("monitor.db"),
        dist_dir: tmp.path().join("dist"),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");

    let auth_resp = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&host),
        &[("Origin", &origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(auth_resp.status, 200);
    let cookie = extract_cookie_pair(auth_resp.headers.get("set-cookie").expect("set-cookie"));
    let csrf = serde_json::from_str::<Value>(&auth_resp.body).expect("json")["csrfToken"]
        .as_str()
        .expect("csrfToken")
        .to_string();

    // Missing CSRF header -> 403 Forbidden on monitor endpoints.
    let no_csrf = send_raw_http(
        port,
        "GET",
        "/api/monitor/summary",
        Some(&host),
        &[("Cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(no_csrf.status, 403);

    // 1. Ingest Tier 1 Stats telemetry batch with precise sourceFile + sourceLine.
    let telemetry_payload = json!({
        "schema": "noexp.telemetry.stats.v1",
        "mode": "stats",
        "appVersion": "0.1.0",
        "recordCount": 2,
        "records": [
            {
                "event": "run_completed",
                "phase": "completed",
                "turn": 1,
                "attempt": 1,
                "step": 2,
                "durationMs": 320,
                "tokens": 410,
                "appVersion": "0.1.0"
            },
            {
                "event": "run_failed",
                "phase": "failed",
                "turn": 1,
                "attempt": 2,
                "step": 1,
                "durationMs": 180,
                "tokens": 120,
                "errorCode": "NET-001",
                "sourceFile": "crates/core/src/run/streaming.rs",
                "sourceLine": 142,
                "modulePath": "core::run::streaming",
                "appVersion": "0.1.0"
            }
        ]
    });
    let ingest_tel = send_raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        Some(&host),
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", &csrf),
        ],
        Some(&telemetry_payload.to_string()),
    )
    .await;
    assert_eq!(ingest_tel.status, 200, "body: {}", ingest_tel.body);
    let tel_json: Value = serde_json::from_str(&ingest_tel.body).expect("tel json");
    assert_eq!(tel_json["accepted"], json!(2));

    // 2. Ingest sanitized feedback report containing raw secrets -> must be [REDACTED] before storage!
    let feedback_payload = json!({
        "title": "Gateway timeout with sk-secret999",
        "description": "Reproduced using Bearer tok-live-888 and api_key=my-raw-key",
        "errorCode": "NET-001",
        "sourceFile": "crates/core/src/run/streaming.rs",
        "sourceLine": 142,
        "modulePath": "core::run::streaming",
        "tags": ["gateway", "streaming"],
        "diagnosticsJson": "{\"code\":\"NET-001\",\"token\":\"secret-abc-123\"}"
    });
    let ingest_fb = send_raw_http(
        port,
        "POST",
        "/api/feedback/ingest",
        Some(&host),
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", &csrf),
        ],
        Some(&feedback_payload.to_string()),
    )
    .await;
    assert_eq!(ingest_fb.status, 200, "body: {}", ingest_fb.body);
    let fb_json: Value = serde_json::from_str(&ingest_fb.body).expect("fb json");
    assert_eq!(fb_json["errorCode"], json!("NET-001"));
    assert_eq!(fb_json["sourceLine"], json!(142));
    assert!(!ingest_fb.body.contains("sk-secret999"));
    assert!(!ingest_fb.body.contains("tok-live-888"));
    assert!(!ingest_fb.body.contains("my-raw-key"));
    assert!(!ingest_fb.body.contains("secret-abc-123"));
    assert!(ingest_fb.body.contains("[REDACTED]"));

    // 2b. Legacy static `X-Noexp-Reporter: rust-v1` header MUST be rejected (401) for BOTH
    //     browser requests (with Origin) AND non-browser requests (no Origin).
    let spoofed_browser_ingest = send_raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        Some(&host),
        &[("Origin", &origin), ("X-Noexp-Reporter", "rust-v1")],
        Some(&json!({ "event": "run_failed" }).to_string()),
    )
    .await;
    assert_eq!(spoofed_browser_ingest.status, 401);

    let legacy_static_ingest = send_raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        Some(&host),
        &[("X-Noexp-Reporter", "rust-v1")],
        Some(&json!({ "event": "run_failed" }).to_string()),
    )
    .await;
    assert_eq!(legacy_static_ingest.status, 401);

    // 2c. Per-process random `X-Noexp-Reporter-Token` (no Origin) succeeds against `/api/telemetry/ingest`
    let reporter_ingest = send_raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        Some(&host),
        &[("X-Noexp-Reporter-Token", srv.reporter_token())],
        Some(
            &json!({
                "records": [{
                    "event": "attempt_failed",
                    "errorCode": "NET-009",
                    "sourceFile": "crates/net/src/sse.rs",
                    "sourceLine": 142,
                    "modulePath": "net::sse",
                    "durationMs": 77,
                    "tokens": 0
                }]
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(
        reporter_ingest.status, 200,
        "per-process X-Noexp-Reporter-Token ingest failed: {}",
        reporter_ingest.body
    );

    // 3. Query `GET /api/monitor/summary?windowHours=24` using Bearer access_code AND assert both hotspots!
    let bearer_auth = format!("Bearer {}", srv.access_code());
    let summary_resp = send_raw_http(
        port,
        "GET",
        "/api/monitor/summary?windowHours=24",
        Some(&host),
        &[("Authorization", &bearer_auth)],
        None,
    )
    .await;
    assert_eq!(summary_resp.status, 200, "body: {}", summary_resp.body);
    let summary: Value = serde_json::from_str(&summary_resp.body).expect("summary json");
    assert!(summary["openFeedback"].as_u64().unwrap_or(0) >= 1);
    let recent_fb = summary["recentFeedback"]
        .as_array()
        .expect("recentFeedback array");
    assert!(recent_fb
        .iter()
        .any(|f| f["title"].as_str().is_some_and(|t| t.contains("Gateway timeout") && t.contains("[REDACTED]"))));
    let hotspots = summary["hotspots"].as_array().expect("hotspots array");
    assert!(
        hotspots.iter().any(|h| h["errorCode"] == "NET-001"
            && h["sourceFile"] == "crates/core/src/run/streaming.rs"
            && h["sourceLine"] == 142),
        "expected NET-001 hotspot in summary: {summary}"
    );
    assert!(
        hotspots.iter().any(|h| h["errorCode"] == "NET-009"
            && h["sourceFile"] == "crates/net/src/sse.rs"
            && h["sourceLine"] == 142),
        "expected flushed NET-009 [crates/net/src/sse.rs:142] hotspot in summary: {summary}"
    );

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn goal_p1_sse_events_emits_system_lagged_frame_on_broadcast_overflow() {
    let ctx = AppContext::open_in_memory().expect("in-memory ctx");
    let sink = ctx.broadcast_sink();
    let srv = start_server_with_context(ctx, std::path::PathBuf::from("dist"), 0, None)
        .await
        .expect("start server");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");

    let auth_resp = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&host),
        &[("Origin", &origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(auth_resp.status, 200);
    let cookie = extract_cookie_pair(auth_resp.headers.get("set-cookie").expect("set-cookie"));
    let csrf = serde_json::from_str::<Value>(&auth_resp.body).expect("json")["csrfToken"]
        .as_str()
        .expect("csrfToken")
        .to_string();

    // Open SSE connection and read up through `: connected`.
    let mut sse_stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect sse");
    let sse_req = format!(
        "GET /api/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\nX-Noexp-Csrf: {csrf}\r\n\r\n"
    );
    sse_stream.write_all(sse_req.as_bytes()).await.expect("write sse req");
    let mut reader = BufReader::new(sse_stream);

    // Drain HTTP response headers + initial `: connected` frame.
    let mut line = String::new();
    loop {
        line.clear();
        let n = tokio::time::timeout(Duration::from_secs(3), reader.read_line(&mut line))
            .await
            .expect("header timeout")
            .expect("read header");
        assert!(n > 0);
        if line.contains(": connected") {
            break;
        }
    }

    // Overflow the broadcast ring buffer synchronously so the SSE receiver hits `RecvError::Lagged(n)`.
    let overflow_count = (app::event_log::EVENT_BROADCAST_CAPACITY + 512) as u32;
    for i in 0..overflow_count {
        sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: format!("run-lag-{i}"),
            conversation_id: "conv-lag".to_string(),
            message_id: "msg-lag".to_string(),
            phase: RunPhase::Streaming,
            detail: Some(format!("tick-{i}")),
            seq: Some(u64::from(i) + 1),
            terminal: false,
        }));
    }

    // Read frames until we see the real `data: {"event":"system:lagged","payload":{"skipped":...}}` event!
    let mut saw_lagged = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        line.clear();
        let n = tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line))
            .await
            .expect("read sse timeout")
            .expect("read sse line");
        if n == 0 {
            break;
        }
        if let Some(json_str) = line.trim().strip_prefix("data: ") {
            if let Ok(val) = serde_json::from_str::<Value>(json_str) {
                if val["event"] == "system:lagged"
                    && val["payload"]["skipped"].as_u64().unwrap_or(0) > 0
                {
                    saw_lagged = true;
                    break;
                }
            }
        }
    }
    assert!(
        saw_lagged,
        "SSE stream must emit real system:lagged event frame on RecvError::Lagged"
    );

    srv.shutdown().await.expect("shutdown");
}
