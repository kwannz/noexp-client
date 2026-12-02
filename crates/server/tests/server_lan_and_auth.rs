//! v0.4.1 HTTP Server Hardening & Local+LAN Dual-Mode Tests
//! (`crates/server/tests/v041_server_lan_and_auth.rs`):
//! 1. Explicit LAN dual-mode (`0.0.0.0`): both `127.0.0.1` and configured LAN host succeed
//!    while forged `Host` and cross-site `Origin` still return `403 Forbidden`.
//! 2. Ingest auth hardening: legacy static `X-Noexp-Reporter: rust-v1` returns `401`, while
//!    per-process random `X-Noexp-Reporter-Token` succeeds (`200`) for non-browser calls and
//!    is rejected (`401`) if combined with a browser `Origin` without session+CSRF.
//! 3. `AuthManager` session cap eviction, TTL expiry, `POST /api/auth/logout` revocation,
//!    and `access_code` rate limiting (`429 Too Many Requests`).

use std::collections::HashMap;
use std::fs;
use std::time::Duration;

use app::AppContext;
use serde_json::{json, Value};
use server::auth::AuthManager;
use server::{start_server_with_auth, start_server_with_context_and_config, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn raw_http(
    port: u16,
    method: &str,
    path: &str,
    host_header: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect HTTP shell");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body_bytes.len()
        ));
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
    let (head, body_part) = text.split_once("\r\n\r\n").expect("head/body");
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
    HttpResp {
        status,
        headers,
        body: body_part.to_string(),
    }
}

#[tokio::test]
async fn lan_dual_mode_allows_loopback_and_lan_host_while_rejecting_forged_host_and_origin() {
    let dir = tempdir().expect("tempdir");
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).expect("dist");
    fs::write(dist.join("index.html"), "<!doctype html><html><body>noexp</body></html>")
        .expect("index.html");

    let ctx = AppContext::open(dir.path().join("lan.db")).expect("ctx");
    let cfg = ServerConfig {
        db_path: dir.path().join("lan.db"),
        dist_dir: dist,
        port: 0,
        allowed_hosts: vec!["192.168.110.50".to_string()],
        ..ServerConfig::default()
    }
    .enable_lan();

    let srv = start_server_with_context_and_config(ctx, cfg, None)
        .await
        .expect("start LAN server");
    assert!(srv.lan_enabled());
    assert!(
        srv.addr().ip().is_unspecified(),
        "LAN mode must bind 0.0.0.0, got {}",
        srv.addr()
    );
    let port = srv.port();

    // 1. Localhost loopback Host + Origin works
    let local_host = format!("127.0.0.1:{port}");
    let local_origin = format!("http://{local_host}");
    let local_resp = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &local_host,
        &[("Origin", &local_origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(local_resp.status, 200, "loopback unlock failed: {}", local_resp.body);

    // 2. Configured LAN Host + Origin ALSO works simultaneously
    let lan_host = format!("192.168.110.50:{port}");
    let lan_origin = format!("http://{lan_host}");
    let lan_resp = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &lan_host,
        &[("Origin", &lan_origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(lan_resp.status, 200, "LAN unlock failed: {}", lan_resp.body);

    // 3. Forged Host is rejected with 403
    let forged_host = raw_http(
        port,
        "GET",
        "/",
        &format!("evil.example:{port}"),
        &[],
        None,
    )
    .await;
    assert_eq!(forged_host.status, 403);

    // 4. Cross-site Origin is rejected with 403 even on allowed LAN Host
    let cross_origin = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &lan_host,
        &[("Origin", "http://evil.example")],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(cross_origin.status, 403);

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn reporter_token_logout_ttl_session_cap_and_rate_limit_work_end_to_end() {
    // Unit-level verification of session cap & TTL expiry
    let (bounded_auth, _boot) = AuthManager::with_limits(
        Duration::from_millis(60),
        2,
        5,
        Duration::from_secs(60),
        "fixed-reporter-secret",
    );
    let (s1, _) = bounded_auth
        .exchange_bootstrap(bounded_auth.access_code())
        .expect("lock")
        .expect("s1");
    std::thread::sleep(Duration::from_millis(5));
    let (s2, _) = bounded_auth
        .exchange_bootstrap(bounded_auth.access_code())
        .expect("lock")
        .expect("s2");
    std::thread::sleep(Duration::from_millis(5));
    let (s3, _) = bounded_auth
        .exchange_bootstrap(bounded_auth.access_code())
        .expect("lock")
        .expect("s3");
    assert_eq!(bounded_auth.active_session_count(), 2);
    assert!(
        bounded_auth.lookup_session_csrf(&s1).expect("s1").is_none(),
        "oldest session must be evicted once max_sessions=2 is exceeded"
    );
    assert!(bounded_auth.lookup_session_csrf(&s2).expect("s2").is_some());
    assert!(bounded_auth.lookup_session_csrf(&s3).expect("s3").is_some());

    tokio::time::sleep(Duration::from_millis(75)).await;
    assert!(
        bounded_auth.lookup_session_csrf(&s3).expect("s3 ttl").is_none(),
        "session must expire after TTL"
    );

    // End-to-end HTTP test for reporter token, logout, and rate limiting
    let dir = tempdir().expect("tempdir");
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).expect("dist");
    fs::write(dist.join("index.html"), "<!doctype html><html></html>").expect("index");
    let ctx = AppContext::open(dir.path().join("auth_hardening.db")).expect("ctx");
    let cfg = ServerConfig {
        db_path: dir.path().join("auth_hardening.db"),
        dist_dir: dist,
        port: 0,
        ..ServerConfig::default()
    };
    let (auth, bootstrap) = AuthManager::with_limits(
        Duration::from_secs(300),
        8,
        3,
        Duration::from_secs(60),
        "proc-random-reporter-token-0123456789abcdef",
    );
    let srv = start_server_with_auth(ctx, cfg, auth, bootstrap, None)
        .await
        .expect("start server");
    let port = srv.port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");

    // 1. Legacy static header is rejected (401); per-process random token succeeds (200)
    let legacy_res = raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        &host,
        &[("X-Noexp-Reporter", "rust-v1")],
        Some(&json!({ "event": "run_completed" }).to_string()),
    )
    .await;
    assert_eq!(legacy_res.status, 401);

    let wrong_tok = raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        &host,
        &[("X-Noexp-Reporter-Token", "wrong-token")],
        Some(&json!({ "event": "run_completed" }).to_string()),
    )
    .await;
    assert_eq!(wrong_tok.status, 401);

    let good_tok = raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        &host,
        &[("X-Noexp-Reporter-Token", srv.reporter_token())],
        Some(&json!({ "event": "run_completed" }).to_string()),
    )
    .await;
    assert_eq!(good_tok.status, 200, "body: {}", good_tok.body);

    let fb_tok = raw_http(
        port,
        "POST",
        "/api/feedback/ingest",
        &host,
        &[("X-Noexp-Reporter-Token", srv.reporter_token())],
        Some(&json!({ "title": "Reporter token feedback" }).to_string()),
    )
    .await;
    assert_eq!(fb_tok.status, 200, "body: {}", fb_tok.body);

    // Browser request with Origin + reporter token still requires session+CSRF
    let browser_spoof = raw_http(
        port,
        "POST",
        "/api/telemetry/ingest",
        &host,
        &[
            ("Origin", &origin),
            ("X-Noexp-Reporter-Token", srv.reporter_token()),
        ],
        Some(&json!({ "event": "run_completed" }).to_string()),
    )
    .await;
    assert_eq!(browser_spoof.status, 401);

    // 2. Unlock -> verify session -> POST /api/auth/logout -> old session rejected (401)
    let ex = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &host,
        &[("Origin", &origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(ex.status, 200);
    let cookie = ex
        .headers
        .get("set-cookie")
        .expect("set-cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let ex_json: Value = serde_json::from_str(&ex.body).expect("json");
    let csrf = ex_json["csrfToken"].as_str().expect("csrfToken").to_string();

    let logout = raw_http(
        port,
        "POST",
        "/api/auth/logout",
        &host,
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", &csrf),
        ],
        None,
    )
    .await;
    assert_eq!(logout.status, 200);
    assert!(logout
        .headers
        .get("set-cookie")
        .is_some_and(|v| v.contains("Max-Age=0")));

    let after_logout = raw_http(
        port,
        "GET",
        "/api/auth/session",
        &host,
        &[("Origin", &origin), ("Cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(after_logout.status, 401);

    // 3. Rate limit on failed unlock attempts: 3 bad attempts -> 401, 4th -> 429 Too Many Requests
    for _ in 0..3 {
        let bad = raw_http(
            port,
            "POST",
            "/api/auth/exchange",
            &host,
            &[("Origin", &origin)],
            Some(&json!({ "token": "wrong-access-code" }).to_string()),
        )
        .await;
        assert_eq!(bad.status, 401);
    }
    let limited = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &host,
        &[("Origin", &origin)],
        Some(&json!({ "token": srv.access_code() }).to_string()),
    )
    .await;
    assert_eq!(limited.status, 429, "expected 429 Too Many Requests: {}", limited.body);

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn serving_a_native_context_is_rejected_before_binding_the_http_listener() {
    let root = tempdir().expect("temporary native database");
    let db_path = root.path().join("workspace.sqlite");
    let native = AppContext::open_desktop(&db_path, app::SecretBackendMode::File).expect("native context");
    let occupied = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("reserve loopback port");
    let config = ServerConfig {
        db_path,
        dist_dir: root.path().join("dist"),
        port: occupied.local_addr().unwrap().port(),
        ..Default::default()
    };
    let result = start_server_with_context_and_config(native, config, None).await;
    assert!(matches!(result, Err(kernel::AppError::InvalidInput(_))),
        "a native context must be rejected before attempting to bind the occupied port");
}

#[test]
fn allow_lan_env_flag_uses_the_shared_vocabulary_and_rejects_unknown_values() {
    const CHILD: &str = "NOEXP_GOV011_ALLOW_LAN_CHILD";
    if let Some(raw) = std::env::var_os(CHILD) {
        let result = ServerConfig::from_env();
        if raw == "1" {
            let cfg = result.expect("NOEXP_ALLOW_LAN=1 is accepted");
            assert!(cfg.allow_lan && cfg.bind_addr.is_unspecified());
        } else {
            let err = result.expect_err("NOEXP_ALLOW_LAN=maybe must not silently stay on loopback");
            assert!(err.contains("CFG-001") && err.contains("NOEXP_ALLOW_LAN"), "{err}");
        }
        return;
    }
    for raw in ["1", "maybe"] {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary path"))
            .args(["--exact", "allow_lan_env_flag_uses_the_shared_vocabulary_and_rejects_unknown_values", "--nocapture"])
            .env(CHILD, raw)
            .env("NOEXP_ALLOW_LAN", raw)
            .env_remove("NOEXP_BIND_ADDR")
            .output()
            .expect("run child test process");
        assert!(
            output.status.success(),
            "{raw}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
