//! Authenticated HTTP clients can use shared commands. Native desktop commands belong to Tauri.

use std::collections::HashMap;

use serde_json::{json, Value};
use server::{start_server, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
    host_header: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect to server");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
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
    stream.write_all(&full_req).await.expect("write HTTP req");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read HTTP resp");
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

/// Opens a session the way the Web shell does: the server issues one without a code (ADR-011).
async fn open_session(port: u16) -> (String, String) {
    let host = format!("127.0.0.1:{port}");
    let resp = send_raw_http(
        port,
        "GET",
        "/api/auth/session",
        &host,
        &[("Origin", &format!("http://{host}"))],
        None,
    )
    .await;
    assert_eq!(resp.status, 200, "session issue failed: {}", resp.body);
    let set_cookie = resp
        .headers
        .get("set-cookie")
        .expect("Set-Cookie header")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let parsed: Value = serde_json::from_str(&resp.body).expect("session json");
    let csrf = parsed["csrfToken"].as_str().expect("csrfToken").to_string();
    (set_cookie, csrf)
}

async fn post_command(port: u16, cookie: &str, csrf: &str, payload: &Value) -> (u16, Value) {
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");
    let body = payload.to_string();
    let resp = send_raw_http(
        port,
        "POST",
        "/api/command",
        &host,
        &[
            ("Origin", origin.as_str()),
            ("Cookie", cookie),
            ("X-Noexp-Csrf", csrf),
        ],
        Some(&body),
    )
    .await;
    let json_val: Value = serde_json::from_str(&resp.body).unwrap_or_else(|err| {
        panic!(
            "non-JSON HTTP response ({}): {} — err={err}",
            resp.status, resp.body
        )
    });
    (resp.status, json_val)
}

#[test]
fn authenticated_http_omits_native_desktop_commands() {
    // This integration binary has one test. Isolate host adapter discovery before Tokio starts.
    std::env::set_var("NOEXP_TEST_MODE", "1");
    std::env::remove_var(kernel::env::CUA_DRIVER_BIN.name);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("create test runtime");
    runtime.block_on(async {
        let dir = tempdir().expect("create isolated data directory");
        let server = start_server(ServerConfig {
            db_path: dir.path().join("http-boundary.db"),
            dist_dir: dir.path().to_owned(),
            port: 0,
            secret_backend: app::SecretBackendMode::File,
            ..ServerConfig::default()
        })
        .await
        .expect("start loopback HTTP server");
        let port = server.port();
        let (cookie, csrf) = open_session(port).await;

        let (shared_status, _) =
            post_command(port, &cookie, &csrf, &json!({"cmd": "get_config"})).await;
        assert_eq!(shared_status, 200, "authenticated shared command");

        let (unknown_status, unknown) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({"cmd": "missing_m7_contract_command"}),
        )
        .await;
        assert_eq!(unknown_status, 404, "unregistered HTTP command");
        let unknown_code = unknown["code"].as_str().expect("structured command error");

        let protected_app = "com.apple.keychainaccess";
        let commands = [
            json!({"cmd": "get_computer_status"}),
            json!({"cmd": "list_computer_windows", "args": {"app": protected_app}}),
            json!({"cmd": "snapshot_computer", "args": {"req": {"app": protected_app}}}),
            json!({"cmd": "capture_computer_screenshot", "args": {"req": {"app": protected_app}}}),
            json!({"cmd": "stop_computer_control"}),
            json!({"cmd": "execute_computer_action", "args": {
                "conversationId": "http-boundary-test",
                "req": {"app": protected_app, "action": {"type": "focus", "targetRef": "@test:e1"}}
            }}),
        ];
        for mut command in commands {
            let name = command["cmd"].as_str().expect("command name").to_owned();
            let (valid_status, valid_error) = post_command(port, &cookie, &csrf, &command).await;
            assert_eq!(
                valid_status, unknown_status,
                "desktop command {name} must be absent"
            );
            assert_eq!(valid_error["code"].as_str(), Some(unknown_code), "{name}");
            command["args"] = json!(12);
            let (invalid_status, invalid_error) =
                post_command(port, &cookie, &csrf, &command).await;
            assert_eq!(
                invalid_status, unknown_status,
                "desktop command arguments for {name} must not be parsed"
            );
            assert_eq!(invalid_error["code"].as_str(), Some(unknown_code), "{name}");
        }
        server.shutdown().await.expect("stop loopback HTTP server");
    });
}
