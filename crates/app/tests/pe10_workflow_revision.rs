//! 职责：PE10-WORKFLOW-REVISION-01 的真实 SQLite 原子保存与冲突副作用回归。
//! 边界与依赖：完整 AppContext、临时数据库与显式隔离配置；不连接外部账户。
//! 核心不变量：旧修订不覆盖新计划，不改变权限；同一修订并发保存仅一个成功。

mod support;

use kernel::PermissionMode;
use std::sync::{Arc, Barrier};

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
