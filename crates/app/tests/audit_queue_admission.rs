//! 职责：验证 CODE-AUDIT-01-QUEUE 的并发队列领取边界。
//! 边界与依赖：真实 AppContext、SQLite、线程和 Tokio 调度器；只检查模型执行前的运行登记。
//! 核心不变量：同一会话的并发恢复只领取 FIFO 首条，其他条目保持待发，不派生多个回合。

use app::{AppContext, SecretBackendMode};
use kernel::{EventSink, QueuedMessageStatus, RunEvent};
use proptest::test_runner::{Config, TestRunner};
use std::sync::{Arc, Barrier};

fn check_admission(contenders: usize) {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let entered = runtime.enter();
    let ctx = Arc::new(
        AppContext::open_with_secret_mode(dir.path().join("audit.db"), SecretBackendMode::File)
            .unwrap(),
    );
    let conversation = ctx
        .create_conversation(Some("queue admission".into()), None, None)
        .unwrap();
    let mut queued = Vec::new();
    for index in 0..contenders {
        queued.push(
            ctx.store
                .enqueue_message(&conversation.id, &format!("queued-{index}"), &[])
                .unwrap(),
        );
    }
    let barrier = Barrier::new(contenders);
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    // The current-thread executor remains unpolled while real callers compete for admission.
    // No model response is needed to verify which requests were registered and claimed.
    std::thread::scope(|scope| {
        for _ in 0..contenders {
            let (ctx, id, barrier, handle, sink) = (
                &ctx,
                &conversation.id,
                &barrier,
                runtime.handle(),
                sink.clone(),
            );
            scope.spawn(move || {
                let _entered = handle.enter();
                barrier.wait();
                ctx.resume_message_queue(id, sink).unwrap();
            });
        }
    });
    let snapshot = ctx.store.list_message_queue(&conversation.id).unwrap();
    let dispatched: Vec<_> = snapshot
        .items
        .iter()
        .filter(|item| item.status == QueuedMessageStatus::Dispatched)
        .collect();
    assert_eq!(
        dispatched.len(),
        1,
        "concurrent resume dispatched more than one queued run"
    );
    assert_eq!(dispatched[0].id, queued[0].id);
    assert_eq!(
        snapshot
            .items
            .iter()
            .filter(|item| item.status == QueuedMessageStatus::Pending)
            .count(),
        contenders - 1
    );
    drop(entered);
    drop(runtime);
}

#[test]
fn simultaneous_resumes_admit_only_the_first_queued_message() {
    check_admission(12);
}

#[test]
fn every_concurrent_resume_batch_preserves_fifo_admission() {
    TestRunner::new(Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    })
    .run(&(2usize..12), |contenders| {
        check_admission(contenders);
        Ok(())
    })
    .unwrap();
}
