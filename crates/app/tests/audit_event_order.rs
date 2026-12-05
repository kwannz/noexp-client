//! 职责：验证 CODE-AUDIT-01-EVENT 的并发事件发布顺序。
//! 边界与依赖：真实 EventReplayLog、操作系统线程和两个广播通道，不替换被测实现。
//! 核心不变量：未发生容量溢出时，直播顺序与重放顺序逐项一致，不让 SSE 丢弃较早事件。

use app::EventReplayLog;
use kernel::{RunDeltaPayload, RunEvent};
use proptest::test_runner::{Config, TestRunner};
use std::sync::{Arc, Barrier};

fn assert_ordered_delivery(writers: usize, rounds: usize) {
    let log = Arc::new(EventReplayLog::new());
    let mut subscription = log.subscribe_from(None);
    let barrier = Barrier::new(writers);
    std::thread::scope(|scope| {
        for writer in 0..writers {
            let log = &log;
            let barrier = &barrier;
            scope.spawn(move || {
                for round in 0..rounds {
                    barrier.wait();
                    log.publish(RunEvent::Delta(RunDeltaPayload {
                        run_id: format!("writer-{writer}"),
                        conversation_id: format!("conversation-{writer}"),
                        message_id: format!("reply-{writer}"),
                        delta: format!("chunk-{round}"),
                        seq: Some(round as u64 + 1),
                    }));
                }
            });
        }
    });
    let replay = log.replay(None, None, Some(0));
    assert!(!replay.resync_required);
    assert_eq!(replay.events.len(), writers * rounds);
    let shared: Vec<u64> = (0..writers * rounds)
        .map(|_| subscription.shared_rx.try_recv().unwrap().stream_id)
        .collect();
    let owned: Vec<u64> = (0..writers * rounds)
        .map(|_| subscription.rx.try_recv().unwrap().stream_id)
        .collect();
    let expected: Vec<u64> = replay.events.iter().map(|item| item.stream_id).collect();
    assert_eq!(
        shared, expected,
        "shared SSE broadcast reordered published IDs"
    );
    assert_eq!(owned, expected, "owned broadcast reordered published IDs");
}

#[test]
fn concurrent_publishers_preserve_sse_delivery_order() {
    assert_ordered_delivery(16, 64);
}

#[test]
fn all_bounded_concurrent_publications_match_replay_order() {
    TestRunner::new(Config {
        cases: 128,
        failure_persistence: None,
        ..Config::default()
    })
    .run(&(2usize..12, 8usize..64), |(writers, rounds)| {
        assert_ordered_delivery(writers, rounds);
        Ok(())
    })
    .unwrap();
}
