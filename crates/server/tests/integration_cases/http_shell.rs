//! 职责：`crates/server` 集成测试用例模块 `http_shell`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use std::collections::HashMap;
use std::fs;
use std::time::Duration;

use crate::responses;
#[allow(dead_code)] // each binary uses a subset of the shared fixture
use crate::support;
use app::InstanceLock;
use base64::Engine;
use kernel::{AppError, RunEvent, RunPhase};
use serde_json::{json, Value};
use server::{start_server, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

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

    // Handle chunked transfer encoding if present on short responses.
    let decoded_body = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };

    RawHttpResponse {
        status,
        headers,
        body: decoded_body,
    }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    loop {
        let Some((len_hex, after_len)) = rest.split_once("\r\n") else {
            break;
        };
        let Ok(len) = usize::from_str_radix(len_hex.trim(), 16) else {
            break;
        };
        if len == 0 {
            break;
        }
        if after_len.len() < len {
            out.push_str(after_len);
            break;
        }
        out.push_str(&after_len[..len]);
        rest = after_len[len..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

fn extract_session_cookie_pair(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .expect("cookie name=value")
        .trim()
        .to_string()
}

/// Opens a session the way the Web shell does: the server issues one without a code (ADR-011).
async fn open_session(port: u16) -> (String, String) {
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");
    let resp = send_raw_http(
        port,
        "GET",
        "/api/auth/session",
        Some(&host),
        &[("Origin", &origin)],
        None,
    )
    .await;
    assert_eq!(resp.status, 200, "session issue failed: {}", resp.body);
    let set_cookie = resp
        .headers
        .get("set-cookie")
        .expect("Set-Cookie header required");
    assert!(set_cookie.starts_with(&format!("noexp_session_{port}=")));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    assert!(set_cookie.contains("Path=/"));

    let parsed: Value = serde_json::from_str(&resp.body).expect("json body");
    let csrf = parsed["csrfToken"]
        .as_str()
        .expect("csrfToken field")
        .to_string();
    (extract_session_cookie_pair(set_cookie), csrf)
}

#[tokio::test]
async fn host_and_origin_allowlist_rejects_forged_headers() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = dir.path().join("dist");
    fs::create_dir_all(&dist_dir).expect("dist dir");
    fs::write(
        dist_dir.join("index.html"),
        "<!doctype html><html><body>ok</body></html>",
    )
    .expect("write index");

    let srv = start_server(ServerConfig {
        db_path: dir.path().join("test.db"),
        dist_dir,
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = srv.port();
    let valid_host = format!("127.0.0.1:{port}");

    // 1. Forged Host (DNS rebinding attempt) must be rejected with 403.
    let bad_host = send_raw_http(port, "GET", "/", Some("evil.attacker.com"), &[], None).await;
    assert_eq!(bad_host.status, 403);

    // 2. Wrong loopback port in Host must be rejected with 403.
    let wrong_port_host = send_raw_http(
        port,
        "GET",
        "/",
        Some(&format!("127.0.0.1:{}", port.wrapping_add(1))),
        &[],
        None,
    )
    .await;
    assert_eq!(wrong_port_host.status, 403);

    // 3. Forged Origin from external web page must be rejected with 403.
    let bad_origin = send_raw_http(
        port,
        "GET",
        "/api/auth/session",
        Some(&valid_host),
        &[("Origin", "https://evil.example")],
        None,
    )
    .await;
    assert_eq!(bad_origin.status, 403);

    // 4. Null Origin (e.g. from sandboxed iframe) must be rejected with 403.
    let null_origin = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&valid_host),
        &[("Origin", "null")],
        Some(r#"{"cmd":"list_models"}"#),
    )
    .await;
    assert_eq!(null_origin.status, 403);

    // 5. Valid localhost:<port> Host + Origin passes middleware and, with no cookie, is issued a
    //    session (ADR-011: no access code).
    let ok_origin = send_raw_http(
        port,
        "GET",
        "/api/auth/session",
        Some(&format!("localhost:{port}")),
        &[("Origin", &format!("http://localhost:{port}"))],
        None,
    )
    .await;
    assert_eq!(ok_origin.status, 200, "{}", ok_origin.body);
    assert!(
        ok_origin.headers.contains_key("set-cookie"),
        "a new session cookie is issued"
    );

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn auth_session_issued_without_code_rejects_bad_csrf_and_recovers_on_refresh() {
    let dir = tempdir().expect("tempdir");
    let srv = start_server(ServerConfig {
        db_path: dir.path().join("auth.db"),
        dist_dir: dir.path().join("dist"),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");

    // 1. Unauthenticated requests to /api/command and /api/events are rejected with 401.
    let unauth_cmd = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &[("Origin", &origin)],
        Some(r#"{"cmd":"list_models"}"#),
    )
    .await;
    assert_eq!(unauth_cmd.status, 401);

    let unauth_events = send_raw_http(
        port,
        "GET",
        "/api/events",
        Some(&host),
        &[("Origin", &origin)],
        None,
    )
    .await;
    assert_eq!(unauth_events.status, 401);

    // 2. ADR-011: opening the session endpoint issues an HttpOnly SameSite=Strict cookie + CSRF
    //    without any token or access code, and the removed exchange endpoint is gone.
    let (cookie, csrf) = open_session(port).await;
    let removed = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        Some(&host),
        &[("Origin", &origin)],
        Some(r#"{"token":"anything"}"#),
    )
    .await;
    assert_ne!(
        removed.status, 200,
        "the token exchange endpoint no longer exists"
    );

    // 3. Missing or wrong X-Noexp-Csrf header with valid cookie is rejected with 403 on command & events.
    let missing_csrf = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &[("Origin", &origin), ("Cookie", &cookie)],
        Some(r#"{"cmd":"list_models"}"#),
    )
    .await;
    assert_eq!(missing_csrf.status, 403);

    let wrong_csrf = send_raw_http(
        port,
        "GET",
        "/api/events",
        Some(&host),
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", "wrong-csrf"),
        ],
        None,
    )
    .await;
    assert_eq!(wrong_csrf.status, 403);

    // 4. Simulated page refresh: GET /api/auth/session recovers the exact same CSRF token via cookie.
    let recovered = send_raw_http(
        port,
        "GET",
        "/api/auth/session",
        Some(&host),
        &[("Cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(recovered.status, 200);
    let recovered_json: Value = serde_json::from_str(&recovered.body).expect("session json");
    assert_eq!(recovered_json["csrfToken"].as_str(), Some(csrf.as_str()));

    // 5. Authenticated POST /api/command with cookie + recovered CSRF succeeds.
    let ok_cmd = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", &csrf),
        ],
        Some(r#"{"cmd":"list_models"}"#),
    )
    .await;
    assert_eq!(ok_cmd.status, 200, "list_models failed: {}", ok_cmd.body);
    let models: Value = serde_json::from_str(&ok_cmd.body).expect("models array");
    assert_eq!(
        models,
        json!([]),
        "unconfigured gateway must return empty model list rather than static defaults"
    );

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn preview_sandbox_and_static_dist_serving_enforce_csp_and_path_safety() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = dir.path().join("dist");
    fs::create_dir_all(&dist_dir).expect("dist dir");
    fs::write(
        dist_dir.join("index.html"),
        include_str!("../../../../index.html"),
    )
    .expect("index.html");
    fs::write(dir.path().join("secret.txt"), "outside-dist").expect("secret outside dist");

    let srv = start_server(ServerConfig {
        db_path: dir.path().join("static.db"),
        dist_dir,
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");

    // 1. /__preview_sandbox serves strict sandbox CSP without allow-same-origin.
    let sandbox = send_raw_http(port, "GET", "/__preview_sandbox", Some(&host), &[], None).await;
    assert_eq!(sandbox.status, 200);
    let csp = sandbox
        .headers
        .get("content-security-policy")
        .expect("sandbox CSP header");
    assert!(csp.contains("sandbox allow-scripts"));
    assert!(!csp.contains("allow-same-origin"));
    assert!(csp.contains("connect-src 'none'"));
    assert!(sandbox.body.contains("noexp-preview-render"));

    // 2. Root serves dist/index.html with strict app CSP.
    let index = send_raw_http(port, "GET", "/", Some(&host), &[], None).await;
    assert_eq!(index.status, 200);
    assert!(index.body.contains("id=\"root\""));
    let app_csp = index
        .headers
        .get("content-security-policy")
        .expect("app CSP header");
    assert!(app_csp.contains("default-src 'self'"));
    let script = index
        .body
        .split_once("<script>")
        .expect("pre-paint script")
        .1
        .split_once("</script>")
        .expect("script end")
        .0;
    let script_digest = kernel::sha256_hex(script.as_bytes());
    let csp_digest = app_csp
        .split_whitespace()
        .find_map(|token| {
            token
                .strip_prefix("'sha256-")
                .and_then(|value| value.strip_suffix("';"))
        })
        .expect("script digest in response CSP");
    let digest_bytes = base64::engine::general_purpose::STANDARD
        .decode(csp_digest)
        .expect("valid CSP digest");
    let csp_hex: String = digest_bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        csp_hex, script_digest,
        "served CSP must authorize the real pre-paint script"
    );
    let frame_src = app_csp
        .split(';')
        .map(str::trim)
        .find(|d| d.starts_with("frame-src "))
        .expect("frame-src directive in app CSP");
    let frame_sources: Vec<&str> = frame_src.split_whitespace().skip(1).collect();
    for loopback in ["http://127.0.0.1:*", "http://localhost:*"] {
        assert!(
            frame_sources.contains(&loopback),
            "app CSP frame-src must allow local web servers ({loopback}); got: {frame_src}"
        );
    }
    assert!(
        !frame_src.contains("https:") && !frame_src.contains(" http://*"),
        "app CSP frame-src must keep external hosts blocked; got: {frame_src}"
    );

    // 3. Path traversal outside dist/ is rejected.
    let traversal = send_raw_http(port, "GET", "/../secret.txt", Some(&host), &[], None).await;
    assert!(
        traversal.status == 400 || traversal.status == 403 || traversal.status == 404,
        "unexpected traversal status: {}",
        traversal.status
    );
    assert!(!traversal.body.contains("outside-dist"));

    // 4. Unknown /api/* route returns 404 JSON (no proxy endpoint, no SPA fallback).
    let unknown_api =
        send_raw_http(port, "GET", "/api/gateway-proxy", Some(&host), &[], None).await;
    assert_eq!(unknown_api.status, 404);

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn dual_instance_lock_blocks_second_shell_until_first_exits() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("shared.db");

    let first = start_server(ServerConfig {
        db_path: db_path.clone(),
        dist_dir: dir.path().join("dist"),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("first server should start");

    // Second HTTP server targeting the same DB must fail immediately.
    let second_err = match start_server(ServerConfig {
        db_path: db_path.clone(),
        dist_dir: dir.path().join("dist"),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    {
        Ok(_) => panic!("second server must fail due to single-instance lock"),
        Err(err) => err,
    };
    assert!(
        matches!(second_err, AppError::Storage(ref msg) if msg.contains("already running")),
        "unexpected second server error: {second_err:?}"
    );

    // Desktop shell attempting to lock the same data directory must also fail immediately.
    let desktop_err = InstanceLock::acquire_in_dir(dir.path())
        .expect_err("desktop shell lock on same dir must fail");
    assert!(matches!(desktop_err, AppError::Storage(ref msg) if msg.contains("already running")));

    first.shutdown().await.expect("shutdown first");

    // After first server stops, a new shell can acquire the lock and start cleanly.
    let third = start_server(ServerConfig {
        db_path,
        dist_dir: dir.path().join("dist"),
        port: 0,
        ..ServerConfig::default()
    })
    .await
    .expect("third server should start after first shuts down");
    third.shutdown().await.expect("shutdown third");
}

#[tokio::test]
async fn http_shell_e2e_conversation_with_responses_peer_and_event_stream() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let gw_task = tokio::spawn(async move {
        let frames = responses::streamed(
            "http",
            "HTTP shell plan",
            &["Hello from ", "noexp HTTP shell!"],
            Some(json!({"input_tokens":20,"output_tokens":8,"total_tokens":28})),
        );
        let received = responses::serve(&listener, "200 OK", "text/event-stream", &frames).await;
        assert!(received.has_bearer);
        assert_eq!(received.body["model"], kernel::DEFAULT_MODEL_ID);
    });

    let dir = tempdir().expect("tempdir");
    let srv = server::start_server_with_context(
        support::open(dir.path(), address),
        dir.path().join("dist"),
        0,
        None,
    )
    .await
    .expect("start HTTP shell");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");
    let (cookie, csrf) = open_session(port).await;

    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-Csrf", csrf.as_str()),
    ];

    // 3. Save the fixed NOEXP configuration through the real HTTP shell.
    let save_cfg_body = json!({
        "cmd": "save_config",
        "args": {
            "config": {
                "gatewayBaseUrl": kernel::DEFAULT_GATEWAY_URL,
                "gatewayTransport": "http",
                "apiKey": "sk-http-shell-e2e",
                "globalUserRules": "Be concise.",
                "defaultModel": kernel::DEFAULT_MODEL_ID,
                "maxSelfHealRetries": 1
            }
        }
    })
    .to_string();
    let cfg_resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &auth_headers,
        Some(&save_cfg_body),
    )
    .await;
    assert_eq!(
        cfg_resp.status, 200,
        "save_config failed: {}",
        cfg_resp.body
    );
    let saved_cfg_json: Value = serde_json::from_str(&cfg_resp.body).expect("saved cfg json");
    assert_eq!(saved_cfg_json["apiKey"].as_str(), Some(""));
    assert_eq!(saved_cfg_json["hasApiKey"].as_bool(), Some(true));
    assert_eq!(saved_cfg_json["apiKeyHint"].as_str(), Some("sk-...-e2e"));
    // ACCT-BAL-01: no stored balance travels with the configuration.
    assert!(
        saved_cfg_json.get("balanceUsd").is_none(),
        "{saved_cfg_json}"
    );

    // 4. Create conversation via POST /api/command.
    let create_conv_body = json!({
        "cmd": "create_conversation",
        "args": {
            "title": "HTTP E2E",
            "activeModel": kernel::DEFAULT_MODEL_ID,
            "skillId": null
        }
    })
    .to_string();
    let conv_resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &auth_headers,
        Some(&create_conv_body),
    )
    .await;
    assert_eq!(
        conv_resp.status, 200,
        "create_conversation failed: {}",
        conv_resp.body
    );
    let conv_json: Value = serde_json::from_str(&conv_resp.body).expect("conv json");
    let conv_id = conv_json["id"]
        .as_str()
        .expect("conversation id")
        .to_string();

    // 5. Open GET /api/events stream before sending message.
    let mut ev_stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect events");
    let ev_req = format!(
        "GET /api/events HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nX-Noexp-Csrf: {csrf}\r\n\r\n"
    );
    ev_stream
        .write_all(ev_req.as_bytes())
        .await
        .expect("write events req");

    let mut reader = BufReader::new(ev_stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .await
        .expect("events status line");
    assert!(
        status_line.contains("200 OK"),
        "expected 200 OK on /api/events, got: {status_line}"
    );
    loop {
        let mut hdr = String::new();
        reader.read_line(&mut hdr).await.expect("read hdr");
        if hdr == "\r\n" || hdr.is_empty() {
            break;
        }
    }

    // Read until the initial `: connected` frame arrives so subscription is live.
    let connected_ok = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).await.expect("read connected");
            if n == 0 {
                return false;
            }
            if line.contains(": connected") {
                return true;
            }
        }
    })
    .await
    .expect("timeout waiting for : connected");
    assert!(connected_ok, "expected : connected frame on /api/events");

    // 6. Send message via POST /api/command.
    let send_body = json!({
        "cmd": "send_message",
        "args": {
            "req": {
                "conversationId": conv_id,
                "parentId": null,
                "content": "Say hello",
                "model": kernel::DEFAULT_MODEL_ID,
                "skillId": null,
                "attachments": [],
                "enableThinking": false,
                "enableBrowser": false
            }
        }
    })
    .to_string();
    let send_resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &auth_headers,
        Some(&send_body),
    )
    .await;
    assert_eq!(
        send_resp.status, 200,
        "send_message failed: {}",
        send_resp.body
    );
    let started: Value = serde_json::from_str(&send_resp.body).expect("run started json");
    let run_id = started["runId"].as_str().expect("runId").to_string();

    // 7. Collect streamed RunEvent frames until harness:done.
    let mut events = Vec::<RunEvent>::new();
    let mut saw_done = false;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !saw_done {
            let mut line = String::new();
            let n = reader.read_line(&mut line).await.expect("read sse line");
            if n == 0 {
                break;
            }
            let trimmed = line.trim();
            if let Some(json_payload) = trimmed.strip_prefix("data: ") {
                let ev: RunEvent = serde_json::from_str(json_payload).expect("parse RunEvent");
                if matches!(&ev, RunEvent::Done(p) if p.run_id == run_id) {
                    saw_done = true;
                }
                events.push(ev);
            }
        }
    })
    .await
    .expect("timeout waiting for harness:done over /api/events");

    gw_task.await.expect("Responses peer");
    assert!(saw_done, "must receive harness:done over /api/events");

    let combined_reasoning: String = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::Reasoning(p) if p.run_id == run_id => Some(p.delta.as_str()),
            _ => None,
        })
        .collect();
    let combined_delta: String = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::Delta(p) if p.run_id == run_id => Some(p.delta.as_str()),
            _ => None,
        })
        .collect();
    let completed_phase = events.iter().any(|e| {
        matches!(
            e,
            RunEvent::Phase(p) if p.run_id == run_id && p.phase == RunPhase::Completed
        )
    });

    assert_eq!(combined_reasoning, "HTTP shell plan");
    assert_eq!(combined_delta, "Hello from noexp HTTP shell!");
    assert!(completed_phase);

    // 8. Verify assistant reply persisted in SQLite via get_conversation_tree.
    let tree_body = json!({
        "cmd": "get_conversation_tree",
        "args": { "conversationId": conv_id }
    })
    .to_string();
    let tree_resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &auth_headers,
        Some(&tree_body),
    )
    .await;
    assert_eq!(tree_resp.status, 200);
    let tree_json: Value = serde_json::from_str(&tree_resp.body).expect("tree json");
    let active_path = tree_json["activePath"]
        .as_array()
        .expect("activePath array");
    assert_eq!(active_path.len(), 2);
    assert_eq!(
        active_path[1]["content"].as_str(),
        Some("Hello from noexp HTTP shell!")
    );

    // Clean up test API key from host keychain/fallback before shutting down.
    let clear_cfg_body = json!({
        "cmd": "save_config",
        "args": {
            "config": {
                "gatewayBaseUrl": kernel::DEFAULT_GATEWAY_URL,
                "gatewayTransport": "http",
                "apiKey": "",
                "hasApiKey": false,
                "globalUserRules": "Be concise.",
                "defaultModel": kernel::DEFAULT_MODEL_ID,
                "maxSelfHealRetries": 1
            }
        }
    })
    .to_string();
    let clear_resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        Some(&host),
        &auth_headers,
        Some(&clear_cfg_body),
    )
    .await;
    assert_eq!(clear_resp.status, 200);

    srv.shutdown().await.expect("shutdown");
}
