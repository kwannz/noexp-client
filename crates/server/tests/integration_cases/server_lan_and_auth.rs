//! 职责：`crates/server` 集成测试用例模块 `server_lan_and_auth`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! v0.4.1 HTTP Server Hardening & Local+LAN Dual-Mode Tests
//! (`crates/server/tests/v041_server_lan_and_auth.rs`):
//! 1. Explicit LAN dual-mode (`0.0.0.0`): both `127.0.0.1` and configured LAN host succeed
//!    while forged `Host` and cross-site `Origin` still return `403 Forbidden`.
//! 2. Ingest auth hardening: legacy static `X-Noexp-Reporter: rust-v1` returns `401`, while
//!    per-process random `X-Noexp-Reporter-Token` succeeds (`200`) for non-browser calls and
//!    is rejected (`401`) if combined with a browser `Origin` without session+CSRF.
//! 3. `AuthManager` session cap eviction, TTL expiry and `POST /api/auth/logout` revocation.
//!    ADR-011: sessions are issued by `GET /api/auth/session` without any access code.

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
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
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
    fs::write(
        dist.join("index.html"),
        "<!doctype html><html><body>noexp</body></html>",
    )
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
        "GET",
        "/api/auth/session",
        &local_host,
        &[("Origin", &local_origin)],
        None,
    )
    .await;
    assert_eq!(
        local_resp.status, 200,
        "loopback session issue failed: {}",
        local_resp.body
    );
    let local_session: Value = serde_json::from_str(&local_resp.body).expect("session json");
    assert_eq!(
        local_session["lanMode"],
        json!(true),
        "LAN mode is reported to the Web UI"
    );

    // 2. Configured LAN Host + Origin ALSO works simultaneously
    let lan_host = format!("192.168.110.50:{port}");
    let lan_origin = format!("http://{lan_host}");
    let lan_resp = raw_http(
        port,
        "GET",
        "/api/auth/session",
        &lan_host,
        &[("Origin", &lan_origin)],
        None,
    )
    .await;
    assert_eq!(
        lan_resp.status, 200,
        "LAN session issue failed: {}",
        lan_resp.body
    );

    // 3. Forged Host is rejected with 403
    let forged_host = raw_http(port, "GET", "/", &format!("evil.example:{port}"), &[], None).await;
    assert_eq!(forged_host.status, 403);

    // 4. Cross-site Origin is rejected with 403 even on allowed LAN Host
    let cross_origin = raw_http(
        port,
        "GET",
        "/api/auth/session",
        &lan_host,
        &[("Origin", "http://evil.example")],
        None,
    )
    .await;
    assert_eq!(cross_origin.status, 403);

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn reporter_token_logout_ttl_and_session_cap_work_end_to_end() {
    // Unit-level verification of session cap & TTL expiry
    let bounded_auth =
        AuthManager::with_limits(Duration::from_millis(60), 2, "fixed-reporter-secret");
    let (s1, _) = bounded_auth.issue_session().expect("s1");
    std::thread::sleep(Duration::from_millis(5));
    let (s2, _) = bounded_auth.issue_session().expect("s2");
    std::thread::sleep(Duration::from_millis(5));
    let (s3, _) = bounded_auth.issue_session().expect("s3");
    assert_eq!(bounded_auth.active_session_count(), 2);
    assert!(
        bounded_auth.lookup_session_csrf(&s1).expect("s1").is_none(),
        "oldest session must be evicted once max_sessions=2 is exceeded"
    );
    assert!(bounded_auth.lookup_session_csrf(&s2).expect("s2").is_some());
    assert!(bounded_auth.lookup_session_csrf(&s3).expect("s3").is_some());

    tokio::time::sleep(Duration::from_millis(75)).await;
    assert!(
        bounded_auth
            .lookup_session_csrf(&s3)
            .expect("s3 ttl")
            .is_none(),
        "session must expire after TTL"
    );

    // End-to-end HTTP test for reporter token and logout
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
    let auth = AuthManager::with_limits(
        Duration::from_secs(300),
        8,
        "proc-random-reporter-token-0123456789abcdef",
    );
    let srv = start_server_with_auth(ctx, cfg, auth, None)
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

    // 2. Issued session -> POST /api/auth/logout -> the old cookie no longer authorizes commands
    let ex = raw_http(
        port,
        "GET",
        "/api/auth/session",
        &host,
        &[("Origin", &origin)],
        None,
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
    let csrf = ex_json["csrfToken"]
        .as_str()
        .expect("csrfToken")
        .to_string();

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
        "POST",
        "/api/command",
        &host,
        &[
            ("Origin", &origin),
            ("Cookie", &cookie),
            ("X-Noexp-Csrf", &csrf),
        ],
        Some(r#"{"cmd":"list_models"}"#),
    )
    .await;
    assert_eq!(
        after_logout.status, 401,
        "a revoked session cannot run commands"
    );

    srv.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn serving_a_native_context_is_rejected_before_binding_the_http_listener() {
    let root = tempdir().expect("temporary native database");
    let db_path = root.path().join("workspace.sqlite");
    let native =
        AppContext::open_desktop(&db_path, app::SecretBackendMode::File).expect("native context");
    let occupied = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("reserve loopback port");
    let config = ServerConfig {
        db_path,
        dist_dir: root.path().join("dist"),
        port: occupied.local_addr().unwrap().port(),
        ..Default::default()
    };
    let result = start_server_with_context_and_config(native, config, None).await;
    assert!(
        matches!(result, Err(kernel::AppError::InvalidInput(_))),
        "a native context must be rejected before attempting to bind the occupied port"
    );
}

/// LAN-HARDEN-01 (decision D2): LAN exposure is only enabled by `--lan` / `--bind` typed on
/// the command line. The removed environment routes must leave the real `server` binary on
/// loopback even when `NOEXP_ALLOW_LAN=1` and `NOEXP_BIND_ADDR=0.0.0.0` are set.
#[test]
fn lan_environment_variables_do_not_expose_the_server_beyond_loopback() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let dir = tempdir().expect("tempdir");
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).expect("dist");
    fs::write(
        dist.join("index.html"),
        "<!doctype html><title>lan env</title>",
    )
    .expect("index.html");
    let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
        .args(["--port", "0", "--dist"])
        .arg(&dist)
        .arg("--db")
        .arg(dir.path().join("lan-env.db"))
        .env("NOEXP_ALLOW_LAN", "1")
        .env("NOEXP_BIND_ADDR", "0.0.0.0")
        .env("NOEXP_TEST_MODE", "1")
        .env("NOEXP_SECRET_BACKEND", "file")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn server binary");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let mut banner = String::new();
    reader.read_line(&mut banner).expect("read banner");
    let port: u16 = banner
        .trim()
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| {
            let _ = child.kill();
            panic!("server did not announce a loopback address: {banner:?}")
        });
    let lan_ips = server::middleware::detect_local_lan_ipv4s();
    let reachable_from_lan: Vec<String> = lan_ips
        .iter()
        .filter(|ip| {
            std::net::TcpStream::connect_timeout(
                &format!("{ip}:{port}").parse().expect("socket address"),
                Duration::from_millis(500),
            )
            .is_ok()
        })
        .cloned()
        .collect();
    let session = std::net::TcpStream::connect(("127.0.0.1", port)).and_then(|mut s| {
        use std::io::{Read, Write};
        write!(
            s,
            "GET /api/auth/session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    });
    child.kill().expect("stop server");
    child.wait().expect("reap server");
    // Before LAN-HARDEN-01 the same banner write carried a second "LAN URL(s)" line.
    let mut more = String::new();
    reader
        .read_line(&mut more)
        .expect("read the rest of the banner");

    assert!(
        banner.starts_with("noexp HTTP shell listening at http://127.0.0.1:"),
        "{banner:?}"
    );
    assert!(
        !more.contains("LAN"),
        "the server must not announce LAN mode from environment variables: {more:?}"
    );
    assert!(
        reachable_from_lan.is_empty(),
        "the server must not accept connections on LAN addresses {reachable_from_lan:?}"
    );
    let session = session.expect("loopback session request");
    let body = session
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or_default();
    let json: Value =
        serde_json::from_str(body).unwrap_or_else(|_| panic!("session body: {session}"));
    assert_eq!(
        json["lanMode"],
        json!(false),
        "the session must report loopback mode: {json}"
    );
}
