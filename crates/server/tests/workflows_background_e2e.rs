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
//! 5. Real-time `BackgroundTaskUpdated` broadcasts + `<1s` `CancelBackgroundTask` killing live `node wait-child.cjs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app::Command;
use kernel::{
    BackgroundTaskInfo, BackgroundTaskKind, Conversation, GlobalConfig, PermissionMode, RunEvent,
    RunTraceEvent, SendMessageRequest, TerminalExecRequest, WorkflowPlanStep, WorkflowStage,
    WorkflowState, WorkspaceStatus,
};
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
    fs::write(
        dist.join("index.html"),
        "<!doctype html><html><body>noexp</body></html>",
    )
    .expect("write index");
    dist
}

#[tokio::test]
async fn round3_v040_full_grounding_workflow_and_background_tasks_e2e() {
    let dir = tempdir().expect("tempdir");
    let repo_dir = dir.path().join("r3-full-repo");
    init_real_git_repo(&repo_dir);
    let dist_dir = write_minimal_dist(dir.path());
    let peer = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen for Responses");
    let ctx = support::open(dir.path(), peer.local_addr().expect("address"));
    let mut events_rx = ctx.subscribe_events_from(None).rx;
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
        responses::tool_call(
            "c_rbe_blocked",
            "workspace_write_file",
            r#"{"path":"src/app.txt","content":"unread write"}"#,
        ),
        responses::tool_call(
            "c_rbe_read",
            "workspace_read_file",
            r#"{"path":"src/app.txt"}"#,
        ),
        responses::tool_call(
            "c_rbe_write",
            "workspace_write_file",
            r#"{"path":"src/app.txt","content":"v2\n"}"#,
        ),
        responses::completed(
            "resp_text_1",
            responses::message("I modified `src/app.txt` and all tests passed."),
        ),
        responses::completed("resp_text_2", responses::message("测试已通过，0 failed。")),
        responses::tool_call(
            "c_strict_test",
            "workspace_terminal_exec",
            r#"{"command":"node --test smoke.test.mjs"}"#,
        ),
        responses::completed(
            "resp_text_3",
            responses::message("Tests passed cleanly after running node --test smoke.test.mjs."),
        ),
    ];
    let (captured_requests, gateway_handle) = responses::scripted(peer, scripts);

    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("cfg");
    cfg.gateway_transport = kernel::GatewayTransport::Http;
    cfg.api_key = "test-key".to_string();
    cfg.default_permission_mode = PermissionMode::Collaborate;
    cfg.command_allow_prefixes = vec![
        "node --test:*".to_string(),
        "node wait-child.cjs:*".to_string(),
    ];
    cfg.strict_grounding = false;
    assert_eq!(
        post_cmd(
            port,
            &auth_headers,
            &Command::SaveConfig {
                config: cfg.clone()
            }
        )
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
                active_model: Some(kernel::DEFAULT_MODEL_ID.into()),
                skill_id: None,
                workspace_root: None,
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
        let requests = captured_requests.lock().expect("gateway requests");
        let payload = &requests[0];
        let instructions = payload["instructions"].as_str().expect("instructions");
        assert!(!instructions.contains(r#"<untrusted_project_context layer="L4">"#));
        assert!(!instructions.contains("</untrusted_project_context>"));
        assert!(!instructions.contains("ALWAYS verify via node --test smoke.test.mjs"));
        let input = payload["input"].as_array().expect("Responses input");
        let find_user_text = |needles: &[&str]| {
            input.iter().position(|message| {
                message["role"] == "user"
                    && message["content"]
                        .as_array()
                        .expect("user content")
                        .iter()
                        .any(|part| {
                            part["type"] == "input_text"
                                && part["text"].as_str().is_some_and(|text| {
                                    needles.iter().all(|needle| text.contains(needle))
                                })
                        })
            })
        };
        let ctx_pos = find_user_text(&[
            r#"<untrusted_project_context layer="L4">"#,
            "ALWAYS verify via node --test smoke.test.mjs",
        ])
        .expect("CLAUDE.md folded into user context");
        let history_pos =
            find_user_text(&["Edit src/app.txt"]).expect("current user message present");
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
        .await
        .body,
    )
    .expect("run2");
    let trace2 = wait_for_run_completed(port, &auth_headers, &run2.run_id).await;
    assert!(
        trace2.iter().any(|t| t.event == "grounding_strict_retry"),
        "strict_grounding=true must trigger single verification retry pass"
    );
    assert_eq!(captured_requests.lock().expect("gateway capture").len(), 7);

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
                expected_updated_at: None,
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
    assert!(
        verified_wf.steps[0].done,
        "Verify must execute real verify_cmd"
    );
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

    // 5. Real <1s CancelBackgroundTask on live `node wait-child.cjs` terminal task
    //    (The explicit command prefix permits this child in Collaborate mode)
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
    shell::prepare_waiting_child(&repo_dir);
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
                    command: "node wait-child.cjs".to_string(),
                    timeout_secs: Some(60),
                },
            },
        )
        .await
    });

    shell::wait_for_child(&repo_dir).await;

    let bg_list: Vec<BackgroundTaskInfo> = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::ListBackgroundTasks)
            .await
            .body,
    )
    .expect("bg list");
    assert!(bg_list
        .iter()
        .any(|t| t.kind == BackgroundTaskKind::AgentRun));
    assert!(bg_list
        .iter()
        .any(|t| t.kind == BackgroundTaskKind::Workflow));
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
        "CancelBackgroundTask must kill node wait-child.cjs in < 1s"
    );
    assert_eq!(exec_resp.status, 409);

    gateway_handle.await.expect("all Responses requests served");
    srv.shutdown().await.expect("shutdown server");
}
