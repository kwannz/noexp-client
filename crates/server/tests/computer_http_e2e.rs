//! End-to-end HTTP shell routing tests for all 5 Computer Use commands:
//! - `get_computer_status`
//! - `list_computer_windows`
//! - `snapshot_computer`
//! - `execute_computer_action`
//! - `capture_computer_screenshot`
//!
//! Verifies real `crates/server` Axum HTTP routing (`/api/auth/exchange` + `POST /api/command`
//! with session cookie & CSRF header) across empty/unavailable status, success, privacy/shortcut
//! hard denials (`CMP-040` / `CMP-041`), and `AskGate` HITL approval & rejection flows.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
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

async fn exchange_session(port: u16, bootstrap_token: &str) -> (String, String) {
    let host = format!("127.0.0.1:{port}");
    let body = json!({ "token": bootstrap_token }).to_string();
    let resp = send_raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &host,
        &[("Origin", &format!("http://{host}"))],
        Some(&body),
    )
    .await;
    assert_eq!(resp.status, 200, "exchange failed: {}", resp.body);
    let set_cookie = resp
        .headers
        .get("set-cookie")
        .expect("Set-Cookie header")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let parsed: Value = serde_json::from_str(&resp.body).expect("exchange json");
    let csrf = parsed["csrfToken"]
        .as_str()
        .expect("csrfToken")
        .to_string();
    (set_cookie, csrf)
}

async fn post_command(
    port: u16,
    cookie: &str,
    csrf: &str,
    payload: &Value,
) -> (u16, Value) {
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
        panic!("non-JSON HTTP response ({}): {} — err={err}", resp.status, resp.body)
    });
    (resp.status, json_val)
}

#[cfg(unix)]
fn write_http_e2e_agent_desktop(dir: &Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("http-e2e-agent-desktop.mjs");
    let argv_log_path = dir.join("http-e2e-argv.log");
    let state_path = dir.join("http-e2e-state.json");

    let script = format!(
        r#"#!/usr/bin/env node
import fs from "node:fs";

const ARGV_LOG = {argv_log:?};
const STATE_FILE = {state_file:?};

const rawArgs = process.argv.slice(2);
fs.appendFileSync(ARGV_LOG, JSON.stringify(rawArgs) + "\n");

function readState() {{
  try {{ return JSON.parse(fs.readFileSync(STATE_FILE, "utf8")); }}
  catch {{ return {{ clicks: 0, seq: 0 }}; }}
}}
function writeState(st) {{ fs.writeFileSync(STATE_FILE, JSON.stringify(st)); }}

const headed = rawArgs.includes("--headed");
const args = rawArgs.filter((a) => a !== "--headed");
const cmd = args[0] ?? "";

if (cmd === "status") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "status",
    data: {{
      version: "1.3.1", platform: "macos",
      permissions: {{
        accessibility: {{ state: "granted" }},
        screen_recording: {{ state: "granted" }},
        automation: {{ state: "unknown" }}
      }},
      supported_surfaces: ["window", "dock"]
    }}
  }}));
  process.exit(0);
}}

if (cmd === "list-windows") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "list-windows",
    data: [
      {{ id: "w-10", app_name: "Calculator", title: "Calculator", pid: 1001, visible: true, is_focused: false, accessible: true }},
      {{ id: "w-vault", app_name: "鑰匙圈存取", title: "登入", pid: 1002, visible: true, is_focused: false, accessible: true }}
    ]
  }}));
  process.exit(0);
}}

if (cmd === "snapshot") {{
  const st = readState();
  st.seq += 1;
  writeState(st);
  const sid = `s${{st.seq}}`;
  const interactiveOnly = args.includes("-i") || args.includes("--interactive-only");
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "snapshot",
    data: {{
      app: "Calculator",
      window: {{ id: "w-10", title: "Calculator" }},
      snapshot_id: sid, complete: true, ref_count: 2,
      tree: {{
        role: "window", name: "Calculator",
        children: [
          ...(interactiveOnly ? [] : [{{ role: "statictext", name: "Display", value: String(st.clicks) }}]),
          {{ role: "button", name: "1", ref_id: `@${{sid}}:e1` }},
          {{ role: "button", name: "Noop", ref_id: `@${{sid}}:e2` }}
        ]
      }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "click") {{
  const target = args[1] ?? "";
  const st = readState();
  if (target.endsWith(":e1")) {{
    st.clicks += 1;
    writeState(st);
  }}
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "click",
    data: {{ disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }} }}
  }}));
  process.exit(0);
}}

if (cmd === "screenshot") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "screenshot",
    data: {{
      base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
      width: 1,
      height: 1,
      scale: 2.0
    }}
  }}));
  process.exit(0);
}}

console.log(JSON.stringify({{
  version: "2.6", ok: true, command: cmd,
  data: {{ disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }} }}
}}));
"#,
        argv_log = argv_log_path.to_string_lossy(),
        state_file = state_path.to_string_lossy(),
    );

    fs::write(&script_path, script).expect("write script");
    let mut perms = fs::metadata(&script_path).expect("meta").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script_path, perms).expect("chmod +x");
    (script_path, argv_log_path)
}

#[cfg(unix)]
#[test]
fn http_shell_routes_all_five_computer_commands_with_status_privacy_and_hitl() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let dist_dir = dir.path().join("dist");
        fs::create_dir_all(&dist_dir).expect("dist dir");

        // Phase A: Empty / isolated status without AGENT_DESKTOP_BIN.
        std::env::remove_var("AGENT_DESKTOP_BIN");
        std::env::set_var("NOEXP_TEST_MODE", "1");

        let server_a = start_server(ServerConfig {
            db_path: dir.path().join("phase_a.db"),
            dist_dir: dist_dir.clone(),
            port: 0,
            ..ServerConfig::default()
        })
        .await
        .expect("start server phase A");
        let (cookie_a, csrf_a) = exchange_session(server_a.port(), server_a.bootstrap_token()).await;

        let (st_code, st_body) = post_command(
            server_a.port(),
            &cookie_a,
            &csrf_a,
            &json!({ "cmd": "get_computer_status" }),
        )
        .await;
        assert_eq!(st_code, 200, "get_computer_status must return 200 when unavailable: {st_body}");
        assert_eq!(st_body["available"], json!(false));

        // Privacy block works over HTTP even before any driver binary is configured.
        let (priv_code, priv_body) = post_command(
            server_a.port(),
            &cookie_a,
            &csrf_a,
            &json!({
                "cmd": "list_computer_windows",
                "args": { "app": "com.apple.keychainaccess" }
            }),
        )
        .await;
        assert_eq!(priv_code, 400, "expected 400 CMP-040: {priv_body}");
        assert_eq!(priv_body["code"], json!("CMP-040"));

        server_a.shutdown().await.expect("shutdown server A");

        // Phase B: Full 5-command routing backed by a real subprocess via AGENT_DESKTOP_BIN.
        let (script_path, argv_log_path) = write_http_e2e_agent_desktop(dir.path());
        std::env::set_var("AGENT_DESKTOP_BIN", &script_path);

        let server_b = start_server(ServerConfig {
            db_path: dir.path().join("phase_b.db"),
            dist_dir,
            port: 0,
            ..ServerConfig::default()
        })
        .await
        .expect("start server phase B");
        let port = server_b.port();
        let (cookie, csrf) = exchange_session(port, server_b.bootstrap_token()).await;

        // 1. get_computer_status
        let (code, body) =
            post_command(port, &cookie, &csrf, &json!({ "cmd": "get_computer_status" })).await;
        assert_eq!(code, 200, "status failed: {body}");
        assert_eq!(body["available"], json!(true));
        assert_eq!(body["version"], json!("1.3.1"));
        assert_eq!(body["permissions"]["accessibility"], json!("granted"));

        // 2. list_computer_windows (success + zh-TW/bundle-ID CMP-040 block)
        let (code, body) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({ "cmd": "list_computer_windows", "args": { "app": null } }),
        )
        .await;
        assert_eq!(code, 200, "list_computer_windows failed: {body}");
        assert_eq!(body.as_array().map(Vec::len), Some(2));

        let (code, body) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({ "cmd": "list_computer_windows", "args": { "app": "鑰匙圈存取" } }),
        )
        .await;
        assert_eq!(code, 400, "zh-TW Keychain must be blocked: {body}");
        assert_eq!(body["code"], json!("CMP-040"));

        // 3. snapshot_computer (success + incremental diff + CMP-040 privacy blocks)
        let (code, snap1) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "snapshot_computer",
                "args": {
                    "req": {
                        "app": "Calculator",
                        "windowId": "w-10",
                        "interactiveOnly": false,
                        "compact": true
                    }
                }
            }),
        )
        .await;
        assert_eq!(code, 200, "snapshot_computer failed: {snap1}");
        assert_eq!(snap1["app"], json!("Calculator"));
        assert_eq!(snap1["refCount"], json!(2));
        assert!(snap1["tree"].is_object());

        let (code, snap2) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "snapshot_computer",
                "args": {
                    "req": {
                        "app": "Calculator",
                        "windowId": "w-10",
                        "interactiveOnly": false,
                        "compact": true,
                        "diffFromLast": true
                    }
                }
            }),
        )
        .await;
        assert_eq!(code, 200, "snapshot diff failed: {snap2}");
        assert!(snap2["tree"].is_null());
        assert_eq!(snap2["diff"]["changed"], json!(false));

        for blocked_req in [
            json!({ "app": "系統設定", "windowTitle": "隱私權與安全性" }),
            json!({ "app": "com.apple.systempreferences" }),
            json!({ "windowId": "w-vault" }),
        ] {
            let (code, err_body) = post_command(
                port,
                &cookie,
                &csrf,
                &json!({ "cmd": "snapshot_computer", "args": { "req": blocked_req } }),
            )
            .await;
            assert_eq!(code, 400, "expected CMP-040 for {blocked_req}: {err_body}");
            assert_eq!(err_body["code"], json!("CMP-040"));
        }

        // 4. execute_computer_action (headless click -> treeDiff, noop -> suspectedNoop, Cmd+Q -> CMP-041,
        //    FocusWindow -> HTTP AskGate approval -> headed=true, RightClick -> HTTP AskGate deny -> 403)
        let (code, click_res) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "execute_computer_action",
                "args": {
                    "conversationId": "http-conv-1",
                    "req": {
                        "action": { "type": "click", "targetRef": "@s1:e1" },
                        "app": "Calculator",
                        "windowId": "w-10",
                        "windowTitle": "Calculator",
                        "targetLabel": "1",
                        "headed": false,
                        "verifyEffect": true
                    }
                }
            }),
        )
        .await;
        assert_eq!(code, 200, "headless click failed: {click_res}");
        assert_eq!(click_res["ok"], json!(true));
        assert_eq!(click_res["headed"], json!(false));
        assert_eq!(click_res["suspectedNoop"], json!(false));
        assert_eq!(click_res["treeDiff"]["changed"], json!(true));

        let (code, noop_res) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "execute_computer_action",
                "args": {
                    "conversationId": "http-conv-1",
                    "req": {
                        "action": { "type": "click", "targetRef": "@s2:e2" },
                        "app": "Calculator",
                        "windowId": "w-10",
                        "windowTitle": "Calculator",
                        "targetLabel": "Noop",
                        "headed": false,
                        "verifyEffect": true
                    }
                }
            }),
        )
        .await;
        assert_eq!(code, 200, "noop click failed: {noop_res}");
        assert_eq!(noop_res["suspectedNoop"], json!(true));

        let (code, quit_err) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "execute_computer_action",
                "args": {
                    "conversationId": "http-conv-1",
                    "req": {
                        "action": { "type": "press_key", "combo": "Cmd+Q", "app": "Calculator" },
                        "app": "Calculator"
                    }
                }
            }),
        )
        .await;
        assert_eq!(code, 400, "Cmd+Q must fail with 400 CMP-041: {quit_err}");
        assert_eq!(quit_err["code"], json!("CMP-041"));

        // Escalating action over HTTP: FocusWindow -> pending approval -> approve -> headed=true.
        let cookie_c = cookie.clone();
        let csrf_c = csrf.clone();
        let focus_task = tokio::spawn(async move {
            post_command(
                port,
                &cookie_c,
                &csrf_c,
                &json!({
                    "cmd": "execute_computer_action",
                    "args": {
                        "conversationId": "http-conv-1",
                        "req": {
                            "action": { "type": "focus_window", "app": "Calculator", "windowId": "w-10" },
                            "app": "Calculator",
                            "windowId": "w-10",
                            "verifyEffect": false
                        }
                    }
                }),
            )
            .await
        });

        let mut req_id = None;
        for _ in 0..80 {
            let (p_code, p_body) = post_command(
                port,
                &cookie,
                &csrf,
                &json!({ "cmd": "list_pending_approvals" }),
            )
            .await;
            assert_eq!(p_code, 200);
            if let Some(first) = p_body.as_array().and_then(|arr| arr.first()) {
                assert_eq!(first["ruleId"], json!("computer_foreground_escalation"));
                req_id = first["requestId"].as_str().map(ToString::to_string);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let req_id = req_id.expect("pending foreground escalation approval over HTTP");
        let (r_code, r_body) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "resolve_approval",
                "args": {
                    "requestId": req_id,
                    "approved": true,
                    "note": null,
                    "decision": { "decision": "approve_once" }
                }
            }),
        )
        .await;
        assert_eq!(r_code, 200, "resolve_approval approve failed: {r_body}");

        let (focus_code, focus_body) = focus_task.await.expect("join focus_task");
        assert_eq!(focus_code, 200, "approved focus_window failed: {focus_body}");
        assert_eq!(focus_body["headed"], json!(true));

        // Guarded action denied over HTTP: RightClick -> deny -> 403 GRD-001.
        let cookie_d = cookie.clone();
        let csrf_d = csrf.clone();
        let deny_task = tokio::spawn(async move {
            post_command(
                port,
                &cookie_d,
                &csrf_d,
                &json!({
                    "cmd": "execute_computer_action",
                    "args": {
                        "conversationId": "http-conv-1",
                        "req": {
                            "action": { "type": "right_click", "targetRef": "@s1:e1" },
                            "app": "Calculator",
                            "windowId": "w-10",
                            "verifyEffect": false
                        }
                    }
                }),
            )
            .await
        });

        let mut deny_req_id = None;
        for _ in 0..80 {
            let (_, p_body) = post_command(
                port,
                &cookie,
                &csrf,
                &json!({ "cmd": "list_pending_approvals" }),
            )
            .await;
            if let Some(first) = p_body.as_array().and_then(|arr| arr.first()) {
                assert_eq!(first["ruleId"], json!("computer_background_popup"));
                deny_req_id = first["requestId"].as_str().map(ToString::to_string);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let deny_req_id = deny_req_id.expect("pending right_click approval over HTTP");
        let (r_code, r_body) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "resolve_approval",
                "args": {
                    "requestId": deny_req_id,
                    "approved": false,
                    "note": "declined in test",
                    "decision": { "decision": "deny", "note": "declined in test" }
                }
            }),
        )
        .await;
        assert_eq!(r_code, 200, "resolve_approval deny failed: {r_body}");

        let (deny_code, deny_body) = deny_task.await.expect("join deny_task");
        assert_eq!(deny_code, 403, "denied right_click must return 403: {deny_body}");
        assert_eq!(deny_body["code"], json!("GRD-001"));

        // 5. capture_computer_screenshot (success + zh-TW payment CMP-040 block)
        let (code, shot_ok) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "capture_computer_screenshot",
                "args": { "req": { "app": "Calculator", "windowId": "w-10" } }
            }),
        )
        .await;
        assert_eq!(code, 200, "capture_computer_screenshot failed: {shot_ok}");
        assert_eq!(shot_ok["mimeType"], json!("image/png"));
        assert_eq!(shot_ok["width"], json!(1));
        assert_eq!(shot_ok["height"], json!(1));
        assert!(shot_ok["base64Png"].as_str().is_some_and(|s| !s.is_empty()));

        let (code, shot_err) = post_command(
            port,
            &cookie,
            &csrf,
            &json!({
                "cmd": "capture_computer_screenshot",
                "args": { "req": { "app": "Safari", "windowTitle": "銀行轉帳確認" } }
            }),
        )
        .await;
        assert_eq!(code, 400, "zh-TW payment screenshot must fail with 400 CMP-040: {shot_err}");
        assert_eq!(shot_err["code"], json!("CMP-040"));

        let argv_log = fs::read_to_string(&argv_log_path).expect("read argv log");
        assert!(!argv_log.contains("Cmd+Q"));
        assert!(argv_log.contains("\"--headed\",\"focus-window\""));

        std::env::remove_var("AGENT_DESKTOP_BIN");
        server_b.shutdown().await.expect("shutdown server B");
    });
}
