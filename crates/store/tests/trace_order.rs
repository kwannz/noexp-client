#[path = "support/historical_db.rs"]
mod historical_db;

use rusqlite::params;
use std::sync::{Arc, Barrier};
use std::thread;
use store::{SecretBackendMode, SqliteStore};

#[test]
fn old_trace_rows_and_independent_writers_have_stable_per_run_order() {
    let dir = tempfile::tempdir().expect("isolated database");
    let path = dir.path().join("traces.db");
    let old = historical_db::open_at(&path, 25);
    let now = chrono::Utc::now().to_rfc3339();
    for (run, seq, event) in [
        ("parent", 1, "run_start"),
        ("child", 1, "run_start"),
        ("parent", 0, "workspace_read"),
        ("parent", 0, "hook"),
        ("child", 2, "run_completed"),
        ("parent", 2, "attempt_retry"),
    ] {
        old.execute(
            "INSERT INTO run_trace(run_id,conversation_id,seq,ts,phase,event,summary)
             VALUES (?1,'conversation',?2,?3,'streaming',?4,?4)",
            params![run, seq, now, event],
        )
        .expect("record pre-migration trace in its original order");
    }
    drop(old);

    let open = || {
        SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).expect("open real store")
    };
    let original = open();
    let parent = original
        .list_run_trace(Some("parent"), None, 100)
        .expect("migrated parent");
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
        .expect("other run");
    assert_eq!(
        child
            .iter()
            .map(|e| (e.seq, e.event.as_str()))
            .collect::<Vec<_>>(),
        [(1, "run_start"), (2, "run_completed")]
    );

    // Each connection reads the same historic event, then submits new observations concurrently.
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
