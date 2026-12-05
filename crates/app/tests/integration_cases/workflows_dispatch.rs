//! 职责：`crates/app` 集成测试用例模块 `workflows_dispatch`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Round 3 v0.4.0 Phase 2A `app` integration tests:
//! - Unified `BackgroundTaskTracker` across all 7 `BackgroundTaskKind` variants:
//!   registration, priority ordering (active first), live `BackgroundTaskUpdated` broadcasts,
//!   and real per-kind cancellation (including `<1s` kill of a live `sleep 30` terminal task).
//! - Plan-First Workflow state machine:
//!   `Plan` (read-only alignment) -> `AwaitingApproval` -> `ApproveWorkflowPlan`
//!   (auto Turn `GitCheckpoint` + `Plan` -> configured permission mode upgrade)
//!   -> `Execute` -> `Verify` (executes real allowlisted `verify_cmd`, records `exit=0`
//!   receipts and honest warnings for failing/blocked commands) -> `Completed` / `Cancelled`.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::AppContext;
use app::Command;
use kernel::{
    BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, Conversation, GlobalConfig,
    PermissionMode, RunEvent, TerminalExecRequest, WorkflowPlanStep, WorkflowStage, WorkflowState,
    WorkspaceStatus,
};
use tempfile::tempdir;

fn init_temp_git_repo(repo: &Path) {
    fs::create_dir_all(repo).expect("mkdir repo");
    fs::write(repo.join("README.md"), "# Workflow Repo\n").expect("write readme");
    for args in [
        vec!["init"],
        vec!["config", "user.email", "wf@noexp.local"],
        vec!["config", "user.name", "noexp-wf"],
        vec!["add", "."],
        vec!["commit", "-m", "init"],
    ] {
        let st = std::process::Command::new("git")
            .args(&args)
            .current_dir(repo)
            .status()
            .expect("run git");
        assert!(st.success(), "git {args:?} failed");
    }
}

#[test]
fn background_tracker_covers_all_seven_kinds_sorting_broadcast_and_real_cancel() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        init_temp_git_repo(&repo);

        let ctx = Arc::new(AppContext::open_in_memory().expect("open AppContext"));
        let sink = ctx.broadcast_sink();
        let mut rx = ctx.subscribe_events_from(None).rx;

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("BG Tasks".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("parse conv");

        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo.to_string_lossy().to_string()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind workspace");

        ctx.dispatch(
            Command::CreateGitWorktree {
                conversation_id: conv.id.clone(),
                branch_name: "wf-bg-yolo".to_string(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("create worktree for YOLO");

        ctx.dispatch(
            Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Yolo,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("set YOLO mode");

        // Register all 7 kinds (some completed, some active) to verify sorting & cancel hooks
        let ssh_cancelled = Arc::new(AtomicBool::new(false));
        let ssh_flag = Arc::clone(&ssh_cancelled);
        ctx.background_tracker.upsert_task(
            "agent:run-1",
            BackgroundTaskKind::AgentRun,
            "Main Agent Run",
            BackgroundTaskStatus::Completed,
            Some(conv.id.clone()),
            Some("run-1".to_string()),
            Some(100),
            Some("done".to_string()),
            "Completed",
            false,
            Some("run-1".to_string()),
            None,
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            "sub:run-2",
            BackgroundTaskKind::SubAgent,
            "Verifier Sub-Agent",
            BackgroundTaskStatus::Running,
            Some(conv.id.clone()),
            Some("run-2".to_string()),
            Some(50),
            Some("verifying".to_string()),
            "Checking tests",
            true,
            Some("run-2".to_string()),
            Some(Arc::new(|| true)),
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            "sched:job-1",
            BackgroundTaskKind::Schedule,
            "Nightly Check",
            BackgroundTaskStatus::Queued,
            Some(conv.id.clone()),
            None,
            Some(0),
            Some("queued".to_string()),
            "Waiting for runner",
            true,
            Some("job-1".to_string()),
            Some(Arc::new(|| true)),
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            "ssh:exec-1",
            BackgroundTaskKind::Ssh,
            "SSH prod-readonly",
            BackgroundTaskStatus::Running,
            Some(conv.id.clone()),
            None,
            Some(25),
            Some("running".to_string()),
            "uptime",
            true,
            Some("exec-1".to_string()),
            Some(Arc::new(move || {
                ssh_flag.store(true, Ordering::SeqCst);
                true
            })),
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            "plugin:demo",
            BackgroundTaskKind::Plugin,
            "MCP Demo Plugin",
            BackgroundTaskStatus::Completed,
            None,
            None,
            Some(100),
            Some("ready".to_string()),
            "2 tools discovered",
            false,
            Some("demo".to_string()),
            None,
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            format!("wf:{}", conv.id),
            BackgroundTaskKind::Workflow,
            "Plan-First Task",
            BackgroundTaskStatus::AwaitingApproval,
            Some(conv.id.clone()),
            None,
            Some(30),
            Some("awaiting_approval".to_string()),
            "Awaiting approval",
            true,
            Some(conv.id.clone()),
            None,
            sink.as_ref(),
        );

        // Start a REAL silent `sleep 30` managed terminal task and cancel it via CancelBackgroundTask
        let ctx_term = Arc::clone(&ctx);
        let sink_term = Arc::clone(&sink);
        let conv_id_term = conv.id.clone();
        let term_handle = tokio::spawn(async move {
            ctx_term
                .dispatch(
                    Command::ExecuteTerminalCommand {
                        req: TerminalExecRequest {
                            exec_id: Some("bg-sleep-30".to_string()),
                            conversation_id: Some(conv_id_term),
                            cwd: None,
                            command: "sleep 30".to_string(),
                            timeout_secs: Some(60),
                        },
                    },
                    sink_term,
                )
                .await
        });

        tokio::time::sleep(Duration::from_millis(160)).await;

        let listed: Vec<BackgroundTaskInfo> = serde_json::from_value(
            ctx.dispatch(Command::ListBackgroundTasks, Arc::clone(&sink))
                .await
                .expect("list background tasks"),
        )
        .expect("parse list");
        assert_eq!(listed.len(), 7, "all 7 task kinds must be tracked");
        // Verify active tasks sort strictly before completed tasks
        let first_completed_idx = listed
            .iter()
            .position(|t| t.status == BackgroundTaskStatus::Completed)
            .expect("has completed task");
        assert!(
            listed[..first_completed_idx].iter().all(|t| matches!(
                t.status,
                BackgroundTaskStatus::Running
                    | BackgroundTaskStatus::AwaitingApproval
                    | BackgroundTaskStatus::Queued
            )),
            "active tasks must be sorted ahead of terminal tasks"
        );

        // Cancel live `sleep 30` via unified CancelBackgroundTask (< 1s!)
        let cancel_started = Instant::now();
        let term_cancelled: bool = serde_json::from_value(
            ctx.dispatch(
                Command::CancelBackgroundTask {
                    task_id: "term:bg-sleep-30".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel terminal bg task"),
        )
        .expect("parse bool");
        assert!(
            term_cancelled,
            "CancelBackgroundTask must kill live terminal"
        );
        let term_res = term_handle.await.expect("join term handle");
        assert!(
            cancel_started.elapsed() < Duration::from_secs(1),
            "terminal cancellation must complete in < 1s"
        );
        assert!(
            term_res.is_err(),
            "cancelled terminal must return AppError::Cancelled"
        );

        // Cancel SSH task via callback, and verify finished task honestly returns false
        let ssh_ok: bool = serde_json::from_value(
            ctx.dispatch(
                Command::CancelBackgroundTask {
                    task_id: "ssh:exec-1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel ssh"),
        )
        .expect("parse bool");
        assert!(ssh_ok);
        assert!(ssh_cancelled.load(Ordering::SeqCst));

        let completed_cancel: bool = serde_json::from_value(
            ctx.dispatch(
                Command::CancelBackgroundTask {
                    task_id: "agent:run-1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel completed"),
        )
        .expect("parse bool");
        assert!(!completed_cancel, "completed task cannot be cancelled");

        // Verify real-time BackgroundTaskUpdated events were broadcast
        let mut bg_events = 0usize;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev.event, RunEvent::BackgroundTaskUpdated(_)) {
                bg_events += 1;
            }
        }
        assert!(
            bg_events >= 7,
            "must broadcast BackgroundTaskUpdated events"
        );
    });
}

#[test]
fn plan_first_workflow_state_machine_auto_checkpoint_verify_and_cancel() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("wf-repo");
        init_temp_git_repo(&repo);

        let ctx = AppContext::open_in_memory().expect("open AppContext");
        let sink = ctx.broadcast_sink();

        // Allow `echo:*` in global config and set default_permission_mode = Collaborate
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get cfg"),
        )
        .expect("parse cfg");
        cfg.default_permission_mode = PermissionMode::Collaborate;
        cfg.command_allow_prefixes = vec!["echo:*".to_string()];
        cfg.command_deny_prefixes = vec!["rm -rf /tmp/forbidden".to_string()];
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save cfg");

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Plan-First Feature".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("parse conv");

        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo.to_string_lossy().to_string()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind workspace");

        // Step 1: Enter Plan stage (no steps yet) -> conversation aligned to read-only Plan mode
        let plan_draft: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::SaveWorkflowPlan {
                    state: WorkflowState {
                        conversation_id: conv.id.clone(),
                        stage: WorkflowStage::Plan,
                        summary: "Drafting plan".to_string(),
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save empty plan"),
        )
        .expect("parse plan draft");
        assert_eq!(plan_draft.stage, WorkflowStage::Plan);
        assert_eq!(
            ctx.store
                .get_conversation(&conv.id)
                .expect("conv")
                .permission_mode,
            PermissionMode::Plan
        );

        // Step 2: Save structured steps -> auto-advances to AwaitingApproval
        let awaiting: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::SaveWorkflowPlan {
                    state: WorkflowState {
                        conversation_id: conv.id.clone(),
                        stage: WorkflowStage::Plan,
                        summary: "Implement feature with verification".to_string(),
                        updated_at: plan_draft.updated_at.clone(),
                        steps: vec![
                            WorkflowPlanStep {
                                id: "s1".to_string(),
                                title: "Verify allowlisted command".to_string(),
                                done: false,
                                verify_cmd: Some("echo verified-ok".to_string()),
                                ..Default::default()
                            },
                            WorkflowPlanStep {
                                id: "s2".to_string(),
                                title: "Blocked destructive verify cmd".to_string(),
                                done: false,
                                verify_cmd: Some("rm -rf /tmp/forbidden".to_string()),
                                ..Default::default()
                            },
                        ],
                        read_files: vec!["README.md".to_string()],
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save structured plan"),
        )
        .expect("parse awaiting");
        assert_eq!(awaiting.stage, WorkflowStage::AwaitingApproval);

        // Step 3: ApproveWorkflowPlan -> auto-creates Turn GitCheckpoint + upgrades Plan -> AutoEdit + Execute
        let executing: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::ApproveWorkflowPlan {
                    conversation_id: conv.id.clone(),
                    expected_updated_at: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("approve plan"),
        )
        .expect("parse executing");
        assert_eq!(executing.stage, WorkflowStage::Execute);
        assert_eq!(
            ctx.store
                .get_conversation(&conv.id)
                .expect("conv after approve")
                .permission_mode,
            PermissionMode::Collaborate,
            "ApproveWorkflowPlan must upgrade read-only Plan mode back to user execution mode"
        );
        let ws_status: WorkspaceStatus = serde_json::from_value(
            ctx.dispatch(
                Command::GetWorkspaceStatus {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("workspace status"),
        )
        .expect("parse status");
        assert!(
            ws_status
                .checkpoints
                .iter()
                .any(|cp| cp.label.starts_with("workflow:approve:")),
            "ApproveWorkflowPlan must automatically create a GitCheckpoint safety net"
        );

        // Step 4: Verify -> runs allowlisted `echo verified-ok` (marks s1 done + records receipt)
        // and records policy warning for blocked `rm -rf` (s2 stays undone)
        let verified: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::AdvanceWorkflowStage {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Verify,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("advance to verify"),
        )
        .expect("parse verified");
        assert_eq!(verified.stage, WorkflowStage::Verify);
        assert!(
            verified.steps[0].done,
            "allowlisted verify_cmd must pass & mark step done"
        );
        assert!(
            !verified.steps[1].done,
            "Fixed-blocked verify_cmd must remain undone"
        );
        assert!(
            verified
                .verified_commands
                .iter()
                .any(|c| c.contains("echo verified-ok") && c.contains("exit=0")),
            "verified_commands must contain real exit=0 receipt"
        );
        assert!(
            verified
                .grounding_warnings
                .iter()
                .any(|w| w.contains("blocked by policy")),
            "grounding_warnings must record policy-blocked verify_cmd"
        );

        // Step 5: Completed -> BackgroundTaskStatus::Completed
        let completed: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::AdvanceWorkflowStage {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Completed,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("advance to completed"),
        )
        .expect("parse completed");
        assert_eq!(completed.stage, WorkflowStage::Completed);
        let bg_tasks: Vec<BackgroundTaskInfo> = serde_json::from_value(
            ctx.dispatch(Command::ListBackgroundTasks, Arc::clone(&sink))
                .await
                .expect("list bg"),
        )
        .expect("parse bg");
        let wf_task = bg_tasks
            .iter()
            .find(|t| t.task_id == format!("wf:{}", conv.id))
            .expect("workflow background task exists");
        assert_eq!(wf_task.status, BackgroundTaskStatus::Completed);
        assert_eq!(wf_task.progress_pct, Some(100));

        // Step 6: Second conversation — Cancel via CancelBackgroundTask transitions to Cancelled
        let conv2: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Cancel Workflow".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv2"),
        )
        .expect("parse conv2");
        ctx.dispatch(
            Command::SaveWorkflowPlan {
                state: WorkflowState {
                    conversation_id: conv2.id.clone(),
                    stage: WorkflowStage::Plan,
                    summary: "Cancellable plan".to_string(),
                    steps: vec![WorkflowPlanStep {
                        id: "c1".to_string(),
                        title: "Step 1".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("save conv2 plan");

        let wf_cancelled: bool = serde_json::from_value(
            ctx.dispatch(
                Command::CancelBackgroundTask {
                    task_id: format!("wf:{}", conv2.id),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel workflow bg task"),
        )
        .expect("parse bool");
        assert!(wf_cancelled);
        let conv2_state: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::GetWorkflowState {
                    conversation_id: conv2.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get conv2 state"),
        )
        .expect("parse conv2 state");
        assert_eq!(conv2_state.stage, WorkflowStage::Cancelled);

        // Cannot approve a cancelled workflow
        assert!(ctx
            .dispatch(
                Command::ApproveWorkflowPlan {
                    conversation_id: conv2.id.clone(),
                    expected_updated_at: None,
                },
                Arc::clone(&sink),
            )
            .await
            .is_err());
    });
}

#[test]
fn workflow_cancel_marks_non_cancellable_ssh_and_plugin_steps_may_still_be_running() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("open AppContext");
        let sink = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Non-cancellable Steps Workflow".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("parse conv");

        ctx.dispatch(
            Command::SaveWorkflowPlan {
                state: WorkflowState {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Execute,
                    summary: "Deploy & run plugin".to_string(),
                    steps: vec![WorkflowPlanStep {
                        id: "s1".to_string(),
                        title: "Remote deploy + plugin check".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("save workflow");

        // Register a non-cancellable SSH step and a non-cancellable Plugin step on this conversation
        ctx.background_tracker.upsert_task(
            "ssh:remote-deploy-1",
            BackgroundTaskKind::Ssh,
            "SSH prod: sleep 60",
            BackgroundTaskStatus::Running,
            Some(conv.id.clone()),
            None,
            None,
            Some("running".to_string()),
            "Executing on prod",
            false,
            Some("prof-1".to_string()),
            None,
            sink.as_ref(),
        );
        ctx.background_tracker.upsert_task(
            "plugin:slow-audit-1",
            BackgroundTaskKind::Plugin,
            "Plugin slow-audit: analyze",
            BackgroundTaskStatus::Running,
            Some(conv.id.clone()),
            None,
            None,
            Some("running".to_string()),
            "Calling plugin tool analyze",
            false,
            Some("slow-audit".to_string()),
            None,
            sink.as_ref(),
        );

        // Cancel the workflow via AdvanceWorkflowStage(Cancelled)
        let wf_after: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::AdvanceWorkflowStage {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Cancelled,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel workflow"),
        )
        .expect("parse wf");
        assert_eq!(wf_after.stage, WorkflowStage::Cancelled);

        let tasks_val = ctx
            .dispatch(Command::ListBackgroundTasks, Arc::clone(&sink))
            .await
            .expect("list background tasks");
        let tasks = tasks_val.as_array().expect("tasks array");

        for id in ["ssh:remote-deploy-1", "plugin:slow-audit-1"] {
            let task = tasks
                .iter()
                .find(|t| t.get("taskId").and_then(|v| v.as_str()) == Some(id))
                .unwrap_or_else(|| panic!("missing task {id}"));
            let status = task.get("status").and_then(|v| v.as_str()).unwrap_or("");
            assert_eq!(
                status, "may_still_be_running",
                "non-cancellable task {id} must be marked may_still_be_running, not {status}"
            );
            assert_ne!(status, "cancelled");
        }
    });
}
