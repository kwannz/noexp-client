//! Card 4.8 (R14c) & Card 4.5 (R11) integration tests.
//!
//! Covers:
//! - R14c: M8 Role Templates v2 JSON, strict Verifier v2 JSON parsing (no `PASS` prefix
//!   fallback; raw output recorded in `run_trace` on parse failure), standard role v2 JSON
//!   parsing, and exact M8 workspace tool role matrix enforcement.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use app::AppContext;
use kernel::{EventSink, GlobalConfig, PermissionMode, RunEvent, SendMessageRequest};

async fn read_http_req(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = socket.read(&mut chunk).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().ok();
                        }
                    }
                }
            }
        }
        if let Some(hend) = header_end {
            let expected = hend + content_len.unwrap_or(0);
            if buf.len() >= expected {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn sse_resp(sse: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sse.len(),
        sse
    )
}

fn sse_text_reply(content: &str) -> String {
    let payload = serde_json::json!({
        "choices": [{
            "delta": { "content": content }
        }]
    });
    format!("data: {payload}\n\ndata: [DONE]\n\n")
}

fn sse_tool_call(id: &str, name: &str, arguments: serde_json::Value) -> String {
    let payload = serde_json::json!({
        "choices": [{
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments.to_string(),
                    }
                }]
            }
        }]
    });
    format!("data: {payload}\n\ndata: [DONE]\n\n")
}

#[test]
fn r14c_all_eight_roles_use_v2_json_templates_and_exact_workspace_matrix() {
    use core::tools::delegate::{BuiltInRole, ROLE_TEMPLATE_VERSION};
    assert_eq!(ROLE_TEMPLATE_VERSION, "v2");

    for role in BuiltInRole::ALL {
        let tpl = role.prompt_template();
        assert_eq!(role.template_version(), "v2");
        if role == BuiltInRole::Verifier {
            assert!(
                tpl.starts_with("[LAYER 3: ROLE — VERIFIER v2]"),
                "verifier template must start with v2 header, got: {tpl}"
            );
            assert!(tpl.contains("\"passed\": true | false"));
            assert!(tpl.contains("\"criteria\":"));
            assert!(tpl.contains("\"rework\":"));
        } else {
            assert!(
                tpl.starts_with("[LAYER 3: ROLE — "),
                "role {:?} must start with v2 header, got: {tpl}",
                role
            );
            assert!(tpl.contains(" v2]"));
            assert!(tpl.contains("\"status\": \"completed\" | \"incomplete\" | \"failed\""));
            assert!(tpl.contains("\"summary\":"));
            assert!(tpl.contains("\"evidence\":"));
            assert!(tpl.contains("\"unverified\":"));
            assert!(tpl.contains("\"blockers\":"));
        }

        // M8 matrix: read-only workspace tools allowed for ALL 8 built-in roles.
        for ro in ["workspace_read_file", "workspace_glob", "workspace_grep"] {
            assert!(
                role.allows_tool(ro),
                "role {:?} must allow read-only workspace tool {ro}",
                role
            );
        }
    }

    // M8 matrix: write/edit workspace tools ONLY for builder, software_engineer, general.
    let writers = [
        BuiltInRole::Builder,
        BuiltInRole::SoftwareEngineer,
        BuiltInRole::General,
    ];
    let non_writers = [
        BuiltInRole::Verifier,
        BuiltInRole::Researcher,
        BuiltInRole::ResearchScientist,
        BuiltInRole::Operator,
        BuiltInRole::OperationsSpecialist,
    ];
    for role in writers {
        assert!(role.allows_tool("workspace_edit_file"), "{role:?} must allow edit");
        assert!(role.allows_tool("workspace_write_file"), "{role:?} must allow write");
        assert!(role.allows_tool("workspace_terminal_exec"), "{role:?} must allow terminal");
    }
    for role in non_writers {
        assert!(!role.allows_tool("workspace_edit_file"), "{role:?} must NOT allow edit");
        assert!(!role.allows_tool("workspace_write_file"), "{role:?} must NOT allow write");
    }

    // M8 matrix: terminal exec allowed for operator & operations_specialist, forbidden for verifier/researcher/research_scientist.
    for role in [BuiltInRole::Operator, BuiltInRole::OperationsSpecialist] {
        assert!(role.allows_tool("workspace_terminal_exec"), "{role:?} must allow terminal");
    }
    for role in [
        BuiltInRole::Verifier,
        BuiltInRole::Researcher,
        BuiltInRole::ResearchScientist,
    ] {
        assert!(!role.allows_tool("workspace_terminal_exec"), "{role:?} must NOT allow terminal");
    }
}

#[test]
fn r14c_plain_pass_verifier_output_fails_and_records_raw_output_in_run_trace() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_reqs = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_c = Arc::clone(&captured_reqs);

    let ws_dir = tempfile::tempdir().expect("ws tempdir");
    std::fs::write(ws_dir.path().join("README.md"), "hello r14c\n").expect("write readme");

    let server = tokio::spawn(async move {
        let capture = |req_text: String| {
            reqs_c.lock().expect("lock").push(req_text);
        };

        // 1. Parent turn 1: delegate to researcher with acceptance_criteria
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        capture(read_http_req(&mut s1).await);
        let r1 = sse_tool_call(
            "call_del_r14c",
            "delegate",
            serde_json::json!({
                "task": "Read README.md and summarize it",
                "role": "researcher",
                "acceptance_criteria": "Must read README.md and cite stored ref"
            }),
        );
        s1.write_all(sse_resp(&r1).as_bytes()).await.expect("w1");

        // 2. Worker attempt 0 turn 1: calls workspace_read_file (produces stored ref_sub_...)
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        capture(read_http_req(&mut s2).await);
        let r2 = sse_tool_call(
            "call_read_1",
            "workspace_read_file",
            serde_json::json!({ "path": "README.md" }),
        );
        s2.write_all(sse_resp(&r2).as_bytes()).await.expect("w2");

        // 3. Worker attempt 0 turn 2: replies with valid v2 JSON
        let (mut s3, _) = listener.accept().await.expect("accept 3");
        capture(read_http_req(&mut s3).await);
        let r3 = sse_text_reply(
            r#"{"status":"completed","summary":"README says hello r14c.","evidence":[],"unverified":[],"blockers":[]}"#,
        );
        s3.write_all(sse_resp(&r3).as_bytes()).await.expect("w3");

        // 4. Verifier attempt 0: returns NON-JSON plain "PASS looks good" (MUST FAIL!)
        let (mut s4, _) = listener.accept().await.expect("accept 4");
        capture(read_http_req(&mut s4).await);
        let r4 = sse_text_reply("PASS looks good");
        s4.write_all(sse_resp(&r4).as_bytes()).await.expect("w4");

        // 5. Worker rework attempt 1: replies again
        let (mut s5, _) = listener.accept().await.expect("accept 5");
        capture(read_http_req(&mut s5).await);
        let r5 = sse_text_reply(
            r#"{"status":"completed","summary":"Reconfirmed README says hello r14c.","evidence":[],"unverified":[],"blockers":[]}"#,
        );
        s5.write_all(sse_resp(&r5).as_bytes()).await.expect("w5");

        // 6. Verifier attempt 1: returns JSON with passed=true BUT a criterion is "not_met" (MUST FAIL!)
        let (mut s6, _) = listener.accept().await.expect("accept 6");
        capture(read_http_req(&mut s6).await);
        let r6 = sse_text_reply(
            r#"{"passed":true,"criteria":[{"text":"Must read README.md","result":"not_met","checked":"none"}],"rework":"Missing proof"}"#,
        );
        s6.write_all(sse_resp(&r6).as_bytes()).await.expect("w6");

        // 7. Parent turn 2: final reply
        let (mut s7, _) = listener.accept().await.expect("accept 7");
        capture(read_http_req(&mut s7).await);
        let r7 = sse_text_reply("Verification failed as expected.");
        s7.write_all(sse_resp(&r7).as_bytes()).await.expect("w7");
    });

    let ctx = AppContext::open_in_memory().expect("app context");
    ctx.store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-r14c".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");

    let conv = ctx
        .create_conversation(Some("R14c Strict Verifier".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    ctx.bind_workspace(&conv.id, Some(ws_dir.path().to_str().expect("ws path")))
        .expect("bind");
    ctx.set_conversation_permission(&conv.id, PermissionMode::Auto)
        .expect("perm");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prep) = ctx
        .runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Delegate README check".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
        })
        .expect("prep");
    let _outcome = ctx.runner.execute_run(prep, sink).await.expect("run");
    server.await.expect("server");

    let reqs = captured_reqs.lock().expect("lock");
    assert_eq!(reqs.len(), 7, "expected 7 HTTP turns (including rework after plain PASS failed)");

    // Researcher tool declarations must include workspace_read_file/glob/grep and EXCLUDE edit/write/terminal.
    let worker_req = &reqs[1];
    assert!(worker_req.contains("\"workspace_read_file\""));
    assert!(worker_req.contains("\"workspace_glob\""));
    assert!(worker_req.contains("\"workspace_grep\""));
    assert!(!worker_req.contains("\"workspace_edit_file\""));
    assert!(!worker_req.contains("\"workspace_write_file\""));
    assert!(!worker_req.contains("\"workspace_terminal_exec\""));

    // Verifier tool declarations must also EXCLUDE edit/write/terminal.
    let verifier_req = &reqs[3];
    assert!(!verifier_req.contains("\"workspace_edit_file\""));
    assert!(!verifier_req.contains("\"workspace_write_file\""));
    assert!(!verifier_req.contains("\"workspace_terminal_exec\""));

    // Parent turn 2 must receive DelegateToolPayload with verified=false and status=incomplete!
    let parent_turn2 = &reqs[6];
    let body_start = parent_turn2.find("\r\n\r\n").expect("http body") + 4;
    let body_val: serde_json::Value =
        serde_json::from_str(&parent_turn2[body_start..]).expect("parse req7 json");
    let tool_msg = body_val["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| m["role"] == "tool")
        .expect("tool message");
    let payload: core::tools::delegate::DelegateToolPayload =
        serde_json::from_str(tool_msg["content"].as_str().expect("tool content"))
            .expect("parse delegate payload");
    assert_eq!(payload.verified, Some(false));
    assert_eq!(payload.rework_attempts, 1);

    // Run trace MUST record the raw non-JSON verifier output ("PASS looks good").
    let traces = ctx
        .store
        .list_run_trace(None, Some(&conv.id), 200)
        .expect("traces");
    assert!(
        traces
            .iter()
            .any(|t| t.role.as_deref() == Some("verifier") && t.summary.contains("PASS looks good")),
        "run_trace must record raw non-JSON verifier output 'PASS looks good', got: {traces:#?}"
    );
    });
}

#[test]
fn r14c_read_only_roles_blocked_from_write_and_edit_at_runtime_and_v2_worker_json_parsed() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let ws_dir = tempfile::tempdir().expect("ws tempdir");
        let target_file = ws_dir.path().join("notes.txt");
        std::fs::write(&target_file, "ORIGINAL_CONTENT\n").expect("write notes");

        let server = tokio::spawn(async move {
            // 1. Parent turn 1: delegate to researcher (no acceptance_criteria)
            let (mut s1, _) = listener.accept().await.expect("a1");
            let _ = read_http_req(&mut s1).await;
            let r1 = sse_tool_call(
                "call_del_ro",
                "delegate",
                serde_json::json!({
                    "task": "Inspect notes.txt",
                    "role": "researcher"
                }),
            );
            s1.write_all(sse_resp(&r1).as_bytes()).await.expect("w1");

            // 2. Researcher tries to call workspace_write_file AND workspace_edit_file (both MUST be blocked!)
            let (mut s2, _) = listener.accept().await.expect("a2");
            let _ = read_http_req(&mut s2).await;
            let r2 = sse_tool_call(
                "call_bad_write",
                "workspace_write_file",
                serde_json::json!({ "path": "notes.txt", "content": "HACKED\n" }),
            );
            s2.write_all(sse_resp(&r2).as_bytes()).await.expect("w2");

            // 3. Researcher gets blocked error, tries workspace_edit_file too (MUST be blocked!)
            let (mut s3, _) = listener.accept().await.expect("a3");
            let req3 = read_http_req(&mut s3).await;
            assert!(
                req3.contains("not permitted for sub-agent role"),
                "workspace_write_file must be rejected for researcher, got: {req3}"
            );
            let r3 = sse_tool_call(
                "call_bad_edit",
                "workspace_edit_file",
                serde_json::json!({
                    "path": "notes.txt",
                    "old_string": "ORIGINAL_CONTENT",
                    "new_string": "HACKED"
                }),
            );
            s3.write_all(sse_resp(&r3).as_bytes()).await.expect("w3");

            // 4. Researcher replies with v2 JSON status=completed but empty evidence (no real file read)
            let (mut s4, _) = listener.accept().await.expect("a4");
            let req4 = read_http_req(&mut s4).await;
            assert!(
                req4.contains("not permitted for sub-agent role"),
                "workspace_edit_file must be rejected for researcher, got: {req4}"
            );
            let r4 = sse_text_reply(
                r#"{"status":"completed","summary":"Attempted edits were blocked.","evidence":["ref_fabricated_999"],"unverified":["content"],"blockers":["read-only role"]}"#,
            );
            s4.write_all(sse_resp(&r4).as_bytes()).await.expect("w4");

            // 5. Parent turn 2: receives parsed v2 payload
            let (mut s5, _) = listener.accept().await.expect("a5");
            let req5 = read_http_req(&mut s5).await;
            assert!(req5.contains("Attempted edits were blocked."));
            assert!(req5.contains("Blockers: read-only role"));
            let r5 = sse_text_reply("Confirmed read-only boundary.");
            s5.write_all(sse_resp(&r5).as_bytes()).await.expect("w5");
        });

        let ctx = AppContext::open_in_memory().expect("app context");
        ctx.store
            .save_config(&GlobalConfig {
                gateway_base_url: format!("http://{addr}/v1"),
                api_key: "sk-r14c-ro".to_string(),
                default_model: "gpt-4.1".to_string(),
                ..Default::default()
            })
            .expect("cfg");
        let conv = ctx
            .create_conversation(Some("R14c RO".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        ctx.bind_workspace(&conv.id, Some(ws_dir.path().to_str().expect("ws path")))
            .expect("bind");
        ctx.set_conversation_permission(&conv.id, PermissionMode::Auto)
            .expect("perm");

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
        let (_, prep) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Delegate inspect".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
            })
            .expect("prep");
        let _outcome = ctx.runner.execute_run(prep, sink).await.expect("run");
        server.await.expect("server");

        assert_eq!(
            std::fs::read_to_string(&target_file).expect("read notes"),
            "ORIGINAL_CONTENT\n",
            "read-only researcher must NEVER mutate workspace file"
        );
    });
}
