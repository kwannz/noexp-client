//! 职责：验证 HTTP 服务壳协议边界、鉴权前置、SSRF 防护（`NET-040`/`NET-041`）、输入长度上限与废弃字段拒绝（`ALIAS-DEL-01`）。
//! 边界与依赖：位于 `crates/server/tests`，通过真实 `server::start_server` TCP 套接字与原始 HTTP 帧做端到端契约验证。
//! 核心不变量/约束：未鉴权请求一律在参数解析前返回 `401` JSON；私网/IMDS/回环配置变更一律拒绝且不落盘；旧字段 `presetId` 一律返回 `400 APP-400`。

use std::collections::HashMap;
use std::fs;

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

async fn send_raw_http_custom(
    port: u16,
    method: &str,
    path: &str,
    host_header: &str,
    content_type: Option<&str>,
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
        if let Some(ct) = content_type {
            req.push_str(&format!("Content-Type: {ct}\r\n"));
        }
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
    let (head, body_part) = text.split_once("\r\n\r\n").expect("valid HTTP response");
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
        if len == 0 || after_len.len() < len {
            break;
        }
        out.push_str(&after_len[..len]);
        rest = &after_len[len..];
        if let Some(stripped) = rest.strip_prefix("\r\n") {
            rest = stripped;
        }
    }
    out
}

async fn open_session(port: u16) -> (String, String, String) {
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");
    let ex = send_raw_http_custom(
        port,
        "GET",
        "/api/auth/session",
        &host,
        None,
        &[("Origin", &origin)],
        None,
    )
    .await;
    assert_eq!(ex.status, 200, "session issue failed: {}", ex.body);
    let cookie = ex
        .headers
        .get("set-cookie")
        .expect("set-cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();
    let ex_json: Value = serde_json::from_str(&ex.body).expect("json");
    let csrf = ex_json["csrfToken"].as_str().expect("csrf").to_string();
    (host, origin, format!("{cookie}|{csrf}"))
}

async fn post_cmd(port: u16, host: &str, origin: &str, auth: &str, cmd: Value) -> (u16, Value) {
    let (cookie, csrf) = auth.split_once('|').expect("cookie|csrf");
    let resp = send_raw_http_custom(
        port,
        "POST",
        "/api/command",
        host,
        Some("application/json"),
        &[
            ("Origin", origin),
            ("Cookie", cookie),
            ("X-Noexp-Csrf", csrf),
        ],
        Some(&cmd.to_string()),
    )
    .await;
    let parsed =
        serde_json::from_str::<Value>(&resp.body).unwrap_or_else(|_| json!({ "raw": resp.body }));
    (resp.status, parsed)
}

#[tokio::test]
async fn p1_2_p1_5_p2_9_p2_10_http_api_contracts_and_ssrf_boundaries() {
    let tmp = tempdir().expect("tempdir");
    let dist = tmp.path().join("dist");
    fs::create_dir_all(&dist).expect("dist");
    fs::write(
        dist.join("index.html"),
        "<!doctype html><title>noexp</title>",
    )
    .expect("index");

    let started = start_server(ServerConfig {
        port: 0,
        db_path: tmp.path().join("api_audit.db"),
        dist_dir: dist,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = started.addr().port();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");

    for path in [
        "/api/monitor/summary?windowHours=abc",
        "/api/events?since_id=abc",
        "/api/events/replay?since_id=abc",
    ] {
        let r = send_raw_http_custom(port, "GET", path, &host, None, &[], None).await;
        assert_eq!(
            r.status, 401,
            "unauthenticated {path} must return 401, got {} ({})",
            r.status, r.body
        );
        assert!(
            r.headers
                .get("content-type")
                .is_some_and(|ct| ct.contains("application/json")),
            "unauthenticated {path} must return JSON"
        );
    }

    let unknown_post = send_raw_http_custom(
        port,
        "POST",
        "/api/does-not-exist",
        &host,
        Some("application/json"),
        &[("Origin", &origin)],
        Some("{}"),
    )
    .await;
    assert_eq!(unknown_post.status, 404);
    assert!(unknown_post
        .headers
        .get("content-type")
        .is_some_and(|ct| ct.contains("application/json")));
    let unknown_json: Value = serde_json::from_str(&unknown_post.body).expect("404 JSON payload");
    assert_eq!(unknown_json["code"], "not_found");
    assert_eq!(unknown_json["class"], "user_fixable");
    assert!(unknown_json["causes"].is_array());

    let wrong_verb =
        send_raw_http_custom(port, "GET", "/api/command", &host, None, &[], None).await;
    assert_eq!(wrong_verb.status, 405);
    assert!(wrong_verb
        .headers
        .get("content-type")
        .is_some_and(|ct| ct.contains("application/json")));
    let wrong_verb_json: Value = serde_json::from_str(&wrong_verb.body).expect("405 JSON payload");
    assert_eq!(wrong_verb_json["code"], "SRV-405");
    assert_eq!(wrong_verb_json["class"], "user_fixable");
    assert!(wrong_verb_json["causes"].is_array());

    let (_, _, auth) = open_session(port).await;
    let (cookie, csrf) = auth.split_once('|').expect("auth");

    let bad_q = send_raw_http_custom(
        port,
        "GET",
        "/api/monitor/summary?windowHours=-5",
        &host,
        None,
        &[("Cookie", cookie), ("X-Noexp-Csrf", csrf)],
        None,
    )
    .await;
    assert_eq!(bad_q.status, 400);
    assert!(bad_q
        .headers
        .get("content-type")
        .is_some_and(|ct| ct.contains("application/json")));

    let (_, cfg0) = post_cmd(port, &host, &origin, &auth, json!({ "cmd": "get_config" })).await;
    for bad_url in [
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.1/v1",
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://[::169.254.169.254]/latest/meta-data/",
        "http://[64:ff9b::169.254.169.254]/latest/meta-data/",
        "http://[fe80::1%25lo0]/v1",
    ] {
        let mut draft = cfg0.clone();
        draft["gatewayBaseUrl"] = json!(bad_url);
        let (st, body) = post_cmd(
            port,
            &host,
            &origin,
            &auth,
            json!({ "cmd": "save_config", "args": { "config": draft } }),
        )
        .await;
        assert_eq!(st, 400, "save_config must block {bad_url}: {body}");
        assert!(
            body["code"] == "NET-041" || body["code"] == "NET-040",
            "unexpected code for {bad_url}: {body}"
        );
    }

    let mut loopback_cfg = cfg0.clone();
    loopback_cfg["gatewayBaseUrl"] = json!("http://127.0.0.1:11434/v1");
    let (st_loop, body_loop) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({ "cmd": "save_config", "args": { "config": loopback_cfg } }),
    )
    .await;
    assert_eq!(
        st_loop, 400,
        "save_config must reject a local loopback gateway: {body_loop}"
    );
    let (_, cfg_after) =
        post_cmd(port, &host, &origin, &auth, json!({ "cmd": "get_config" })).await;
    assert_eq!(
        cfg_after["gatewayBaseUrl"],
        kernel::DEFAULT_GATEWAY_URL,
        "rejected drafts must not be persisted"
    );
    let (st_noexp, body_noexp) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({ "cmd": "save_config", "args": { "config": cfg0.clone() } }),
    )
    .await;
    assert_eq!(
        st_noexp, 200,
        "save_config must accept the NOEXP gateway: {body_noexp}"
    );

    let (_, conv) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({ "cmd": "create_conversation", "args": { "title": "Palace check", "activeModel": null, "skillId": null } }),
    )
    .await;
    let conv_id = conv["id"].as_str().expect("conv id");

    let (st_missing_palace, body_mp) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({
            "cmd": "mount_palaces",
            "args": { "conversationId": conv_id, "palaceIds": ["nonexistent_palace_xyz"] }
        }),
    )
    .await;
    assert_eq!(st_missing_palace, 404);
    assert_eq!(body_mp["code"], "STO-404");

    let (st_missing_conv, body_mc) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({
            "cmd": "mount_palaces",
            "args": { "conversationId": "nonexistent_conv_xyz", "palaceIds": [] }
        }),
    )
    .await;
    assert_eq!(st_missing_conv, 404);
    assert_eq!(body_mc["code"], "STO-404");

    let huge_title = "x".repeat(2_000);
    let (st_create_big, body_create_big) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({
            "cmd": "create_conversation",
            "args": { "title": huge_title.clone(), "activeModel": null, "skillId": null }
        }),
    )
    .await;
    assert_eq!(
        st_create_big, 400,
        "oversized create_conversation title must be rejected: {body_create_big}"
    );

    let (st_fb_big, body_fb_big) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({
            "cmd": "submit_feedback",
            "args": {
                "title": huge_title.clone(),
                "description": "desc",
                "errorCode": null,
                "sourceFile": null,
                "sourceLine": null,
                "modulePath": null,
                "runId": null,
                "conversationId": null,
                "tags": []
            }
        }),
    )
    .await;
    assert_eq!(
        st_fb_big, 400,
        "oversized submit_feedback title must be rejected: {body_fb_big}"
    );

    let (st_rename, body_rename) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({
            "cmd": "rename_conversation",
            "args": { "conversationId": conv_id, "title": huge_title }
        }),
    )
    .await;
    assert_eq!(
        st_rename, 400,
        "oversized title must be rejected: {body_rename}"
    );

    let big_batch = json!({
        "records": (0..600).map(|i| json!({ "event": format!("ev_{i}") })).collect::<Vec<_>>()
    });
    let r_batch = send_raw_http_custom(
        port,
        "POST",
        "/api/telemetry/ingest",
        &host,
        Some("application/json"),
        &[
            ("Origin", &origin),
            ("Cookie", cookie),
            ("X-Noexp-Csrf", csrf),
        ],
        Some(&big_batch.to_string()),
    )
    .await;
    assert_eq!(
        r_batch.status, 400,
        "oversized telemetry batch must return 400: {}",
        r_batch.body
    );

    let _ = started.shutdown().await;
}

#[tokio::test]
async fn alias_del_01_preset_id_is_rejected_as_invalid_input() {
    let tmp = tempdir().expect("tempdir");
    let dist = tmp.path().join("dist");
    fs::create_dir_all(&dist).expect("dist");
    fs::write(
        dist.join("index.html"),
        "<!doctype html><title>noexp</title>",
    )
    .expect("index");
    let started = start_server(ServerConfig {
        port: 0,
        db_path: tmp.path().join("alias_del.db"),
        dist_dir: dist,
        ..ServerConfig::default()
    })
    .await
    .expect("start server");
    let port = started.addr().port();
    let (host, origin, auth) = open_session(port).await;

    let (st_ok, conv) = post_cmd(
        port,
        &host,
        &origin,
        &auth,
        json!({ "cmd": "create_conversation", "args": { "title": "Canonical", "activeModel": null, "skillId": null } }),
    )
    .await;
    assert_eq!(st_ok, 200, "canonical skillId must be accepted: {conv}");
    let conv_id = conv["id"].as_str().expect("conv id").to_string();

    let old_name_requests = [
        json!({ "cmd": "create_conversation", "args": { "title": "Old", "activeModel": null, "presetId": null } }),
        json!({ "cmd": "update_conversation_skill", "args": { "conversationId": conv_id, "presetId": null } }),
        json!({ "cmd": "enhance_prompt", "args": { "rawPrompt": "hi", "presetId": null, "modelId": null } }),
        json!({ "cmd": "send_message", "args": { "req": {
            "conversationId": conv_id, "parentId": null, "content": "hi", "model": null, "presetId": null
        } } }),
    ];
    for request in old_name_requests {
        let (status, body) = post_cmd(port, &host, &origin, &auth, request.clone()).await;
        assert_eq!(
            status, 400,
            "{request} must be rejected, got {status}: {body}"
        );
        assert_eq!(body["code"], "APP-400", "{request}: {body}");
        assert!(
            body.to_string().contains("presetId"),
            "error must name the unknown field: {body}"
        );
    }
    let _ = started.shutdown().await;
}
