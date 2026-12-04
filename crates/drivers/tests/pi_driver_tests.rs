//! 职责：通过真实子进程集成测试与输入生成属性校验，验证 `drivers::pi` 的严格 LF 分帧、SHA-256 防篡改缓存与双向零端口 `ctx.ui.editor` 桥接协议。
//! 边界与依赖：位于 `crates/drivers/tests`，仅使用临时目录与真实 OS 子进程通信（零 mock 替身、零源码文本扫描）。
//! 核心不变量/约束：覆盖 `U+2028`/`U+2029`/任意切块属性往返、二进制单字节篡改 fail-closed（`PI-002`）及桥接异常/未知操作 fail-closed 阻断。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use drivers::pi::{
    embedded_pi_manifest, encode_jsonl_record, is_forbidden_pi_env_key,
    resolve_and_verify_pi_binary, FrameError, LineFramer, PiBinaryVerification, PiBridgeHandler,
    PiError, PiExtensionUiResponse, PiLaunchSpec, PiProcess, MAX_PI_RECORD_BYTES,
};
use kernel::pi::{
    sha256_file, BeforeToolCallDecision, BeforeToolCallKind, BeforeToolCallRequest, PiBridgeOp,
    PiProxyTokenGrant, PiSessionEvent,
};
use serde_json::{json, Value};
use tempfile::tempdir;

fn make_executable(path: &Path, body: &str) {
    fs::write(path, body).expect("write executable peer");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
    }
}

fn seed_extension_file(dir: &Path) -> PathBuf {
    let ext = dir.join("noexp-ext-entry");
    fs::write(&ext, "// bundled extension fixture\n").expect("write extension fixture");
    ext
}

fn base_shim_spec(bin: &Path, ext: &Path, ws: &Path, sha256: String) -> PiLaunchSpec {
    let mut spec = PiLaunchSpec::new(ext.to_path_buf(), ws.to_path_buf());
    spec.explicit_binary = Some(bin.to_path_buf());
    spec.verification = PiBinaryVerification::PinnedSha256(sha256);
    spec
}

#[test]
fn sha256_manifest_cache_hits_and_rejects_single_byte_tampering_fail_closed() {
    let dir = tempdir().expect("tempdir");
    let bin = dir.path().join("pi-verified-peer");
    make_executable(&bin, "#!/bin/sh\nexit 0\n");

    let expected_sha = sha256_file(&bin).expect("hash peer");
    let pin = PiBinaryVerification::PinnedSha256(expected_sha.clone());

    let first = resolve_and_verify_pi_binary(Some(&bin), &[], &pin).expect("first verify");
    assert!(!first.cache_hit, "first verification must stream from disk");
    assert_eq!(first.sha256, expected_sha);
    assert_eq!(first.version, embedded_pi_manifest().version);

    let second = resolve_and_verify_pi_binary(Some(&bin), &[], &pin).expect("cached verify");
    assert!(
        second.cache_hit,
        "unchanged (path, len, mtime, ino) must hit digest cache"
    );

    // EmbeddedManifest MUST reject our synthetic script even if an attacker writes a forged
    // `installed.json` next to `package/<bin>` quoting the public `asset.sha256`.
    let forged_dist = dir.path().join("dist").join("darwin-arm64");
    let forged_pkg = forged_dist.join("package");
    fs::create_dir_all(&forged_pkg).expect("forged pkg");
    let forged_bin = forged_pkg.join("pi");
    make_executable(&forged_bin, "#!/bin/sh\necho forged\nexit 0\n");
    let forged_sha = sha256_file(&forged_bin).expect("hash forged");
    fs::write(
        forged_dist.join("installed.json"),
        serde_json::to_vec(&json!({
            "version": embedded_pi_manifest().version,
            "archiveSha256": embedded_pi_manifest().assets["darwin-arm64"].sha256,
            "binarySha256": forged_sha,
        }))
        .expect("json"),
    )
    .expect("write forged installed.json");
    let manifest_err = resolve_and_verify_pi_binary(
        Some(&forged_bin),
        &[],
        &PiBinaryVerification::EmbeddedManifest,
    )
    .expect_err("non-pi binary with forged installed.json must fail EmbeddedManifest verification");
    let mismatch_code = PiError::HashMismatch {
        path: bin.clone(),
        expected: String::new(),
        actual: String::new(),
    }
    .code();
    assert_eq!(manifest_err.code(), mismatch_code, "{manifest_err}");

    // Tamper with the binary on disk -> cached entry must invalidate and fail closed with PI-002.
    make_executable(&bin, "#!/bin/sh\necho tampered\nexit 0\n");
    let tamper_err =
        resolve_and_verify_pi_binary(Some(&bin), &[], &pin).expect_err("tampered binary must fail");
    assert_eq!(tamper_err.code(), mismatch_code, "{tamper_err}");

    // Missing binary fails with PI-001.
    let missing_err = resolve_and_verify_pi_binary(
        Some(&dir.path().join("does-not-exist")),
        &[],
        &PiBinaryVerification::EmbeddedManifest,
    )
    .expect_err("missing binary must fail");
    let missing_code = PiError::MissingBinary {
        detail: String::new(),
    }
    .code();
    assert_eq!(missing_err.code(), missing_code, "{missing_err}");
}

#[test]
fn property_strict_lf_framer_roundtrips_arbitrary_splits_and_u2028_u2029() {
    // Deterministic PRNG (SplitMix64) exercising 200 generated multi-record streams across arbitrary byte splits,
    // CRLF vs LF terminators, multibyte UTF-8 scalars, and embedded U+2028 / U+2029 separators.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    let alphabet = [
        "a",
        "Z",
        "0",
        "\u{2028}",
        "\u{2029}",
        "é",
        "中",
        "🦀",
        "\\n",
        "\"quoted\"",
    ];

    for case_idx in 0..200 {
        let record_count = 1 + (next_u64() % 8) as usize;
        let mut expected_records = Vec::with_capacity(record_count);
        let mut wire = Vec::new();

        for rec_i in 0..record_count {
            let token_count = 1 + (next_u64() % 12) as usize;
            let mut text = String::new();
            for _ in 0..token_count {
                let pick = (next_u64() as usize) % alphabet.len();
                text.push_str(alphabet[pick]);
            }
            let val = json!({ "case": case_idx, "seq": rec_i, "body": text });
            let mut encoded = encode_jsonl_record(&val, MAX_PI_RECORD_BYTES).expect("encode");
            assert_eq!(encoded.pop(), Some(b'\n'));
            let canonical_str = String::from_utf8(encoded.clone()).expect("utf8");
            expected_records.push(canonical_str);

            wire.extend_from_slice(&encoded);
            if next_u64() & 1 == 1 {
                wire.extend_from_slice(b"\r\n");
            } else {
                wire.push(b'\n');
            }
        }

        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        let mut actual = Vec::new();
        let mut offset = 0;
        while offset < wire.len() {
            let max_step = (wire.len() - offset).min(17);
            let step = 1 + ((next_u64() as usize) % max_step);
            let lines = framer
                .push(&wire[offset..offset + step])
                .expect("valid chunk");
            actual.extend(lines);
            offset += step;
        }
        assert!(framer.finish().expect("clean finish").is_empty());
        assert_eq!(
            actual, expected_records,
            "mismatch on property case {case_idx}"
        );
    }
    assert_eq!(
        LineFramer::new(2).push(b"abc").unwrap_err(),
        FrameError::TooLong { limit: 2 }
    );

    // Universal property over credential-bearing env keys: any key wrapping secret/token/api_key/NOEXP_ is rejected.
    for prefix in ["", "MY_", "UPSTREAM_", "CUSTOM_", "pi_"] {
        for core in [
            "API_KEY",
            "secret",
            "Token",
            "PASSWORD",
            "Bearer",
            "Authorization",
            "PRIVATE_KEY",
        ] {
            for suffix in ["", "_1", "_PROD", "_VAL"] {
                let candidate = format!("{prefix}{core}{suffix}");
                assert!(
                    is_forbidden_pi_env_key(&candidate),
                    "credential key '{candidate}' must be forbidden"
                );
            }
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn real_subprocess_rpc_handles_u2028_u2029_bridge_callbacks_and_framing_errors() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).expect("create ws");
    let ext = seed_extension_file(dir.path());
    let peer = dir.path().join("pi-rpc-peer");

    // Real Python3 subprocess speaking strict JSONL on stdin/stdout, emitting U+2028/U+2029, CRLF,
    // extension_ui_request (__noexp_bridge_v1__:{get_proxy_token,before_tool_call,unknown} + confirm dialog),
    // and normalized streaming events.
    make_executable(
        &peer,
        r#"#!/usr/bin/env python3
import json, sys

sys.stderr.write("peer diagnostic boot line\n")
sys.stderr.flush()

while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        break
    cmd = json.loads(raw.decode("utf-8"))
    cid = cmd.get("id")
    ctype = cmd.get("type")

    if ctype == "switch_session":
        out = json.dumps({"id": cid, "type": "response", "command": "switch_session", "success": True, "data": {"cancelled": False}})
        sys.stdout.buffer.write(out.encode("utf-8") + b"\r\n")
        sys.stdout.buffer.flush()
    elif ctype == "prompt":
        ack = {"id": cid, "type": "response", "command": "prompt", "success": True, "data": {"disposition": "started"}}
        sys.stdout.buffer.write(json.dumps(ack).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()

        # 1. Request per-run proxy token over zero-port editor bridge.
        req_tok = {"type": "extension_ui_request", "id": "ui-tok-1", "method": "editor", "title": "__noexp_bridge_v1__:get_proxy_token", "prefill": "{}"}
        sys.stdout.buffer.write(json.dumps(req_tok).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        tok_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))

        # 2. Request before_tool_call for allowed read + blocked write.
        req_allow = {
            "type": "extension_ui_request",
            "id": "ui-allow-1",
            "method": "editor",
            "title": "__noexp_bridge_v1__:before_tool_call",
            "prefill": json.dumps({"kind": "tool_call", "toolCallId": "tc-1", "toolName": "read", "input": {"path": "a.txt"}}),
        }
        sys.stdout.buffer.write(json.dumps(req_allow).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        allow_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))

        req_block = {
            "type": "extension_ui_request",
            "id": "ui-block-1",
            "method": "editor",
            "title": "__noexp_bridge_v1__:before_tool_call",
            "prefill": json.dumps({"kind": "user_bash", "command": "rm -rf /"}),
        }
        sys.stdout.buffer.write(json.dumps(req_block).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        block_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))

        # 3. Unknown bridge op -> must receive cancelled: true fail-closed.
        req_unknown = {"type": "extension_ui_request", "id": "ui-unk-1", "method": "editor", "title": "__noexp_bridge_v1__:not_a_real_op", "prefill": "{}"}
        sys.stdout.buffer.write(json.dumps(req_unknown).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        unk_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))

        # 4. Non-bridge confirm dialog with manual responder.
        req_confirm = {"type": "extension_ui_request", "id": "ui-cfm-1", "method": "confirm", "title": "Confirm?", "message": "Proceed"}
        sys.stdout.buffer.write(json.dumps(req_confirm).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        cfm_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))

        # Emit streaming events containing raw U+2028 and U+2029 inside JSON string values!
        sep_text = "lineA\u2028lineB\u2029tok=" + json.loads(tok_resp["value"])["token"]
        events = [
            {"type": "agent_start"},
            {"type": "turn_start"},
            {"type": "message_update", "assistantMessageEvent": {"type": "thinking_delta", "contentIndex": 0, "delta": "plan\u2028step"}},
            {"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 1, "delta": sep_text}},
            {"type": "tool_execution_start", "toolCallId": "tc-1", "toolName": "read", "args": {"allow": json.loads(allow_resp["value"])["allow"]}},
            {"type": "tool_execution_update", "toolCallId": "tc-1", "partialResult": {"content": [{"type": "text", "text": "chunk-1"}]}},
            {"type": "tool_execution_end", "toolCallId": "tc-1", "toolName": "read", "isError": False, "result": {"blockedBash": not json.loads(block_resp["value"])["allow"], "unkCancelled": unk_resp.get("cancelled", False), "confirmed": cfm_resp.get("confirmed", False)}},
            {"type": "turn_end"},
            {"type": "agent_end"},
            {"type": "agent_settled", "aborted": False},
        ]
        for ev in events:
            # Write raw UTF-8 with literal U+2028 / U+2029 characters (ensure_ascii=False)!
            encoded = json.dumps(ev, ensure_ascii=False).encode("utf-8") + b"\n"
            mid = len(encoded) // 2
            sys.stdout.buffer.write(encoded[:mid])
            sys.stdout.buffer.flush()
            sys.stdout.buffer.write(encoded[mid:])
            sys.stdout.buffer.flush()
"#,
    );

    let sha = sha256_file(&peer).expect("hash peer");
    let spec = base_shim_spec(&peer, &ext, &ws, sha);

    let handler: PiBridgeHandler = Arc::new(|req| {
        Box::pin(async move {
            match req.op {
                PiBridgeOp::GetProxyToken => {
                    let grant = PiProxyTokenGrant {
                        token: "ephemeral-closure-tok-42".to_string(),
                        base_url: "http://127.0.0.1:43111/v1".to_string(),
                        run_id: "run-42".to_string(),
                    };
                    Ok(serde_json::to_value(grant).expect("serialize grant"))
                }
                PiBridgeOp::BeforeToolCall => {
                    let parsed: BeforeToolCallRequest =
                        serde_json::from_value(req.envelope.payload)
                            .expect("parse before_tool_call");
                    let decision = match parsed.kind {
                        BeforeToolCallKind::ToolCall if parsed.tool_name == "read" => {
                            BeforeToolCallDecision::new(true, None)
                        }
                        _ => BeforeToolCallDecision::deny("blocked mutating user_bash"),
                    };
                    Ok(serde_json::to_value(decision).expect("serialize decision"))
                }
                other => Err(PiError::Protocol {
                    detail: format!("unexpected op {other}"),
                }
                .into()),
            }
        })
    });

    let proc = PiProcess::spawn(&spec, None).expect("spawn peer");
    assert_eq!(
        proc.verified_binary().path,
        fs::canonicalize(&peer).unwrap()
    );
    proc.set_bridge_handler(Some(handler));
    proc.set_auto_cancel_unhandled_dialogs(false);

    let switch_res = proc
        .switch_session(&ws.join("switched.jsonl"), Duration::from_secs(5))
        .await
        .expect("switch_session");
    assert_eq!(switch_res["cancelled"], false);

    let prompt_res = proc
        .prompt("hello", &[], None, Duration::from_secs(5))
        .await
        .expect("prompt command");
    assert_eq!(prompt_res["disposition"], "started");

    let mut deltas = Vec::new();
    let mut reasoning = Vec::new();
    let mut tool_end_result: Option<Value> = None;
    loop {
        let ev = proc
            .next_event(Duration::from_secs(5))
            .await
            .expect("next_event")
            .expect("stream open");
        match ev.normalized {
            Some(PiSessionEvent::ExtensionUiRequest { id, method, .. }) if method == "confirm" => {
                let confirm_reply = PiExtensionUiResponse::confirmed(id, true);
                proc.send_extension_ui_response(&confirm_reply)
                    .await
                    .expect("send confirm reply");
            }
            Some(PiSessionEvent::ReasoningDelta { delta }) => reasoning.push(delta),
            Some(PiSessionEvent::MessageDelta { delta }) => deltas.push(delta),
            Some(PiSessionEvent::ToolExecutionEnd { result, .. }) => {
                tool_end_result = Some(result);
            }
            Some(PiSessionEvent::AgentSettled) => break,
            _ => {}
        }
    }

    assert_eq!(reasoning, vec!["plan\u{2028}step"]);
    assert_eq!(
        deltas,
        vec!["lineA\u{2028}lineB\u{2029}tok=ephemeral-closure-tok-42"]
    );
    let result = tool_end_result.expect("tool_execution_end received");
    assert_eq!(result["blockedBash"], true);
    assert_eq!(result["unkCancelled"], true);
    assert_eq!(result["confirmed"], true);
    assert!(proc.stderr_tail().contains("peer diagnostic boot line"));

    proc.shutdown_gracefully(Duration::from_secs(2)).await;

    // Also verify a subprocess emitting a blank line or partial final line fails closed with PI-003.
    let bad_peer = dir.path().join("pi-bad-frame-peer");
    make_executable(&bad_peer, "#!/bin/sh\nread _line\nprintf '\\n'\nsleep 1\n");
    let bad_sha = sha256_file(&bad_peer).expect("hash bad peer");
    let bad_proc =
        PiProcess::spawn(&base_shim_spec(&bad_peer, &ext, &ws, bad_sha), None).expect("spawn bad");
    let frame_err = bad_proc
        .get_state(Duration::from_secs(3))
        .await
        .expect_err("blank stdout record must fail closed");
    assert_eq!(
        frame_err.code(),
        PiError::Framing {
            detail: String::new()
        }
        .code()
    );
}
