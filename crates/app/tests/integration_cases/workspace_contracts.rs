//! 职责：`crates/app` 集成测试用例模块 `workspace_contracts`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Round 3 v0.4.0 Phase 1A contract & dispatcher smoke tests:
//! Verifies all 16 new workspace/permission/terminal/workflow/background commands,
//! `GlobalConfig` & `Conversation` v009 persistence, and new `RunEvent` serialization.

use std::sync::Arc;

use app::AppContext;
use app::Command;
use kernel::{
    AskDecision, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, Conversation,
    GitCheckpoint, GlobalConfig, PermissionMode, RunEvent, TerminalStreamChunkPayload,
    WorkflowPlanStep, WorkflowStage, WorkflowState, WorkspaceStatus,
};
use tempfile::tempdir;

#[test]
fn round3_phase1a_contracts_dispatch_and_events() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        std::fs::write(dir.path().join("AGENTS.md"), "# Agent Rules\n").expect("write AGENTS.md");
        // Initialize a real temporary Git repository so default-wired LocalWorkspaceHost checkpoints run cleanly.
        for args in [
            vec!["init"],
            vec!["config", "user.email", "test@noexp.local"],
            vec!["config", "user.name", "noexp-test"],
            vec!["add", "AGENTS.md"],
            vec!["commit", "-m", "initial"],
        ] {
            let status = std::process::Command::new("git")
                .args(&args)
                .current_dir(dir.path())
                .status()
                .expect("run git in tempdir");
            assert!(status.success(), "git {args:?} failed");
        }
        let ctx = Arc::new(AppContext::open_in_memory().expect("in-memory AppContext"));
        let ctx_for_sink = Arc::clone(&ctx);
        let approval_seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let approval_seen_c = Arc::clone(&approval_seen);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                approval_seen_c.store(true, std::sync::atomic::Ordering::SeqCst);
                let noop: Arc<dyn kernel::EventSink> = Arc::new(|_e: RunEvent| {});
                let _resolved = ctx_for_sink.resolve_ask_with_decision(
                    &req.request_id,
                    true,
                    None,
                    Some(AskDecision::ApproveOnce),
                    noop.as_ref(),
                );
            }
        });

        // 1. GlobalConfig permission defaults + allow/deny prefixes + strict_grounding
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        assert_eq!(cfg.default_permission_mode, PermissionMode::Collaborate);
        cfg.default_permission_mode = PermissionMode::Plan;
        cfg.command_allow_prefixes = vec!["pnpm test:*".to_string()];
        cfg.command_deny_prefixes = vec!["git push --force:*".to_string()];
        cfg.strict_grounding = true;
        let saved_cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
                .await
                .expect("save config"),
        )
        .expect("parse saved config");
        assert_eq!(saved_cfg.default_permission_mode, PermissionMode::Plan);
        assert!(saved_cfg.strict_grounding);

        // 2. Conversation inherits default permission mode & supports workspace binding + permission switch
        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Round 3 Contract".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conversation"),
        )
        .expect("parse conv");
        assert_eq!(conv.permission_mode, PermissionMode::Plan);

        let bound: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::BindWorkspace {
                    conversation_id: conv.id.clone(),
                    workspace_root: Some(dir.path().to_string_lossy().to_string()),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("bind workspace"),
        )
        .expect("parse bound conv");
        assert!(bound.workspace_root.is_some());

        let switched: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::SetConversationPermission {
                    conversation_id: conv.id.clone(),
                    mode: PermissionMode::Plan,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("set permission"),
        )
        .expect("parse switched conv");
        assert_eq!(switched.permission_mode, PermissionMode::Plan);

        // 3. Checkpoint & WorkspaceStatus
        let cp: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Before refactor".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create checkpoint"),
        )
        .expect("parse checkpoint");
        assert_eq!(cp.label, "Before refactor");

        let status: WorkspaceStatus = serde_json::from_value(
            ctx.dispatch(
                Command::GetWorkspaceStatus {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get workspace status"),
        )
        .expect("parse workspace status");
        assert!(status.context_files.contains(&"AGENTS.md".to_string()));
        assert_eq!(status.checkpoints.len(), 1);

        // 4. Plan-First WorkflowState lifecycle
        let saved_wf: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::SaveWorkflowPlan {
                    state: WorkflowState {
                        conversation_id: conv.id.clone(),
                        stage: WorkflowStage::Plan,
                        summary: "Add sandbox guard".to_string(),
                        steps: vec![WorkflowPlanStep {
                            id: "step-1".to_string(),
                            title: "Write path canonicalizer".to_string(),
                            done: false,
                            verify_cmd: Some("echo contract-verified".to_string()),
                            ..Default::default()
                        }],
                        read_files: vec!["crates/core/src/guard/mod.rs".to_string()],
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save workflow plan"),
        )
        .expect("parse workflow");
        assert_eq!(saved_wf.stage, WorkflowStage::AwaitingApproval);

        let approved_wf: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::ApproveWorkflowPlan {
                    conversation_id: conv.id.clone(),
                    expected_updated_at: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("approve workflow"),
        )
        .expect("parse approved workflow");
        assert_eq!(approved_wf.stage, WorkflowStage::Execute);

        let verified_wf: WorkflowState = serde_json::from_value(
            ctx.dispatch(
                Command::AdvanceWorkflowStage {
                    conversation_id: conv.id.clone(),
                    stage: WorkflowStage::Verify,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("advance workflow"),
        )
        .expect("parse verified workflow");
        assert_eq!(verified_wf.stage, WorkflowStage::Verify);
        assert!(
            approval_seen.load(std::sync::atomic::Ordering::SeqCst),
            "Verify in AutoEdit mode must route un-allowlisted verify_cmd through AskGate"
        );
        assert!(verified_wf.steps[0].done);

        // 5. Background tasks & RunEvent serialization
        let tasks: Vec<BackgroundTaskInfo> = serde_json::from_value(
            ctx.dispatch(Command::ListBackgroundTasks, Arc::clone(&sink))
                .await
                .expect("list background tasks"),
        )
        .expect("parse bg tasks");
        assert!(
            tasks.iter().any(|t| {
                t.kind == BackgroundTaskKind::Workflow
                    && t.conversation_id.as_deref() == Some(conv.id.as_str())
            }),
            "workflow lifecycle must register a live Workflow background task"
        );

        let ev_bg = RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
            task_id: "bg-1".to_string(),
            kind: BackgroundTaskKind::Workflow,
            title: "Plan -> Execute".to_string(),
            status: BackgroundTaskStatus::Running,
            conversation_id: Some(conv.id.clone()),
            run_id: None,
            progress_pct: Some(50),
            stage: Some("execute".to_string()),
            log_summary: "Step 1 running".to_string(),
            started_at: "2026-12-01T08:00:00Z".to_string(),
            updated_at: "2026-12-01T08:00:01Z".to_string(),
            cancellable: true,
        });
        assert_eq!(ev_bg.event_name(), "background:task_updated");
        assert!(ev_bg.payload_json().is_ok());

        let ev_term = RunEvent::TerminalStreamChunk(TerminalStreamChunkPayload {
            exec_id: "exec-1".to_string(),
            conversation_id: Some(conv.id.clone()),
            stream: "stdout".to_string(),
            chunk: "test result: ok".to_string(),
        });
        assert_eq!(ev_term.event_name(), "terminal:stream_chunk");
        assert!(ev_term.payload_json().is_ok());
    });
}
