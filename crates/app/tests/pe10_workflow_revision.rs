//! 职责：PE10-WORKFLOW-REVISION-01 的真实 SQLite 原子保存与冲突副作用回归。
//! 边界与依赖：完整 AppContext、临时数据库与显式隔离配置；不连接外部账户。
//! 核心不变量：旧修订不覆盖新计划，不改变权限；同一修订并发保存仅一个成功。

mod support;

use kernel::PermissionMode;
use std::sync::{Arc, Barrier};

#[test]
fn an_approval_cannot_restore_privileges_after_a_new_plan_is_saved() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let worktree = dir.path().join("worktree");
        std::fs::create_dir(&root).unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q"]);
        std::fs::write(root.join("notes.txt"), "real checkpoint contents\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=PE10 test",
            "-c",
            "user.email=test@localhost",
            "commit",
            "-qm",
            "baseline",
        ]);
        git(&[
            "worktree",
            "add",
            "-qb",
            "approval",
            worktree.to_str().unwrap(),
        ]);
        let ctx = Arc::new(support::open(
            &dir.path().join("app"),
            "127.0.0.1:1".parse().unwrap(),
        ));
        let mut config = ctx.store.get_config().unwrap();
        config.default_permission_mode = PermissionMode::Yolo;
        ctx.save_config(&config).unwrap();
        let conv = ctx
            .store
            .create_conversation_in_workspace(None, None, None, root.to_str().unwrap())
            .unwrap();
        ctx.store
            .update_conversation_workspace(
                &conv.id,
                root.to_str(),
                worktree.to_str(),
                Some("approval"),
            )
            .unwrap();
        let mut plan = ctx.get_workflow_state(&conv.id).unwrap();
        plan.summary = "Approve this real worktree".into();
        let plan = ctx.save_workflow_plan(plan).unwrap();
        let (approval_ctx, id, revision) = (Arc::clone(&ctx), conv.id.clone(), plan.updated_at);
        let approving = tokio::spawn(async move {
            approval_ctx
                .approve_workflow_plan(&id, Some(&revision))
                .await
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut executing = loop {
            let state = ctx.get_workflow_state(&conv.id).unwrap();
            if state.stage == kernel::WorkflowStage::Execute {
                break state;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "approval must reach Execute"
            );
            tokio::task::yield_now().await;
        };
        executing.summary = "A new draft must remain in Plan mode".into();
        let newer = ctx.save_workflow_plan(executing).unwrap();
        assert_eq!(newer.stage, kernel::WorkflowStage::AwaitingApproval);
        approving.await.unwrap().unwrap();
        assert_eq!(ctx.get_workflow_state(&conv.id).unwrap(), newer);
        assert_eq!(
            ctx.store
                .get_conversation(&conv.id)
                .unwrap()
                .permission_mode,
            PermissionMode::Plan,
            "the earlier approval must not elevate a newer unapproved plan"
        );
    });
}

#[test]
fn stale_plan_save_preserves_newer_plan_and_permission() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let dir = tempfile::tempdir().unwrap();
    let ctx = support::open(dir.path(), "127.0.0.1:1".parse().unwrap());
    let conv = ctx.store.create_conversation(None, None, None).unwrap();
    let mut first = ctx.get_workflow_state(&conv.id).unwrap();
    first.summary = "Initial plan".into();
    let first = ctx.save_workflow_plan(first).unwrap();
    let mut second = first.clone();
    second.summary = "Another window's plan".into();
    let second = ctx.save_workflow_plan(second).unwrap();
    ctx.store
        .update_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .unwrap();
    let mut stale = first;
    stale.summary = "Late old draft".into();
    let error = ctx
        .save_workflow_plan(stale)
        .expect_err("stale writes must fail");
    assert!(error.to_string().contains("WFL-013"), "{error}");
    assert_eq!(ctx.get_workflow_state(&conv.id).unwrap(), second);
    assert_eq!(
        ctx.store
            .get_conversation(&conv.id)
            .unwrap()
            .permission_mode,
        PermissionMode::Collaborate
    );
}

#[test]
fn concurrent_first_writes_and_revision_updates_have_one_winner() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let dir = tempfile::tempdir().unwrap();
    let ctx = Arc::new(support::open(dir.path(), "127.0.0.1:1".parse().unwrap()));
    let conv = ctx.store.create_conversation(None, None, None).unwrap();
    for _ in 0..2 {
        let base = ctx.get_workflow_state(&conv.id).unwrap();
        let barrier = Arc::new(Barrier::new(8));
        let tasks: Vec<_> = (0..8)
            .map(|index| {
                let (ctx, barrier, mut candidate) =
                    (Arc::clone(&ctx), Arc::clone(&barrier), base.clone());
                std::thread::spawn(move || {
                    candidate.summary = format!("Concurrent candidate {index}");
                    barrier.wait();
                    ctx.save_workflow_plan(candidate)
                })
            })
            .collect();
        let results: Vec<_> = tasks.into_iter().map(|task| task.join().unwrap()).collect();
        let winners: Vec<_> = results
            .iter()
            .filter_map(|result| result.as_ref().ok())
            .collect();
        assert_eq!(winners.len(), 1, "only one writer can consume a revision");
        assert_eq!(&ctx.get_workflow_state(&conv.id).unwrap(), winners[0]);
        assert!(results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .all(|error| error.to_string().contains("WFL-013")));
    }
    let fresh = ctx.store.create_conversation(None, None, None).unwrap();
    let mut missing = ctx.get_workflow_state(&fresh.id).unwrap();
    missing.updated_at = "2026-01-01T00:00:00Z".into();
    assert!(
        ctx.save_workflow_plan(missing).is_err(),
        "a missing revision cannot create a plan"
    );
    assert!(ctx.store.get_workflow_state(&fresh.id).unwrap().is_none());
}
