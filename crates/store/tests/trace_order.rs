// 职责：验证多连接并发写入 `run_trace` 时单运行内 `seq` 严格连续递增且无唯一索引冲突（STO-019）。
// 边界与依赖：通过多个独立的 `SqliteStore` 实例并发读写同一真实临时 SQLite 文件。
// 核心不变量/约束：同一 `run_id` 下的 `seq` 从 1 严格连续递增，跨运行互不干扰。

use std::sync::{Arc, Barrier};
use std::thread;

use kernel::RunTraceEvent;
use store::{SecretBackendMode, SqliteStore};

fn trace_entry(run_id: &str, ts: &str, event: &str) -> RunTraceEvent {
    RunTraceEvent {
        run_id: run_id.into(),
        parent_run_id: None,
        conversation_id: "conversation".into(),
        seq: 0,
        ts: ts.into(),
        phase: "streaming".into(),
        turn: 0,
        attempt: 0,
        step: 0,
        role: None,
        event: event.into(),
        error_code: None,
        summary: event.into(),
    }
}

#[test]
fn concurrent_independent_writers_maintain_strict_monotonic_per_run_trace_order() {
    let dir = tempfile::tempdir().expect("isolated database");
    let path = dir.path().join("traces.db");
    let now = chrono::Utc::now().to_rfc3339();

    let open = || {
        SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).expect("open real store")
    };
    let original = open();
    for (run, event) in [
        ("parent", "run_start"),
        ("child", "run_start"),
        ("parent", "workspace_read"),
        ("parent", "hook"),
        ("child", "run_completed"),
        ("parent", "attempt_retry"),
    ] {
        original
            .append_run_trace(&trace_entry(run, &now, event))
            .expect("append initial trace");
    }

    let parent = original
        .list_run_trace(Some("parent"), None, 100)
        .expect("parent timeline");
    assert_eq!(
        parent
            .iter()
            .map(|e| (e.seq, e.event.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, "run_start"),
            (2, "workspace_read"),
            (3, "hook"),
            (4, "attempt_retry")
        ]
    );
    let child = original
        .list_run_trace(Some("child"), None, 100)
        .expect("child timeline");
    assert_eq!(
        child
            .iter()
            .map(|e| (e.seq, e.event.as_str()))
            .collect::<Vec<_>>(),
        [(1, "run_start"), (2, "run_completed")]
    );

    // Each connection reads the same initial timeline, then submits new observations concurrently.
    let barrier = Arc::new(Barrier::new(2));
    let mut writers = Vec::new();
    for worker in 0..2 {
        let db = open();
        let mut entry = parent[0].clone();
        let ready = barrier.clone();
        writers.push(thread::spawn(move || {
            ready.wait();
            for i in 0..4 {
                entry.event = format!("writer-{worker}-{i}");
                db.append_run_trace(&entry)
                    .expect("append from independent connection");
            }
        }));
    }
    for writer in writers {
        writer.join().expect("writer");
    }
    drop(original);

    let rows = open()
        .list_run_trace(Some("parent"), None, 100)
        .expect("reopen timeline");
    assert_eq!(
        rows.iter().map(|e| e.seq).collect::<Vec<_>>(),
        (1..=12).collect::<Vec<_>>()
    );
    let new_events: std::collections::HashSet<_> =
        rows[4..].iter().map(|e| e.event.as_str()).collect();
    assert_eq!(new_events.len(), 8);
}
