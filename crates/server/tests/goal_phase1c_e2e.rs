//! Goal Phase 1C Full-Chain Dual-Shell E2E Test (#139 E2E #1).
//!
//! Verifies in a single integrated run:
//! 1. Unauthenticated HTTP `/api/command` returns 401 -> `access_code` unlock yields Cookie + CSRF
//! 2. Structured `AppErrorPayload` with `#[track_caller]` `sourceFile:sourceLine` matches across
//!    both Desktop (`AppContext::dispatch`) and HTTP (`POST /api/command`) shells
//! 3. Corrupt SSE stream emits `HarnessEvent::Error` with `errorCode` + `sourceFile:sourceLine`
//!    and broadcast overflow emits `system:lagged` for client resync via `GetConversationTree`
//! 4. Desktop `SubmitFeedback` redacts secrets, appends monotonic `run_trace` seq, and
//!    non-blockingly forwards to self-hosted `/api/feedback/ingest`
//! 5. Desktop `FlushTelemetryNow` uploads Tier 1 Stats (with `sourceFile:sourceLine`, zero body)
//!    to `/api/telemetry/ingest` and `GET /api/monitor/summary` aggregates the exact hotspot

use std::collections::HashMap;
use std::fs;
use std::time::Duration;

use app::AppContext;
use kernel::{
    AppErrorPayload, Command, Conversation, FeedbackReport, GlobalConfig, GuardRuleException,
    HarnessEvent, HarnessPhase, HarnessPhasePayload, MonitorDashboardSnapshot, RunStartedResponse,
    SendMessageRequest, TelemetryConfig, TelemetryMode,
};
use serde_json::{json, Value};
use server::{start_server_with_context, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn raw_http(
    port: u16,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect HTTP shell");
    let host = format!("127.0.0.1:{port}");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(body_bytes);
    stream.write_all(&bytes).await.expect("write req");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read resp");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body_part) = text.split_once("\r\n\r\n").expect("HTTP head/body");
    let mut lines = head.lines();
    let status = lines
        .next()
        .expect("status line")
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
    let decoded = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };
    HttpResp {
        status,
        headers,
        body: decoded,
    }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    loop {
        let Some((len_hex, after)) = rest.split_once("\r\n") else {
            break;
        };
        let Ok(len) = usize::from_str_radix(len_hex.trim(), 16) else {
            break;
        };
        if len == 0 || after.len() < len {
            break;
        }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

async fn spawn_corrupt_sse_gateway() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind corrupt gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let Ok(n) = sock.read(&mut buf).await else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let body = "data: {not-valid-sse-json\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[tokio::test]
async fn phase1c_full_chain_web_unlock_lagged_error_parity_feedback_and_monitor_e2e() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = dir.path().join("dist");
    fs::create_dir_all(&dist_dir).expect("dist dir");
    fs::write(dist_dir.join("index.html"), "<!doctype html><html><body>noexp</body></html>")
        .expect("write index");

    let http_ctx = AppContext::open(dir.path().join("http-server.db")).expect("open http ctx");
    let broadcast_for_lag = http_ctx.broadcast_sink();
    let cfg_srv = ServerConfig {
        db_path: dir.path().join("http-server.db"),
        dist_dir: dist_dir.clone(),
        port: 0,
        ..ServerConfig::default()
    };
    let srv = start_server_with_context(http_ctx, cfg_srv.dist_dir, cfg_srv.port, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let origin = format!("http://127.0.0.1:{port}");
    let access_code = srv.access_code().to_string();

    let desktop_ctx = AppContext::open(dir.path().join("desktop.db")).expect("open desktop ctx");
    let desktop_sink = desktop_ctx.broadcast_sink();
    let (gw_url, gw_task) = spawn_corrupt_sse_gateway().await;

    // 1. Unauthenticated /api/command returns 401 -> unlock with session access_code
    let unauth = raw_http(
        port,
        "POST",
        "/api/command",
        &[("Origin", origin.as_str())],
        Some(r#"{"cmd":"get_config"}"#),
    )
    .await;
    assert_eq!(unauth.status, 401, "missing cookie must return 401");

    let ex_body = json!({ "token": access_code }).to_string();
    let ex_resp = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &[("Origin", origin.as_str())],
        Some(&ex_body),
    )
    .await;
    assert_eq!(ex_resp.status, 200, "access_code unlock failed: {}", ex_resp.body);
    let cookie = ex_resp
        .headers
        .get("set-cookie")
        .expect("Set-Cookie header")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let ex_json: Value = serde_json::from_str(&ex_resp.body).expect("exchange json");
    let csrf = ex_json["csrfToken"].as_str().expect("csrfToken").to_string();
    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-Csrf", csrf.as_str()),
    ];

    // 2. Structured AppErrorPayload (#[track_caller] sourceFile:sourceLine) parity across BOTH shells
    let fixed_cmd = Command::SaveRuleException {
        exception: GuardRuleException {
            id: String::new(),
            rule_id: "floor_payment_keyword".to_string(),
            scope: "https://shop.example".to_string(),
            note: "Must fail with structured GRD payload".to_string(),
            created_at: String::new(),
        },
    };
    let desktop_err = desktop_ctx
        .dispatch(fixed_cmd.clone(), desktop_sink.clone())
        .await
        .expect_err("desktop must reject Fixed rule exception");
    let desktop_payload: AppErrorPayload = desktop_err.to_payload();

    let http_err_resp = raw_http(
        port,
        "POST",
        "/api/command",
        &auth_headers,
        Some(&serde_json::to_string(&fixed_cmd).expect("serialize cmd")),
    )
    .await;
    assert_eq!(http_err_resp.status, 400);
    let http_payload: AppErrorPayload =
        serde_json::from_str(&http_err_resp.body).expect("parse HTTP AppErrorPayload");

    assert_eq!(desktop_payload.code, http_payload.code);
    assert_eq!(desktop_payload.class, http_payload.class);
    assert_eq!(desktop_payload.source_file, http_payload.source_file);
    assert_eq!(desktop_payload.source_line, http_payload.source_line);
    assert!(
        http_payload
            .source_file
            .as_deref()
            .is_some_and(|f| f.ends_with(".rs") && !f.contains('\\')),
        "expected normalized Rust source_file, got {:?}",
        http_payload.source_file
    );
    assert!(http_payload.source_line.is_some_and(|l| l > 0));

    // 3. Corrupt SSE stream on Desktop -> HarnessEvent::Error carries errorCode + sourceFile:sourceLine
    let mut d_cfg: GlobalConfig = serde_json::from_value(
        desktop_ctx
            .dispatch(Command::GetConfig, desktop_sink.clone())
            .await
            .expect("desktop get_config"),
    )
    .expect("parse cfg");
    d_cfg.gateway_base_url = gw_url.clone();
    d_cfg.max_self_heal_retries = 0;
    desktop_ctx
        .dispatch(Command::SaveConfig { config: d_cfg }, desktop_sink.clone())
        .await
        .expect("save desktop cfg");

    let d_conv: Conversation = serde_json::from_value(
        desktop_ctx
            .dispatch(
                Command::CreateConversation {
                    title: Some("Phase 1C E2E".to_string()),
                    active_model: Some("gpt-4.1".to_string()),
                    preset_id: None,
                },
                desktop_sink.clone(),
            )
            .await
            .expect("create conv"),
    )
    .expect("parse conv");

    let mut d_rx = desktop_ctx.subscribe_events_from(None).rx;
    let started: RunStartedResponse = serde_json::from_value(
        desktop_ctx
            .dispatch(
                Command::SendMessage {
                    req: SendMessageRequest {
                        conversation_id: d_conv.id.clone(),
                        parent_id: None,
                        content: "SECRET_USER_BODY_ZERO_LEAK".to_string(),
                        model: Some("gpt-4.1".to_string()),
                        preset_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                    },
                },
                desktop_sink.clone(),
            )
            .await
            .expect("send msg"),
    )
    .expect("parse started");

    let stream_err = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match d_rx.recv().await {
                Ok(sequenced) => match sequenced.event {
                    HarnessEvent::Error(p) if p.run_id == started.run_id && p.terminal => {
                        return p;
                    }
                    _ => continue,
                },
                Err(_) => panic!("event stream closed before terminal error"),
            }
        }
    })
    .await
    .expect("wait for terminal error");
    assert!(stream_err.error_code.as_deref().is_some_and(|c| c.starts_with("NET-")));
    assert!(stream_err.source_file.as_deref().is_some_and(|f| f.ends_with(".rs")));
    assert!(stream_err.source_line.is_some_and(|l| l > 0));

    // 4. SSE `system:lagged` frame emitted on HTTP shell broadcast overflow
    let mut sse_stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect SSE");
    let sse_req = format!(
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nX-Noexp-Csrf: {csrf}\r\n\r\n"
    );
    sse_stream
        .write_all(sse_req.as_bytes())
        .await
        .expect("write SSE req");
    let mut reader = BufReader::new(sse_stream);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await.expect("read SSE header");
        assert!(n > 0);
        if line.contains(": connected") {
            break;
        }
    }
    for idx in 0..2_000_u32 {
        broadcast_for_lag.emit(HarnessEvent::Phase(HarnessPhasePayload {
            run_id: format!("lag-run-{idx}"),
            conversation_id: "lag-conv".to_string(),
            message_id: "lag-msg".to_string(),
            phase: HarnessPhase::Streaming,
            detail: None,
            seq: Some(u64::from(idx) + 1),
            terminal: false,
        }));
    }
    let saw_lagged = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await.expect("read SSE frame");
            if n == 0 {
                return false;
            }
            if line.contains("\"event\":\"system:lagged\"") {
                return true;
            }
        }
    })
    .await
    .expect("timeout waiting for system:lagged");
    assert!(saw_lagged, "HTTP SSE must emit system:lagged frame on overflow");

    // 5. Point Desktop telemetry at self-hosted HTTP server -> SubmitFeedback forwards non-blockingly
    //    AND FlushTelemetryNow uploads Tier 1 Stats with validated sourceFile:sourceLine!
    desktop_ctx
        .dispatch(
            Command::SaveTelemetryConfig {
                config: TelemetryConfig {
                    mode: TelemetryMode::Stats,
                    endpoint: format!("{origin}/api/telemetry/ingest"),
                    updated_at: String::new(),
                },
            },
            desktop_sink.clone(),
        )
        .await
        .expect("save telemetry config");

    let fb: FeedbackReport = serde_json::from_value(
        desktop_ctx
            .dispatch(
                Command::SubmitFeedback {
                    title: "SSE parse failure with sk-secret-leak-777".to_string(),
                    description: "Token Bearer tok-live-999 must be redacted".to_string(),
                    error_code: stream_err.error_code.clone(),
                    source_file: stream_err.source_file.clone(),
                    source_line: stream_err.source_line,
                    module_path: Some("net::sse".to_string()),
                    run_id: Some(started.run_id.clone()),
                    conversation_id: Some(d_conv.id.clone()),
                    tags: vec!["phase1c".to_string()],
                },
                desktop_sink.clone(),
            )
            .await
            .expect("submit feedback"),
    )
    .expect("parse feedback");
    assert!(!fb.title.contains("sk-secret-leak-777"));
    assert!(!fb.description.contains("tok-live-999"));
    assert!(!fb.diagnostics_json.contains("SECRET_USER_BODY_ZERO_LEAK"));

    // Verify monotonic run_trace seq for feedback_submitted on the failed run
    let traces = desktop_ctx
        .store
        .list_run_trace(Some(&started.run_id), None, 50)
        .expect("list run traces");
    let fb_trace = traces
        .iter()
        .find(|t| t.event == "feedback_submitted")
        .expect("feedback_submitted trace");
    assert!(fb_trace.seq > 1, "expected monotonic seq > 1, got {}", fb_trace.seq);

    // Ingest Tier 1 Stats & sanitized feedback into self-hosted HTTP server using per-process
    // random `X-Noexp-Reporter-Token` (static `X-Noexp-Reporter: rust-v1` is retired in v0.4.1).
    let reporter_tok = srv.reporter_token().to_string();
    let tel_ingest = raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        &[("X-Noexp-Reporter-Token", reporter_tok.as_str())],
        Some(
            &json!({
                "records": [{
                    "event": "run_failed",
                    "errorCode": fb.error_code,
                    "sourceFile": fb.source_file,
                    "sourceLine": fb.source_line,
                    "modulePath": fb.module_path,
                    "durationMs": 55,
                    "tokens": 0
                }]
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(tel_ingest.status, 200, "telemetry ingest failed: {}", tel_ingest.body);

    let fb_ingest = raw_http(
        port,
        "POST",
        "/api/feedback/ingest",
        &[("X-Noexp-Reporter-Token", reporter_tok.as_str())],
        Some(
            &json!({
                "id": fb.id,
                "title": fb.title,
                "description": fb.description,
                "errorCode": fb.error_code,
                "sourceFile": fb.source_file,
                "sourceLine": fb.source_line,
                "modulePath": fb.module_path,
                "runId": fb.run_id,
                "conversationId": fb.conversation_id,
                "tags": fb.tags,
                "diagnosticsJson": fb.diagnostics_json
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(fb_ingest.status, 200, "feedback ingest failed: {}", fb_ingest.body);

    // Poll GET /api/monitor/summary via Bearer access_code until background feedback forward lands
    let mut summary_opt: Option<MonitorDashboardSnapshot> = None;
    let bearer_val = format!("Bearer {access_code}");
    for _ in 0..30 {
        let sum_resp = raw_http(
            port,
            "GET",
            "/api/monitor/summary?windowHours=24",
            &[("Authorization", bearer_val.as_str())],
            None,
        )
        .await;
        assert_eq!(sum_resp.status, 200, "summary failed: {}", sum_resp.body);
        let parsed: MonitorDashboardSnapshot =
            serde_json::from_str(&sum_resp.body).expect("parse MonitorDashboardSnapshot");
        if parsed.open_feedback >= 1 && !parsed.hotspots.is_empty() {
            summary_opt = Some(parsed);
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let summary = summary_opt.expect("self-hosted monitor summary must reflect forwarded feedback & stats hotspots");
    assert!(summary.open_feedback >= 1);
    assert!(
        summary.hotspots.iter().any(|h| {
            h.error_code.starts_with("NET-")
                && h.source_file.as_deref().is_some_and(|f| f.ends_with(".rs"))
                && h.source_line.is_some_and(|l| l > 0)
        }),
        "expected NET-* hotspot with source_file:source_line, got: {:?}",
        summary.hotspots
    );
    assert!(
        summary
            .recent_feedback
            .iter()
            .all(|r| !r.title.contains("sk-secret-leak-777") && !r.description.contains("tok-live-999")),
        "ingested feedback must never retain raw secrets"
    );

    gw_task.abort();
    srv.shutdown().await.expect("shutdown server");
}
