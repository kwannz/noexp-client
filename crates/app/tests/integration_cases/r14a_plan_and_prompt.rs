//! 职责：验证 R14a 计划工作流审批前强制 Git 检查点门禁（`WFL-002`）与活动计划注入（`[ACTIVE APPROVED PLAN]`）。
//! 边界与依赖：位于 `crates/app/tests`，使用真实 SQLite、`AppContext`、真实 Git 仓库与 `pi` v1.7.0 验证。
//! 核心不变量/约束：Git 检查点失败时绝不升级会话权限或推进 `WorkflowStage`；已批准计划自动注入主会话系统提示词。

use crate::responses;
use crate::support;

use std::fs;
use std::process::Command as StdCommand;
use std::sync::Arc;
use std::time::Duration;

use kernel::{
    EventSink, PermissionMode, RunEvent, RunPhase, SendMessageRequest, WorkflowPlanStep,
    WorkflowStage, WorkflowState,
};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

#[test]
fn r14a_approve_workflow_plan_blocks_on_git_checkpoint_failure() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).expect("create repo dir");

        let run_git = |args: &[&str]| {
            let out = StdCommand::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .expect("spawn git");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["init", "-q"]);
        fs::write(repo.join("README.md"), "unborn repo\n").expect("write readme");
        fs::write(
            repo.join(".git").join("refs").join("noexp"),
            "not a ref directory\n",
        )
        .expect("block checkpoint refs");

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::open(
            &dir.path().join("data"),
            listener.local_addr().expect("address"),
        );

        let conv = ctx
            .create_conversation(
                Some("Plan Gate Test".to_string()),
                Some(kernel::DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let ws_str = repo.to_string_lossy().to_string();
        ctx.bind_workspace(&conv.id, Some(&ws_str))
            .expect("bind workspace");
        ctx.set_conversation_permission(&conv.id, PermissionMode::Plan)
            .await
            .expect("set plan mode");
        ctx.save_workflow_plan(WorkflowState {
            conversation_id: conv.id.clone(),
            stage: WorkflowStage::AwaitingApproval,
            summary: "Refactor parser".to_string(),
            steps: vec![WorkflowPlanStep {
                id: "s1".to_string(),
                title: "Update parser".to_string(),
                done: false,
                verify_cmd: Some("cargo test".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        })
        .expect("save workflow");

        let error = ctx
            .approve_workflow_plan(&conv.id, None)
            .await
            .expect_err("the checkpoint ref cannot be written");
        assert_eq!(error.code(), "WFL-002");
        let conv_after = ctx
            .store
            .get_conversation(&conv.id)
            .expect("get conv after");
        assert_eq!(
            conv_after.permission_mode,
            PermissionMode::Plan,
            "PermissionMode must remain Plan after checkpoint failure"
        );
        let wf_after = ctx.get_workflow_state(&conv.id).expect("get wf after");
        assert_eq!(
            wf_after.stage,
            WorkflowStage::AwaitingApproval,
            "WorkflowStage must remain AwaitingApproval after checkpoint failure"
        );
    });
}

#[test]
fn r14a_approved_workflow_plan_injects_active_plan_into_execute_turn() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).expect("create repo dir");

        let run_git = |args: &[&str]| {
            let out = StdCommand::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .expect("spawn git");
            assert!(out.status.success(), "git {:?} failed", args);
        };
        run_git(&["init", "-q"]);
        run_git(&["config", "user.email", "test@noexp.local"]);
        run_git(&["config", "user.name", "noexp-test"]);
        fs::write(repo.join("app.txt"), "v1\n").expect("app.txt");
        run_git(&["add", "."]);
        run_git(&["commit", "-q", "-m", "initial"]);

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let address = listener.local_addr().expect("address");
        let (captured, server_task) = responses::scripted(
            listener,
            vec![responses::completed(
                "resp_exec",
                responses::message("Plan step inspected."),
            )],
        );
        let ctx = support::context(&dir.path().join("data"), address, "temporary-test-value");

        let conv = ctx
            .create_conversation(
                Some("R14a E2E".to_string()),
                Some(kernel::DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&repo.to_string_lossy()))
            .expect("bind workspace");
        ctx.set_conversation_permission(&conv.id, PermissionMode::Plan)
            .await
            .expect("set Plan mode");
        ctx.save_workflow_plan(WorkflowState {
            conversation_id: conv.id.clone(),
            stage: WorkflowStage::AwaitingApproval,
            summary: "Update app.txt safely".to_string(),
            steps: vec![WorkflowPlanStep {
                id: "s1".to_string(),
                title: "Inspect and update app.txt".to_string(),
                detail: "Verify contents then update".to_string(),
                done: false,
                risk: "low".to_string(),
                ..Default::default()
            }],
            verification: vec!["cargo test".to_string()],
            ..Default::default()
        })
        .expect("save workflow plan");

        let wf_exec = ctx
            .approve_workflow_plan(&conv.id, None)
            .await
            .expect("approve succeeds on committed git repo");
        assert_eq!(wf_exec.stage, WorkflowStage::Execute);

        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if p.phase == RunPhase::Completed || p.phase == RunPhase::Failed {
                    done_c.notify_one();
                }
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Execute the approved plan".to_string(),
                model: Some(kernel::DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            },
            sink,
        )
        .expect("send exec message");
        tokio::time::timeout(Duration::from_secs(15), done.notified())
            .await
            .expect("exec run completes");
        server_task.await.expect("server join");

        let reqs = captured.lock().expect("lock");
        assert_eq!(reqs.len(), 1);
        let sys = reqs[0]["instructions"].as_str().expect("instructions");
        assert!(sys.contains("[ACTIVE APPROVED PLAN]"));
        assert!(sys.contains("Inspect and update app.txt"));
    });
}
