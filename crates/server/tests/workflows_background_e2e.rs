//! Round 3 v0.4.0 Full-Stack End-to-End Integration Suite (#211):
//!
//! Exercises the complete v0.4.0 upgrade across BOTH the loopback HTTP shell (`POST /api/command`)
//! and direct `AppContext` against a REAL `drivers::LocalWorkspaceHost` and a REAL temporary
//! `git init` repository:
//! 1. `CLAUDE.md` + Git status `<untrusted_project_context>` anchoring verified in actual gateway payload
//! 2. Code-level Read-Before-Edit (`GRD-040`) blocking unread edits -> allowing after `workspace_read_file`
//! 3. Grounded Completion Gate:
//!    - `strict_grounding = false`: unverified "tests passed" claim populates `RunDonePayload.grounding_warnings` & `WorkflowState`
//!    - `strict_grounding = true`: unverified claim triggers 1-pass `grounding_strict_retry`, model runs a real passing `node --test` command, and final `RunDonePayload.grounding_warnings` clears to empty!
//! 4. Plan-First Workflow (`Plan -> AwaitingApproval -> Approve (auto GitCheckpoint + permission upgrade) -> Execute -> Verify (real verify_cmd) -> Rollback`)
//! 5. Real-time `BackgroundTaskUpdated` broadcasts + `<1s` `CancelBackgroundTask` killing live `sleep 30`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::AppContext;
use kernel::{
    BackgroundTaskInfo, BackgroundTaskKind, Command, Conversation, GlobalConfig, RunEvent,
    PermissionMode, RunStartedResponse, RunTraceEvent, SendMessageRequest, TerminalExecRequest,
    WorkflowPlanStep, WorkflowStage, WorkflowState, WorkspaceStatus,
};
use serde_json::{json, Value};
use server::{start_server_with_context, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct HttpResp {
    status: u16,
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
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n"
    );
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
    stream.write_all(&bytes).await.expect("write HTTP request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read HTTP response");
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
        body: decoded,
    }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((len_hex, after)) = rest.split_once("\r\n") {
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

async fn post_cmd(port: u16, headers: &[(&str, &str)], cmd: &Command) -> HttpResp {
    let body = serde_json::to_string(cmd).expect("serialize command");
    raw_http(port, "POST", "/api/command", headers, Some(&body)).await
}

async fn unlock_http_shell(port: u16, access_code: &str) -> (String, String, String) {
    let origin = format!("http://127.0.0.1:{port}");
    let body_str = json!({ "token": access_code }).to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let req = format!(
        "POST /api/auth/exchange HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body_str.len(),
        body_str
    );
    stream.write_all(req.as_bytes()).await.expect("write");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let text = String::from_utf8_lossy(&raw);
    let (head, body_part) = text.split_once("\r\n\r\n").expect("split");
    let mut cookie = String::new();
    for line in head.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("set-cookie") {
                if let Some(pair) = v.trim().split(';').next() {
                    if pair.starts_with(&format!("noexp_session_{port}=")) {
                        cookie = pair.to_string();
                    }
                }
            }
        }
    }
    let body_clean = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };
    let parsed: Value = serde_json::from_str(&body_clean).expect("exchange json");
    let csrf = parsed["csrfToken"].as_str().expect("csrf").to_string();
    assert!(!cookie.is_empty(), "must receive session cookie");
    (origin, cookie, csrf)
}

fn sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let chunk1 = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": { "name": name, "arguments": args_json }
                }]
            },
            "finish_reason": null
        }]
    });
    let chunk2 = json!({
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

fn sse_text_reply(text: &str) -> String {
    let chunk1 = json!({
        "choices": [{ "index": 0, "delta": { "content": text }, "finish_reason": null }]
    });
    let chunk2 = json!({
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }]
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

async fn spawn_capturing_gateway(
    scripts: Vec<String>,
) -> (
    String,
    Arc<Mutex<Vec<String>>>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind scripted gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let captured = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured_c = Arc::clone(&captured);
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_c = Arc::clone(&counter);
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 131_072];
            let Ok(n) = sock.read(&mut buf).await else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
            captured_c
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(req_text);
            let idx = counter_c.fetch_add(1, Ordering::SeqCst);
            let sse_body = scripts
                .get(idx)
                .cloned()
                .unwrap_or_else(|| sse_text_reply("Fallback."));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
        }
    });
    (format!("http://{addr}/v1"), captured, counter, handle)
}

async fn wait_for_run_completed(
    port: u16,
    headers: &[(&str, &str)],
    run_id: &str,
) -> Vec<RunTraceEvent> {
    for _ in 0..200 {
        let resp = post_cmd(
            port,
            headers,
            &Command::GetRunTrace {
                run_id: Some(run_id.to_string()),
                conversation_id: None,
                limit: Some(200),
            },
        )
        .await;
        assert_eq!(resp.status, 200, "get_run_trace failed: {}", resp.body);
        let events: Vec<RunTraceEvent> = serde_json::from_str(&resp.body).expect("parse trace");
        if events
            .iter()
            .any(|e| e.event == "run_completed" || e.phase == "failed")
        {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("run {run_id} did not finish within timeout");
}

fn init_real_git_repo(repo_dir: &Path) {
    fs::create_dir_all(repo_dir.join("src")).expect("mkdir src");
    fs::write(
        repo_dir.join("CLAUDE.md"),
        "# Anchor Rule\nALWAYS verify via node --test smoke.test.mjs\n",
    )
    .expect("write CLAUDE.md");
    fs::write(repo_dir.join("src/app.txt"), "v1\n").expect("write app.txt");
    fs::write(
        repo_dir.join("smoke.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('smoke', () => assert.equal(1 + 1, 2));\n",
    )
    .expect("write smoke.test.mjs");
    for args in [
        vec!["init"],
        vec!["config", "user.email", "full-e2e@noexp.local"],
        vec!["config", "user.name", "noexp-full-e2e"],
        vec!["add", "."],
        vec!["commit", "-m", "initial commit"],
    ] {
        let status = std::process::Command::new("git")
            .args(&args)
            .current_dir(repo_dir)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed");
    }
}

fn write_minimal_dist(dir: &Path) -> PathBuf {
    let dist = dir.join("dist");
    fs::create_dir_all(&dist).expect("mkdir dist");
    fs::write(dist.join("index.html"), "<!doctype html><html><body>noexp</body></html>")
        .expect("write index");
    dist
}

#[tokio::test]
async fn round3_v040_full_grounding_workflow_and_background_tasks_e2e() {
    let dir = tempdir().expect("tempdir");
    let repo_dir = dir.path().join("r3-full-repo");
    init_real_git_repo(&repo_dir);
    let dist_dir = write_minimal_dist(dir.path());
    let db_path = dir.path().join("round3-full.db");

    let ctx = AppContext::open(db_path.clone()).expect("open AppContext");
    let mut events_rx = ctx.subscribe_events_from(None).rx;
    let direct_ctx = ctx.clone();

    let srv_cfg = ServerConfig {
        db_path,
        dist_dir,
        port: 0,
        ..ServerConfig::default()
    };
    let srv = start_server_with_context(ctx, srv_cfg.dist_dir, srv_cfg.port, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let (origin, cookie, csrf) = unlock_http_shell(port, srv.access_code()).await;
    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-CSRF", csrf.as_str()),
    ];

    // Scripted gateway turns:
    // Run 1 (strict_grounding=false, AutoEdit):
    //   [0] workspace_write_file("src/app.txt") WITHOUT reading -> blocked by GRD-040!
    //   [1] workspace_read_file("src/app.txt") -> succeeds
    //   [2] workspace_write_file("src/app.txt", "v2\n") -> succeeds
    //   [3] Unverified claim: "I updated `src/app.txt` and all tests passed!" (no test ran!) -> Done has grounding_warnings!
    // Run 2 (strict_grounding=true, Auto):
    //   [4] Unverified claim: "测试已通过，0 failed" -> triggers grounding_strict_retry!
    //   [5] Follow-up turn executes real `node --test smoke.test.mjs` (exit=0!)
    //   [6] Grounded final reply: "All tests passed after verification." -> Done has ZERO grounding_warnings!
    let scripts = vec![
        sse_tool_call(
            "c_rbe_blocked",
            "workspace_write_file",
            r#"{"path":"src/app.txt","content":"unread write"}"#,
        ),
        sse_tool_call("c_rbe_read", "workspace_read_file", r#"{"path":"src/app.txt"}"#),
        sse_tool_call(
            "c_rbe_write",
            "workspace_write_file",
            r#"{"path":"src/app.txt","content":"v2\n"}"#,
        ),
        sse_text_reply("I modified `src/app.txt` and all tests passed."),
        sse_text_reply("测试已通过，0 failed。"),
        sse_tool_call(
            "c_strict_test",
            "workspace_terminal_exec",
            r#"{"command":"node --test smoke.test.mjs"}"#,
        ),
        sse_text_reply("Tests passed cleanly after running node --test smoke.test.mjs."),
    ];
    let (gateway_url, captured_requests, gateway_calls, gateway_handle) =
        spawn_capturing_gateway(scripts).await;

    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("cfg");
    cfg.gateway_base_url = gateway_url;
    cfg.api_key = "test-key".to_string();
    cfg.default_model = "gpt-4o".to_string();
    cfg.default_permission_mode = PermissionMode::Collaborate;
    cfg.command_allow_prefixes = vec!["node --test:*".to_string(), "sleep:*".to_string()];
    cfg.strict_grounding = false;
    assert_eq!(
        post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg.clone() })
            .await
            .status,
        200
    );

    // 1. Create conversation & bind real repo
    let conv: Conversation = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::CreateConversation {
                title: Some("Round 3 Full E2E".to_string()),
                active_model: Some("gpt-4o".to_string()),
                skill_id: None,
            },
        )
        .await
        .body,
    )
    .expect("conv");

    assert_eq!(
        post_cmd(
            port,
            &auth_headers,
            &Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo_dir.to_string_lossy().to_string()),
            },
        )
        .await
        .status,
        200
    );

    // 2. Run 1: Verify CLAUDE.md context anchoring + Read-Before-Edit GRD-040 + unverified test warning
    let run1: RunStartedResponse = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::SendMessage {
                req: SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "Edit src/app.txt".to_string(),
                    attachments: Vec::new(),
                    model: Some("gpt-4o".to_string()),
                    enable_thinking: false,
                    enable_browser: false,
                    skill_id: None,
                    reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
            },
        )
        .await
        .body,
    )
    .expect("run1");
    // Approve the Collaborate file-edit Ask with ApproveForConversation to test M5 conversation grant.
    let origin_ask = origin.clone();
    let cookie_ask = cookie.clone();
    let csrf_ask = csrf.clone();
    let ask_approver = tokio::spawn(async move {
        let headers = [
            ("Origin", origin_ask.as_str()),
            ("Cookie", cookie_ask.as_str()),
            ("X-Noexp-CSRF", csrf_ask.as_str()),
        ];
        for _ in 0..80 {
            let resp = post_cmd(port, &headers, &Command::ListPendingAsks).await;
            if let Ok(asks) = serde_json::from_str::<Vec<kernel::AskRequest>>(&resp.body) {
                if let Some(req) = asks.into_iter().next() {
                    let _ = post_cmd(
                        port,
                        &headers,
                        &Command::ResolveAsk {
                            request_id: req.request_id,
                            approved: true,
                            note: None,
                            decision: Some(kernel::AskDecision::ApproveForConversation),
                        },
                    )
                    .await;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    });
    let trace1 = wait_for_run_completed(port, &auth_headers, &run1.run_id).await;
    let _ = ask_approver.await;
    assert!(
        trace1
            .iter()
            .any(|t| t.event == "tool_error" && t.error_code.as_deref() == Some("GRD-040")),
        "first unread edit MUST trigger GRD-040 Read-Before-Edit block"
    );
    assert_eq!(
        fs::read_to_string(repo_dir.join("src/app.txt")).expect("read app.txt"),
        "v2\n",
        "edit after workspace_read_file must succeed"
    );

    // Verify gateway request #0 isolated `<untrusted_project_context layer="L4">` in a
    // `role: "user"` message (NEVER in `role: "system"`, S-08 / M20 §1) before conversation history.
    {
        let reqs = captured_requests
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let (_, json_body) = reqs[0]
            .split_once("\r\n\r\n")
            .expect("gateway req #0 must contain HTTP header/body separator");
        let payload: serde_json::Value =
            serde_json::from_str(json_body).expect("gateway req #0 body must be valid JSON");
        let messages = payload["messages"]
            .as_array()
            .expect("gateway req #0 must carry messages array");
        for msg in messages.iter().filter(|m| m["role"] == "system") {
            let content = msg["content"].as_str().unwrap_or("");
            assert!(
                !content.contains(r#"<untrusted_project_context layer="L4">"#)
                    && !content.contains("</untrusted_project_context>")
                    && !content.contains("ALWAYS verify via node --test smoke.test.mjs"),
                "S-08 violation: system prompt must NEVER include untrusted project context: {content}"
            );
        }
        let ctx_pos = messages
            .iter()
            .position(|m| {
                m["role"] == "user"
                    && m["content"]
                        .as_str()
                        .map(|c| {
                            c.contains(r#"<untrusted_project_context layer="L4">"#)
                                && c.contains("ALWAYS verify via node --test smoke.test.mjs")
                        })
                        .unwrap_or(false)
            })
            .expect("CLAUDE.md must be anchored in a role=user <untrusted_project_context layer=\"L4\"> message");
        let history_pos = messages
            .iter()
            .position(|m| {
                m["role"] == "user"
                    && m["content"]
                        .as_str()
                        .map(|c| c.contains("Edit src/app.txt"))
                        .unwrap_or(false)
            })
            .expect("user history message present");
        assert!(
            ctx_pos < history_pos,
            "project context user message ({ctx_pos}) must precede conversation history ({history_pos})"
        );
    }

    // Drain events and check RunDonePayload.grounding_warnings for Run 1
    let mut run1_done_warnings: Option<Vec<String>> = None;
    let mut saw_bg_event = false;
    while let Ok(sequenced) = events_rx.try_recv() {
        match sequenced.event {
            RunEvent::Done(d) if d.run_id == run1.run_id => {
                run1_done_warnings = Some(d.grounding_warnings);
            }
            RunEvent::BackgroundTaskUpdated(_) => saw_bg_event = true,
            _ => {}
        }
    }
    let w1 = run1_done_warnings.expect("Run 1 Done payload captured");
    assert!(
        !w1.is_empty(),
        "unverified 'all tests passed' claim must emit non-empty grounding_warnings"
    );
    assert!(saw_bg_event, "must emit BackgroundTaskUpdated for AgentRun");

    // Verify WorkflowState synced read_files and grounding_warnings
    let wf_after_r1: WorkflowState = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::GetWorkflowState {
                conversation_id: conv.id.clone(),
            },
        )
        .await
        .body,
    )
    .expect("wf after r1");
    assert!(wf_after_r1.read_files.iter().any(|f| f == "src/app.txt"));
    assert!(!wf_after_r1.grounding_warnings.is_empty());

    // 3. Run 2 with strict_grounding=true + Auto mode: triggers 1-pass grounding_strict_retry,
    //    model executes real `node --test smoke.test.mjs`, and final warnings clear to empty!
    cfg.strict_grounding = true;
    assert_eq!(
        post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg })
            .await
            .status,
        200
    );
    assert_eq!(
        post_cmd(
            port,
            &auth_headers,
            &Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Collaborate,
            },
        )
        .await
        .status,
        200
    );

    let run2: RunStartedResponse = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::SendMessage {
                req: SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: Some(run1.assistant_message_id.clone()),
                    content: "Verify tests".to_string(),
                    attachments: Vec::new(),
                    model: Some("gpt-4o".to_string()),
                    enable_thinking: false,
                    enable_browser: false,
                    skill_id: None,
                    reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
            },
        )
        .await
        .body,
    )
    .expect("run2");
    let trace2 = wait_for_run_completed(port, &auth_headers, &run2.run_id).await;
    assert!(
        trace2.iter().any(|t| t.event == "grounding_strict_retry"),
        "strict_grounding=true must trigger single verification retry pass"
    );
    assert_eq!(gateway_calls.load(Ordering::SeqCst), 7);

    let mut run2_done_warnings: Option<Vec<String>> = None;
    while let Ok(sequenced) = events_rx.try_recv() {
        if let RunEvent::Done(d) = sequenced.event {
            if d.run_id == run2.run_id {
                run2_done_warnings = Some(d.grounding_warnings);
            }
        }
    }
    assert_eq!(
        run2_done_warnings.expect("Run 2 Done captured"),
        Vec::<String>::new(),
        "real exit=0 node --test receipt must clear grounding_warnings"
    );

    // 4. Plan-First Workflow: Plan -> AwaitingApproval -> Approve (auto Checkpoint) -> Execute -> Verify -> Rollback
    let saved_wf: WorkflowState = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::SaveWorkflowPlan {
                state: WorkflowState {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Plan,
                    summary: "Verify smoke test & checkpoint".to_string(),
                    steps: vec![WorkflowPlanStep {
                        id: "step-smoke".to_string(),
                        title: "Run smoke test".to_string(),
                        done: false,
                        verify_cmd: Some("node --test smoke.test.mjs".to_string()),
                        ..Default::default()
                    }],
                    read_files: vec!["src/app.txt".to_string()],
                    ..Default::default()
                },
            },
        )
        .await
        .body,
    )
    .expect("save wf");
    assert_eq!(saved_wf.stage, WorkflowStage::AwaitingApproval);

    let approved_wf: WorkflowState = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::ApproveWorkflowPlan {
                conversation_id: conv.id.clone(),
            },
        )
        .await
        .body,
    )
    .expect("approve wf");
    assert_eq!(approved_wf.stage, WorkflowStage::Execute);

    let ws_status: WorkspaceStatus = direct_ctx
        .get_workspace_status(&conv.id)
        .await
        .expect("direct status");
    let auto_cp = ws_status
        .checkpoints
        .iter()
        .find(|cp| cp.label.starts_with("workflow:approve:"))
        .expect("ApproveWorkflowPlan must auto-create GitCheckpoint");

    let verified_wf: WorkflowState = serde_json::from_str(
        &post_cmd(
            port,
            &auth_headers,
            &Command::AdvanceWorkflowStage {
                conversation_id: conv.id.clone(),
                stage: WorkflowStage::Verify,
            },
        )
        .await
        .body,
    )
    .expect("verify wf");
    assert!(verified_wf.steps[0].done, "Verify must execute real verify_cmd");
    assert!(verified_wf
        .verified_commands
        .iter()
        .any(|c| c.contains("node --test smoke.test.mjs")));

    // Mutate file after checkpoint, then roll back to auto-created workflow checkpoint
    fs::write(repo_dir.join("src/app.txt"), "broken\n").expect("mutate");
    assert_eq!(
        post_cmd(
            port,
            &auth_headers,
            &Command::RollbackCheckpoint {
                conversation_id: conv.id.clone(),
                checkpoint_id: auto_cp.id.clone(),
                truncate_conversation: None,
            },
        )
        .await
        .status,
        200
    );
    assert_eq!(
        fs::read_to_string(repo_dir.join("src/app.txt")).expect("restored"),
        "v2\n"
    );

    // 5. Real <1s CancelBackgroundTask on live `sleep 30` terminal task
    //    (ApproveWorkflowPlan upgraded Plan -> default Supervised; switch to Auto for unprompted sleep)
    assert_eq!(
        post_cmd(
            port,
            &auth_headers,
            &Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Collaborate,
            },
        )
        .await
        .status,
        200
    );
    let origin_c = origin.clone();
    let cookie_c = cookie.clone();
    let csrf_c = csrf.clone();
    let conv_id_c = conv.id.clone();
    let exec_task = tokio::spawn(async move {
        let headers = [
            ("Origin", origin_c.as_str()),
            ("Cookie", cookie_c.as_str()),
            ("X-Noexp-CSRF", csrf_c.as_str()),
        ];
        post_cmd(
            port,
            &headers,
            &Command::ExecuteTerminalCommand {
                req: TerminalExecRequest {
                    exec_id: Some("r3-full-sleep".to_string()),
                    conversation_id: Some(conv_id_c),
                    cwd: None,
                    command: "sleep 30".to_string(),
                    timeout_secs: Some(60),
                },
            },
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(180)).await;

    let bg_list: Vec<BackgroundTaskInfo> = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::ListBackgroundTasks)
            .await
            .body,
    )
    .expect("bg list");
    assert!(bg_list.iter().any(|t| t.kind == BackgroundTaskKind::AgentRun));
    assert!(bg_list.iter().any(|t| t.kind == BackgroundTaskKind::Workflow));
    assert!(bg_list.iter().any(|t| t.task_id == "term:r3-full-sleep"));

    let cancel_started = Instant::now();
    let cancel_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CancelBackgroundTask {
            task_id: "term:r3-full-sleep".to_string(),
        },
    )
    .await;
    assert_eq!(cancel_resp.status, 200);
    let cancelled: bool = serde_json::from_str(&cancel_resp.body).expect("cancel bool");
    assert!(cancelled);

    let exec_resp = exec_task.await.expect("join exec");
    assert!(
        cancel_started.elapsed() < Duration::from_secs(1),
        "CancelBackgroundTask must kill sleep 30 in < 1s"
    );
    assert_eq!(exec_resp.status, 409);

    gateway_handle.abort();
    srv.shutdown().await.expect("shutdown server");
}
