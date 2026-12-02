//! Round 3 v0.4.0 Phase 1C End-to-End Integration Suite (#200):
//!
//! Uses a REAL `drivers::LocalWorkspaceHost` against a REAL temporary `git init` repository,
//! a REAL loopback HTTP shell (`POST /api/command`), direct `AppContext`, and a local HTTP
//! Responses gateway to prove the full Phase 1 workspace + 4-tier permission + terminal loop:
//! 1. Bind workspace -> inspect `CLAUDE.md` -> create isolated Git Worktree (`feat/e2e-p1c`)
//! 2. `Plan` mode hard-blocks Agent `workspace_write_file` (`PRM-010`)
//! 3. `Supervised` mode: Agent `workspace_read_file` auto-allows -> `workspace_write_file` gates
//!    at `AskGate` -> `workspace_terminal_exec` #1 gates at `AskGate` & approves with
//!    `AllowSessionPrefix { prefix: "git cat-file:*" }` -> `workspace_terminal_exec` #2 passes with zero prompt
//! 4. `GetGitDiff` + non-destructive `CreateCheckpoint` + `RollbackCheckpoint` removes post-checkpoint files
//! 5. `<1s` `CancelTerminalCommand` kills a real silent `node wait-child.cjs` child process group via HTTP `/api/command`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app::diagnose::DiagnoseReport;
use app::local_folders::BrowseLocalDirsResult;
use app::Command;
use kernel::{
    AskDecision, AskRequest, Conversation, GitCheckpoint, GlobalConfig, PermissionMode,
    RunTraceEvent, SendMessageRequest, TerminalExecRequest, WorkspaceStatus,
};
use noexp_core::guard::workspace_files::WorkspaceFileContent;
use noexp_core::run::prepare::RunStartedResponse;
use server::start_server_with_context;
use tempfile::tempdir;
use tokio::net::TcpListener;

#[path = "../../../tests/support/responses.rs"]
mod responses;
#[path = "support/commands.rs"]
mod shell;
#[allow(dead_code)] // each binary uses a subset of the shared fixture
#[path = "../../../tests/support/application.rs"]
mod support;
use shell::{open_session, post_cmd};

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
            assert_eq!(
                resolve_resp.status, 200,
                "resolve failed: {}",
                resolve_resp.body
            );
            return req;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for pending approval");
}

fn init_real_git_repo(repo_dir: &Path) {
    fs::create_dir_all(repo_dir).expect("mkdir repo");
    fs::write(
        repo_dir.join("CLAUDE.md"),
        "# Project Rules\nRead before edit.\n",
    )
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
    fs::write(
        dist.join("index.html"),
        "<!doctype html><html><body>noexp</body></html>",
    )
    .expect("write index");
    dist
}

#[tokio::test]
async fn round3_phase1c_real_workspace_permissions_terminal_and_checkpoint_e2e() {
    let dir = tempdir().expect("tempdir");
    let repo_dir = dir.path().join("project-repo");
    init_real_git_repo(&repo_dir);
    let dist_dir = write_minimal_dist(dir.path());
    let peer = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen for Responses");
    let ctx = support::open(dir.path(), peer.local_addr().expect("address"));
    let direct_ctx = ctx.clone();

    let srv = start_server_with_context(ctx, dist_dir, 0, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let (origin, cookie, csrf) = open_session(port).await;
    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-CSRF", csrf.as_str()),
    ];

    // Responses turns:
    // Run 1 (Plan mode): attempts workspace_write_file -> blocked with PRM-010 -> replies
    // Run 2 (Supervised mode):
    //   turn 1: workspace_read_file (auto-allowed)
    //   turn 2: workspace_write_file (AskGate -> ApproveOnce)
    //   turn 3: workspace_terminal_exec "git cat-file -p HEAD:notes.txt" (AskGate -> AllowSessionPrefix "git cat-file:*")
    //   turn 4: workspace_terminal_exec "git cat-file -t HEAD" (auto-allowed by session prefix!)
    //   turn 5: final reply
    let scripts = vec![
        responses::tool_call(
            "call_plan_write",
            "workspace_write_file",
            r#"{"path":"notes.txt","content":"forbidden in plan"}"#,
        ),
        responses::completed(
            "resp_text_1",
            responses::message("Plan mode blocked write as expected."),
        ),
        responses::tool_call(
            "call_sup_read",
            "workspace_read_file",
            r#"{"path":"notes.txt"}"#,
        ),
        responses::tool_call(
            "call_sup_write",
            "workspace_write_file",
            r#"{"path":"notes.txt","content":"updated in worktree\n"}"#,
        ),
        responses::tool_call(
            "call_sup_term1",
            "workspace_terminal_exec",
            r#"{"command":"git cat-file -p HEAD:notes.txt"}"#,
        ),
        responses::tool_call(
            "call_sup_term2",
            "workspace_terminal_exec",
            r#"{"command":"git cat-file -t HEAD"}"#,
        ),
        responses::completed(
            "resp_text_2",
            responses::message("All workspace steps completed."),
        ),
    ];
    let (captured_requests, gateway_handle) = responses::scripted(peer, scripts);

    // Configure loopback scripted gateway
    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("parse config");
    cfg.gateway_transport = kernel::GatewayTransport::Http;
    cfg.api_key = "test-key".to_string();
    let save_resp = post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg }).await;
    assert_eq!(save_resp.status, 200);

    // 1. Create conversation, bind real Git repo, inspect status, create isolated Worktree
    let conv_resp = post_cmd(
        port,
        &auth_headers,
        &Command::CreateConversation {
            title: Some("Phase 1C E2E".to_string()),
            active_model: Some(kernel::DEFAULT_MODEL_ID.into()),
            skill_id: None,
            workspace_root: None,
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
    let wt_path = PathBuf::from(wt_conv.worktree_path.as_deref().expect("worktree_path set"));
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
                model: Some(kernel::DEFAULT_MODEL_ID.into()),
                enable_thinking: false,
                enable_browser: false,
                skill_id: None,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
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
                content: "Read, edit notes.txt, and inspect Git objects twice".to_string(),
                attachments: Vec::new(),
                model: Some(kernel::DEFAULT_MODEL_ID.into()),
                enable_thinking: false,
                enable_browser: false,
                skill_id: None,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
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

    // Second git cat-file command must pass WITHOUT a third AskGate approval!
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
    assert_eq!(captured_requests.lock().expect("gateway capture").len(), 7);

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

    // 5. Real <1s CancelTerminalCommand on silent `node wait-child.cjs` via HTTP `/api/command`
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
    shell::prepare_waiting_child(&wt_path);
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
                    command: "node wait-child.cjs".to_string(),
                    timeout_secs: Some(60),
                },
            },
        )
        .await
    });

    shell::wait_for_child(&wt_path).await;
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
    assert!(
        cancelled,
        "CancelTerminalCommand must return true for active node wait-child.cjs"
    );

    let exec_resp = exec_task.await.expect("join exec task");
    let cancel_elapsed = cancel_started.elapsed();
    assert!(
        cancel_elapsed < Duration::from_secs(1),
        "CancelTerminalCommand must terminate node wait-child.cjs within 1s (took {cancel_elapsed:?})"
    );
    assert_eq!(
        exec_resp.status, 409,
        "cancelled exec must return 409: {}",
        exec_resp.body
    );
    assert!(
        exec_resp.body.contains("RUN-499"),
        "cancelled exec must carry structured RUN-499 code: {}",
        exec_resp.body
    );

    gateway_handle.await.expect("all Responses requests served");
    srv.shutdown().await.expect("shutdown server");
}

#[tokio::test]
async fn authenticated_http_folder_picker_and_escape_encoded_five_mib_save() {
    let profile = tempdir().expect("temporary server profile");
    let project = profile.path().join("local-project");
    fs::create_dir(&project).expect("real project folder");
    let peer = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("test address");
    let ctx = support::open(profile.path(), peer.local_addr().expect("address"));
    let server = start_server_with_context(ctx, profile.path().into(), 0, None)
        .await
        .expect("start isolated HTTP server");
    let port = server.port();
    let (origin, cookie, csrf) = open_session(port).await;
    let auth = [
        ("Cookie", cookie.as_str()),
        ("X-Noexp-Csrf", csrf.as_str()),
        ("Origin", origin.as_str()),
    ];
    let browse = Command::BrowseLocalDirectories {
        path: Some(profile.path().to_str().unwrap().to_owned()),
    };
    assert_eq!(
        post_cmd(port, &[("Origin", origin.as_str())], &browse)
            .await
            .status,
        401
    );
    assert_eq!(
        post_cmd(
            port,
            &[("Cookie", cookie.as_str()), ("Origin", origin.as_str())],
            &browse
        )
        .await
        .status,
        403
    );
    let dirs = post_cmd(port, &auth, &browse).await;
    assert_eq!(dirs.status, 200, "{}", dirs.body);
    let listing: BrowseLocalDirsResult =
        serde_json::from_str(&dirs.body).expect("actual directories");
    assert!(listing
        .directories
        .iter()
        .any(|dir| dir.name == "local-project" && !dir.is_git_repo));
    assert_eq!(
        post_cmd(port, &auth, &Command::PickNativeFolder)
            .await
            .status,
        404
    );
    let result = post_cmd(
        port,
        &auth,
        &Command::CreateConversation {
            title: None,
            active_model: None,
            skill_id: None,
            workspace_root: None,
        },
    )
    .await;
    assert_eq!(result.status, 200);
    let conversation: Conversation =
        serde_json::from_str(&result.body).expect("created conversation");
    assert_eq!(
        post_cmd(
            port,
            &auth,
            &Command::BindWorkspace {
                conversation_id: conversation.id.clone(),
                workspace_root: Some(project.to_str().unwrap().to_owned())
            }
        )
        .await
        .status,
        200
    );
    assert_eq!(
        post_cmd(
            port,
            &auth,
            &Command::SetConversationPermission {
                conversation_id: conversation.id.clone(),
                mode: PermissionMode::Collaborate
            }
        )
        .await
        .status,
        200
    );
    let text = "\u{0001}".repeat(5 * 1024 * 1024);
    let written = post_cmd(
        port,
        &auth,
        &Command::WriteWorkspaceFile {
            conversation_id: conversation.id.clone(),
            rel_path: "escaped.txt".into(),
            content: text.clone(),
            expected_revision: None,
        },
    )
    .await;
    assert_eq!(written.status, 200, "HTTP rejected maximum valid file");
    drop(written);
    assert_eq!(
        fs::read(project.join("escaped.txt")).expect("persisted bytes"),
        text.as_bytes()
    );
    let reopened = post_cmd(
        port,
        &auth,
        &Command::ReadWorkspaceFile {
            conversation_id: conversation.id,
            rel_path: "escaped.txt".into(),
            committed: None,
        },
    )
    .await;
    assert_eq!(reopened.status, 200);
    let read: WorkspaceFileContent = serde_json::from_str(&reopened.body).expect("HTTP read");
    assert_eq!(read.revision, Some(kernel::sha256_hex(text.as_bytes())));
    server.shutdown().await.expect("stop isolated server");
}
