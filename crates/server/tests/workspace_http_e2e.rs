//! Round 3 v0.4.0 Phase 1C End-to-End Integration Suite (#200):
//!
//! Uses a REAL `drivers::LocalWorkspaceHost` against a REAL temporary `git init` repository,
//! a REAL loopback HTTP shell (`POST /api/command`), direct `AppContext`, and a scripted fake
//! OpenAI gateway to prove the full Phase 1 workspace + 4-tier permission + terminal loop:
//! 1. Bind workspace -> inspect `CLAUDE.md` -> create isolated Git Worktree (`feat/e2e-p1c`)
//! 2. `Plan` mode hard-blocks Agent `workspace_write_file` (`PRM-010`)
//! 3. `Supervised` mode: Agent `workspace_read_file` auto-allows -> `workspace_write_file` gates
//!    at `AskGate` -> `workspace_terminal_exec` #1 gates at `AskGate` & approves with
//!    `AllowSessionPrefix { prefix: "git status:*" }` -> `workspace_terminal_exec` #2 passes with zero prompt
//! 4. `GetGitDiff` + non-destructive `CreateCheckpoint` + `RollbackCheckpoint` removes post-checkpoint files
//! 5. `<1s` `CancelTerminalCommand` kills a real silent `sleep 30` child process group via HTTP `/api/command`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::AppContext;
use kernel::{
    AskDecision, AskRequest, Command, Conversation, DiagnoseReport, GitCheckpoint,
    GlobalConfig, PermissionMode, RunStartedResponse, RunTraceEvent, SendMessageRequest,
    TerminalExecRequest, WorkspaceStatus,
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

async fn unlock_http_shell_with_cookie(port: u16, access_code: &str) -> (String, String, String) {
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
    let body_clean = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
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

async fn spawn_scripted_gateway(
    scripts: Vec<String>,
) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind scripted gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_c = Arc::clone(&counter);
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 65536];
            let Ok(n) = sock.read(&mut buf).await else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let idx = counter_c.fetch_add(1, Ordering::SeqCst);
            let sse_body = scripts
                .get(idx)
                .cloned()
                .unwrap_or_else(|| sse_text_reply("Done."));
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
    (format!("http://{addr}/v1"), counter, handle)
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

async fn wait_and_resolve_pending_approval(
    port: u16,
    headers: &[(&str, &str)],
    decision: AskDecision,
) -> AskRequest {
    for _ in 0..160 {
        let resp = post_cmd(port, headers, &Command::ListPendingAsks).await;
        assert_eq!(resp.status, 200);
        let pending: Vec<AskRequest> = serde_json::from_str(&resp.body).expect("pending");
        if let Some(req) = pending.into_iter().next() {
            let resolve_resp = post_cmd(
                port,
                headers,
                &Command::ResolveAsk {
                    request_id: req.request_id.clone(),
                    approved: true,
                    note: None,
                    decision: Some(decision),
                },
            )
            .await;
            assert_eq!(resolve_resp.status, 200, "resolve failed: {}", resolve_resp.body);
            return req;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for pending approval");
}

fn init_real_git_repo(repo_dir: &Path) {
    fs::create_dir_all(repo_dir).expect("mkdir repo");
    fs::write(repo_dir.join("CLAUDE.md"), "# Project Rules\nRead before edit.\n")
        .expect("write CLAUDE.md");
    fs::write(repo_dir.join("notes.txt"), "initial line\n").expect("write notes.txt");
    for args in [
        vec!["init"],
        vec!["config", "user.email", "e2e@noexp.local"],
        vec!["config", "user.name", "noexp-e2e"],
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
async fn round3_phase1c_real_workspace_permissions_terminal_and_checkpoint_e2e() {
    let dir = tempdir().expect("tempdir");
    let repo_dir = dir.path().join("project-repo");
    init_real_git_repo(&repo_dir);
    let dist_dir = write_minimal_dist(dir.path());
    let db_path = dir.path().join("round3-p1c.db");

    let ctx = AppContext::open(db_path.clone()).expect("open AppContext with LocalWorkspaceHost");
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
    let (origin, cookie, csrf) = unlock_http_shell_with_cookie(port, srv.access_code()).await;
    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-CSRF", csrf.as_str()),
    ];

    // Scripted fake gateway covering:
    // Run 1 (Plan mode): attempts workspace_write_file -> blocked with PRM-010 -> replies
    // Run 2 (Supervised mode):
    //   turn 1: workspace_read_file (auto-allowed)
    //   turn 2: workspace_write_file (AskGate -> ApproveOnce)
    //   turn 3: workspace_terminal_exec "git status --short" (AskGate -> AllowSessionPrefix "git status:*")
    //   turn 4: workspace_terminal_exec "git status --porcelain" (auto-allowed by session prefix!)
    //   turn 5: final reply
    let scripts = vec![
        sse_tool_call(
            "call_plan_write",
            "workspace_write_file",
            r#"{"path":"notes.txt","content":"forbidden in plan"}"#,
        ),
        sse_text_reply("Plan mode blocked write as expected."),
        sse_tool_call("call_sup_read", "workspace_read_file", r#"{"path":"notes.txt"}"#),
        sse_tool_call(
            "call_sup_write",
            "workspace_write_file",
            r#"{"path":"notes.txt","content":"updated in worktree\n"}"#,
        ),
        sse_tool_call(
            "call_sup_term1",
            "workspace_terminal_exec",
            r#"{"command":"git cat-file -p HEAD:notes.txt"}"#,
        ),
        sse_tool_call(
            "call_sup_term2",
            "workspace_terminal_exec",
            r#"{"command":"git cat-file -t HEAD"}"#,
        ),
        sse_text_reply("All workspace steps completed."),
    ];
    let (gateway_url, gateway_calls, gateway_handle) = spawn_scripted_gateway(scripts).await;

    // Configure loopback scripted gateway
    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("parse config");
    cfg.gateway_base_url = gateway_url;
    cfg.api_key = "test-key".to_string();
    cfg.default_model = "gpt-4o".to_string();
    let save_resp = post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg }).await;
    assert_eq!(save_resp.status, 200);

    // 1. Create conversation, bind real Git repo, inspect status, create isolated Worktree
    let conv_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CreateConversation {
            title: Some("Phase 1C E2E".to_string()),
            active_model: Some("gpt-4o".to_string()),
            skill_id: None,
        },
    )
    .await;
    assert_eq!(conv_resp.status, 200);
    let conv: Conversation = serde_json::from_str(&conv_resp.body).expect("parse conv");

    let bind_resp = post_cmd(
        port,
        &auth_headers,
        &Command::BindWorkspace {
            conversation_id: conv.id.clone(),
            workspace_root: Some(repo_dir.to_string_lossy().to_string()),
        },
    )
    .await;
    assert_eq!(bind_resp.status, 200, "bind failed: {}", bind_resp.body);

    let status_resp = post_cmd(
        port,
        &auth_headers,
        &Command::GetWorkspaceStatus {
            conversation_id: conv.id.clone(),
        },
    )
    .await;
    assert_eq!(status_resp.status, 200);
    let http_status: WorkspaceStatus = serde_json::from_str(&status_resp.body).expect("status");
    assert!(http_status.is_git_repo);
    assert!(http_status.context_files.contains(&"CLAUDE.md".to_string()));

    // Dual-shell parity check on GetWorkspaceStatus & RunDiagnose (7 real subsystem probes; no external_cli)
    let direct_status = direct_ctx
        .get_workspace_status(&conv.id)
        .await
        .expect("direct status");
    assert_eq!(http_status.root_path, direct_status.root_path);
    assert_eq!(http_status.context_files, direct_status.context_files);

    let diag: DiagnoseReport = direct_ctx.run_diagnose().await.expect("diagnose");
    assert_eq!(diag.items.len(), 7);
    assert!(!diag.items.iter().any(|i| i.subsystem == "external_cli"));

    let wt_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CreateGitWorktree {
            conversation_id: conv.id.clone(),
            branch_name: "feat/e2e-p1c".to_string(),
        },
    )
    .await;
    assert_eq!(wt_resp.status, 200, "worktree failed: {}", wt_resp.body);
    let wt_conv: Conversation = serde_json::from_str(&wt_resp.body).expect("wt conv");
    let wt_path = PathBuf::from(
        wt_conv
            .worktree_path
            .as_deref()
            .expect("worktree_path set"),
    );
    assert!(wt_path.join("notes.txt").exists());

    // 2. Plan mode blocks Agent workspace_write_file (PRM-010)
    let plan_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SetConversationPermission {
            conversation_id: conv.id.clone(),
            mode: PermissionMode::Plan,
        },
    )
    .await;
    assert_eq!(plan_resp.status, 200);

    let run1_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SendMessage {
            req: SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Try writing notes.txt in Plan mode".to_string(),
                attachments: Vec::new(),
                model: Some("gpt-4o".to_string()),
                enable_thinking: false,
                enable_browser: false,
                skill_id: None,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
        },
    )
    .await;
    assert_eq!(run1_resp.status, 200, "run1 failed: {}", run1_resp.body);
    let run1: RunStartedResponse = serde_json::from_str(&run1_resp.body).expect("run1");
    let _trace1 = wait_for_run_completed(port, &auth_headers, &run1.run_id).await;
    assert_eq!(
        fs::read_to_string(wt_path.join("notes.txt")).expect("read notes"),
        "initial line\n",
        "Plan mode MUST prevent workspace_write_file from modifying disk"
    );

    // 3. Supervised mode: read (auto) -> write (AskGate ApproveOnce) -> term1 (AllowSessionPrefix) -> term2 (auto!)
    let sup_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SetConversationPermission {
            conversation_id: conv.id.clone(),
            mode: PermissionMode::Collaborate,
        },
    )
    .await;
    assert_eq!(sup_resp.status, 200);

    let run2_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SendMessage {
            req: SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: Some(run1.assistant_message_id.clone()),
                content: "Read, edit notes.txt, and run two git status commands".to_string(),
                attachments: Vec::new(),
                model: Some("gpt-4o".to_string()),
                enable_thinking: false,
                enable_browser: false,
                skill_id: None,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
        },
    )
    .await;
    assert_eq!(run2_resp.status, 200, "run2 failed: {}", run2_resp.body);
    let run2: RunStartedResponse = serde_json::from_str(&run2_resp.body).expect("run2");

    // Approval #1: workspace_write_file -> ApproveOnce
    let write_req =
        wait_and_resolve_pending_approval(port, &auth_headers, AskDecision::ApproveOnce).await;
    assert!(write_req.summary.contains("notes.txt"));

    // Approval #2: first non-readonly git cat-file command -> AllowSessionPrefix { prefix: "git cat-file:*" }
    let term1_req = wait_and_resolve_pending_approval(
        port,
        &auth_headers,
        AskDecision::AllowSessionPrefix {
            prefix: "git cat-file:*".to_string(),
        },
    )
    .await;
    assert!(term1_req.summary.contains("git cat-file -p HEAD:notes.txt"));

    // Second git status command must pass WITHOUT a third AskGate approval!
    let trace2 = wait_for_run_completed(port, &auth_headers, &run2.run_id).await;
    assert!(trace2.iter().any(|t| t.event == "run_completed"));
    assert_eq!(
        fs::read_to_string(wt_path.join("notes.txt")).expect("read updated notes"),
        "updated in worktree\n"
    );
    assert_eq!(
        fs::read_to_string(repo_dir.join("notes.txt")).expect("base repo untouched"),
        "initial line\n",
        "Worktree isolation must keep base repo untouched"
    );
    assert_eq!(gateway_calls.load(Ordering::SeqCst), 7);

    // 4. Git Diff + Non-destructive Checkpoint + Rollback removes post-checkpoint committed file
    let diff_resp = post_cmd(
        port,
        &auth_headers,
        &Command::GetGitDiff {
            conversation_id: conv.id.clone(),
        },
    )
    .await;
    assert_eq!(diff_resp.status, 200);
    let diff_text: String = serde_json::from_str(&diff_resp.body).expect("diff");
    assert!(diff_text.contains("updated in worktree"));

    let cp_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CreateCheckpoint {
            conversation_id: conv.id.clone(),
            label: "after-notes-update".to_string(),
        },
    )
    .await;
    assert_eq!(cp_resp.status, 200, "checkpoint failed: {}", cp_resp.body);
    let cp: GitCheckpoint = serde_json::from_str(&cp_resp.body).expect("cp");

    fs::write(wt_path.join("notes.txt"), "regressed content\n").expect("mutate notes");
    fs::write(wt_path.join("extra_after_cp.txt"), "noise\n").expect("create extra file");
    for args in [
        vec!["add", "extra_after_cp.txt"],
        vec!["commit", "-m", "noise after checkpoint"],
    ] {
        let st = std::process::Command::new("git")
            .args(&args)
            .current_dir(&wt_path)
            .status()
            .expect("git commit");
        assert!(st.success());
    }

    let rb_resp = post_cmd(
        port,
        &auth_headers,
        &Command::RollbackCheckpoint {
            conversation_id: conv.id.clone(),
            checkpoint_id: cp.id.clone(),
            truncate_conversation: None,
        },
    )
    .await;
    assert_eq!(rb_resp.status, 200, "rollback failed: {}", rb_resp.body);
    assert_eq!(
        fs::read_to_string(wt_path.join("notes.txt")).expect("restored notes"),
        "updated in worktree\n"
    );
    assert!(
        !wt_path.join("extra_after_cp.txt").exists(),
        "rollback must remove files created/committed after checkpoint"
    );

    // 5. Real <1s CancelTerminalCommand on silent `sleep 30` via HTTP `/api/command`
    let auto_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SetConversationPermission {
            conversation_id: conv.id.clone(),
            mode: PermissionMode::Yolo,
        },
    )
    .await;
    assert_eq!(auto_resp.status, 200);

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
                    exec_id: Some("term-cancel-e2e".to_string()),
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
    let cancel_started = Instant::now();
    let cancel_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CancelTerminalCommand {
            exec_id: "term-cancel-e2e".to_string(),
        },
    )
    .await;
    assert_eq!(cancel_resp.status, 200);
    let cancelled: bool = serde_json::from_str(&cancel_resp.body).expect("cancel bool");
    assert!(cancelled, "CancelTerminalCommand must return true for active sleep 30");

    let exec_resp = exec_task.await.expect("join exec task");
    let cancel_elapsed = cancel_started.elapsed();
    assert!(
        cancel_elapsed < Duration::from_secs(1),
        "CancelTerminalCommand must terminate sleep 30 within 1s (took {cancel_elapsed:?})"
    );
    assert_eq!(exec_resp.status, 409, "cancelled exec must return 409: {}", exec_resp.body);
    assert!(
        exec_resp.body.contains("RUN-499"),
        "cancelled exec must carry structured RUN-499 code: {}",
        exec_resp.body
    );

    gateway_handle.abort();
    srv.shutdown().await.expect("shutdown server");
}

#[tokio::test]
async fn authenticated_http_folder_picker_and_escape_encoded_five_mib_save() {
    let profile = tempdir().expect("temporary server profile");
    let project = profile.path().join("local-project");
    fs::create_dir(&project).expect("real project folder");
    let server = server::start_server(ServerConfig {
        db_path: profile.path().join("workspace.db"),
        dist_dir: profile.path().to_owned(),
        port: 0,
        secret_backend: app::SecretBackendMode::File,
        ..ServerConfig::default()
    }).await.expect("start isolated HTTP server");
    let port = server.port();
    let (origin, cookie, csrf) = unlock_http_shell_with_cookie(port, server.bootstrap_token()).await;
    let auth = [("Cookie", cookie.as_str()), ("X-Noexp-Csrf", csrf.as_str()), ("Origin", origin.as_str())];
    let browse = Command::BrowseLocalDirectories { path: Some(profile.path().to_str().unwrap().to_owned()) };
    assert_eq!(post_cmd(port, &[("Origin", origin.as_str())], &browse).await.status,401);
    assert_eq!(post_cmd(port, &[("Cookie",cookie.as_str()),("Origin",origin.as_str())], &browse).await.status,403);
    let dirs = post_cmd(port, &auth, &browse).await;
    assert_eq!(dirs.status,200,"{}",dirs.body);
    let listing: kernel::BrowseLocalDirsResult = serde_json::from_str(&dirs.body).expect("actual directories");
    assert!(listing.directories.iter().any(|dir| dir.name=="local-project" && !dir.is_git_repo));
    assert_eq!(post_cmd(port,&auth,&Command::PickNativeFolder).await.status,404);
    let result = post_cmd(port,&auth,&Command::CreateConversation{title:None,active_model:None,skill_id:None}).await;
    assert_eq!(result.status,200);
    let conversation: Conversation = serde_json::from_str(&result.body).expect("created conversation");
    assert_eq!(post_cmd(port,&auth,&Command::BindWorkspace{conversation_id:conversation.id.clone(),workspace_root:Some(project.to_str().unwrap().to_owned())}).await.status,200);
    assert_eq!(post_cmd(port,&auth,&Command::SetConversationPermission{conversation_id:conversation.id.clone(),mode:PermissionMode::Collaborate}).await.status,200);
    let text = "\u{0001}".repeat(5*1024*1024);
    let written = post_cmd(port,&auth,&Command::WriteWorkspaceFile{conversation_id:conversation.id.clone(),rel_path:"escaped.txt".into(),content:text.clone(),expected_revision:None}).await;
    assert_eq!(written.status,200,"HTTP rejected maximum valid file");
    drop(written);
    assert_eq!(fs::read(project.join("escaped.txt")).expect("persisted bytes"),text.as_bytes());
    let reopened = post_cmd(port,&auth,&Command::ReadWorkspaceFile{conversation_id:conversation.id,rel_path:"escaped.txt".into()}).await;
    assert_eq!(reopened.status,200);
    let read:kernel::WorkspaceFileContent=serde_json::from_str(&reopened.body).expect("HTTP read");
    assert_eq!(read.revision,Some(kernel::sha256_hex(text.as_bytes())));
    server.shutdown().await.expect("stop isolated server");
}
