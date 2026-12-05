//! 职责：验证 CODE-AUDIT-01-DELEGATE 的子代理隔离创建失败边界。
//! 边界与依赖：真实 AppContext、SQLite 和 Git；仅使用临时目录，不运行用户工作区。
//! 核心不变量：工作树目录创建失败必须保留原始错误，在启动可写子回合前拒绝。

use super::bridge::DelegateCallSpec;
use super::delegate::execute_delegated_sub_run;
use crate::AppContext;
use kernel::{PermissionMode, RunEvent, DEFAULT_MODEL_ID};
use proptest::test_runner::{Config, TestRunner};
use std::sync::{Arc, Mutex};

async fn rejects_failed_isolation(name: &str) {
    let data = tempfile::tempdir().unwrap();
    let workspace = data.path().join(name);
    std::fs::create_dir(&workspace).unwrap();
    assert!(std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&workspace)
        .status()
        .unwrap()
        .success());
    std::fs::write(workspace.join("parent.txt"), "parent content\n").unwrap();
    let ctx = AppContext::open_with_secret_mode(
        data.path().join("audit.db"),
        store::SecretBackendMode::File,
    )
    .unwrap();
    let conversation = ctx
        .create_conversation(Some("isolation audit".into()), None, None)
        .unwrap();
    ctx.bind_workspace(&conversation.id, workspace.to_str())
        .unwrap();
    std::fs::write(
        data.path().join("worktrees"),
        "blocks a real directory creation",
    )
    .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let observed = events.clone();
    let (_cancel, cancel_rx) = tokio::sync::watch::channel(false);
    let result = execute_delegated_sub_run(
        &ctx.pi,
        DelegateCallSpec {
            parent_run_id: "audit-parent".into(),
            conversation_id: conversation.id,
            parent_mode: PermissionMode::Yolo,
            workspace_cwd: workspace.clone(),
            workspace_root: Some(workspace.clone()),
            model_id: DEFAULT_MODEL_ID.into(),
            task: "Edit parent.txt only in an isolated workspace".into(),
            role: "software_engineer".into(),
            acceptance_criteria: None,
            max_tool_steps: Some(1),
            max_duration_secs: Some(5),
        },
        Arc::new(move |event: RunEvent| observed.lock().unwrap().push(event)),
        cancel_rx,
    )
    .await;
    let error = result.expect_err("isolation failure must not start a writable sub-run");
    assert_eq!(
        error.code(),
        "GIT-005",
        "isolation error was swallowed: {error}"
    );
    assert!(
        events.lock().unwrap().is_empty(),
        "isolation failure must precede every sub-run event"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("parent.txt")).unwrap(),
        "parent content\n"
    );
}

#[test]
fn worktree_creation_failure_never_falls_back_to_parent() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(rejects_failed_isolation("workspace"));
}

#[test]
fn every_isolation_failure_precedes_subrun_start() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    TestRunner::new(Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    })
    .run(&"[a-z][a-z0-9_-]{0,24}", |name| {
        runtime.block_on(rejects_failed_isolation(&format!("ws-{name}")));
        Ok(())
    })
    .unwrap();
}
