//! BATCH-ORDER-01/02: a main run's workspace tool calls in one batch respect the order the model
//! emitted them — writes follow earlier reads and writes, reads follow earlier writes — while reads
//! with no write between them still overlap, and no resource lock is held (Card 4.4 asks need zero).
//! Scheduling uses the same key function and batch runner as `RunEngine::execute_turn_tool_batch`;
//! the work is the real `workspace_read_file` / `workspace_edit_file` executors on a temporary directory.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;

use core::guard::grounding::RunGroundingLedger;
use core::guard::AskGate;
use core::run::concurrency::{
    extract_resource_lock_key_scoped, run_indexed_batch_resilient, KeyedResourceLocks,
    ResourceLockScope,
};
use core::tools::{
    execute_workspace_edit_file, execute_workspace_read_file, WorkspaceEditArgs, WorkspaceReadArgs,
    WorkspaceToolContext, WORKSPACE_EDIT_TOOL_NAME, WORKSPACE_READ_TOOL_NAME,
};
use kernel::{EventSink, PermissionMode, RunEvent, ToolCallRequest};
use store::SqliteStore;

const RUN_ID: &str = "run-batch-order";

fn edit(id: &str, old: &str, new: &str) -> ToolCallRequest {
    ToolCallRequest {
        id: id.into(),
        name: WORKSPACE_EDIT_TOOL_NAME.into(),
        arguments: serde_json::json!({"path": "notes.txt", "old_string": old, "new_string": new})
            .to_string(),
    }
}

fn read(id: &str) -> ToolCallRequest {
    ToolCallRequest {
        id: id.into(),
        name: WORKSPACE_READ_TOOL_NAME.into(),
        arguments: r#"{"path":"notes.txt"}"#.into(),
    }
}

struct BatchRun {
    /// Per call, in emission order: locks held when it started, and the read text or "edited".
    results: Vec<(usize, Result<String, String>)>,
    max_reads_in_flight: usize,
    final_text: String,
}

/// Runs `calls` as one main-run batch; `slow` calls wait 80ms before doing their work.
fn run_batch(calls: Vec<ToolCallRequest>, slow: &[usize]) -> BatchRun {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let dir = tempfile::tempdir().expect("workspace");
        let root = dir.path().to_path_buf();
        fs::write(root.join("notes.txt"), "state: alpha\n").expect("seed file");
        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
        let conversation = store
            .create_conversation(Some("Order".into()), None, None)
            .expect("conversation");
        let config = Arc::new(store.get_config().expect("config"));
        let gate = Arc::new(AskGate::new());
        let ledger = Arc::new(Mutex::new(RunGroundingLedger::new()));
        ledger
            .lock()
            .expect("ledger")
            .record_read_file(&root, std::path::Path::new("notes.txt"))
            .expect("read recorded");
        let locks = Arc::new(KeyedResourceLocks::new());
        let reads_in_flight = Arc::new(AtomicUsize::new(0));
        let max_reads = Arc::new(AtomicUsize::new(0));

        // A main run schedules with no worktree root, exactly like `execute_turn_tool_batch`.
        let scope = ResourceLockScope {
            conversation_id: &conversation.id,
            ..ResourceLockScope::default()
        };
        let items = calls
            .into_iter()
            .map(|call| (extract_resource_lock_key_scoped(&call, &scope), call))
            .collect();
        let slow = slow.to_vec();
        let (worker_locks, in_flight, max_seen) = (
            Arc::clone(&locks),
            Arc::clone(&reads_in_flight),
            Arc::clone(&max_reads),
        );
        let results = run_indexed_batch_resilient(
            items,
            4,
            Arc::clone(&locks),
            Some(RUN_ID.into()),
            move |index, call: ToolCallRequest| {
                let (store, config, gate, ledger, root, locks) = (
                    Arc::clone(&store),
                    Arc::clone(&config),
                    Arc::clone(&gate),
                    Arc::clone(&ledger),
                    root.clone(),
                    Arc::clone(&worker_locks),
                );
                let (in_flight, max_seen) = (Arc::clone(&in_flight), Arc::clone(&max_seen));
                let conversation_id = conversation.id.clone();
                let is_slow = slow.contains(&index);
                async move {
                    let held = locks.held_locks_count(RUN_ID);
                    if is_slow {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                    let sink: Arc<dyn EventSink> = Arc::new(|_event: RunEvent| {});
                    let (_live, cancel_rx) = watch::channel(false);
                    let ctx = WorkspaceToolContext {
                        workspace_root: &root,
                        conversation_id: &conversation_id,
                        run_id: RUN_ID,
                        permission_mode: PermissionMode::Yolo,
                        config: &config,
                        store: store.as_ref(),
                        ask_gate: &gate,
                        workspace_host: None,
                        sink,
                        cancel_rx,
                    };
                    let outcome = if call.name == WORKSPACE_READ_TOOL_NAME {
                        let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                        max_seen.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(30)).await;
                        let args: WorkspaceReadArgs =
                            serde_json::from_str(&call.arguments).expect("read arguments");
                        let text = execute_workspace_read_file(&ctx, args).map(|out| out.content);
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                        text
                    } else {
                        let args: WorkspaceEditArgs =
                            serde_json::from_str(&call.arguments).expect("edit arguments");
                        execute_workspace_edit_file(&ctx, &ledger, args)
                            .await
                            .map(|_| "edited".to_owned())
                    };
                    (held, outcome.map_err(|error| error.code().to_owned()))
                }
            },
        )
        .await;
        BatchRun {
            results: results
                .into_iter()
                .map(|outcome| outcome.expect("worker finished"))
                .collect(),
            max_reads_in_flight: max_reads.load(Ordering::SeqCst),
            final_text: fs::read_to_string(dir.path().join("notes.txt")).expect("file"),
        }
    })
}

fn no_locks_held(run: &BatchRun) {
    assert!(
        run.results.iter().all(|(held, _)| *held == 0),
        "ordering must not hold a resource lock: {:?}",
        run.results
    );
}

#[test]
fn same_workspace_writes_in_one_batch_follow_emission_order_without_holding_a_lock() {
    let run = run_batch(
        vec![
            edit("first", "alpha", "beta"),
            edit("second", "beta", "gamma"),
        ],
        &[0],
    );
    assert_eq!(run.results[0].1.as_deref(), Ok("edited"), "first edit");
    assert_eq!(
        run.results[1].1.as_deref(),
        Ok("edited"),
        "second edit depends on the first and must run after it"
    );
    assert_eq!(run.final_text, "state: gamma\n");
    no_locks_held(&run);
}

#[test]
fn reads_after_a_write_see_it_and_still_overlap_each_other() {
    let run = run_batch(
        vec![
            edit("edit", "alpha", "beta"),
            read("check-1"),
            read("check-2"),
        ],
        &[0],
    );
    assert_eq!(run.results[0].1.as_deref(), Ok("edited"));
    for (index, (_, text)) in run.results.iter().enumerate().skip(1) {
        assert!(
            text.as_deref()
                .is_ok_and(|text| text.contains("state: beta")),
            "read {index} must see the earlier edit: {text:?}"
        );
    }
    assert_eq!(
        run.max_reads_in_flight, 2,
        "reads with no write between them run together"
    );
    no_locks_held(&run);
}

#[test]
fn a_write_after_a_read_waits_for_that_read() {
    let run = run_batch(vec![read("before"), edit("edit", "alpha", "beta")], &[0]);
    assert!(
        run.results[0]
            .1
            .as_deref()
            .is_ok_and(|text| text.contains("state: alpha")),
        "the read was emitted before the edit: {:?}",
        run.results[0]
    );
    assert_eq!(run.results[1].1.as_deref(), Ok("edited"));
    assert_eq!(run.final_text, "state: beta\n");
    no_locks_held(&run);
}

#[test]
fn a_panicking_ordered_call_releases_the_calls_after_it() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let scope = ResourceLockScope {
            conversation_id: "conv-panic",
            ..ResourceLockScope::default()
        };
        let calls = vec![
            edit("boom", "alpha", "beta"),
            read("after-read"),
            edit("after-edit", "alpha", "beta"),
        ];
        let items = calls
            .into_iter()
            .map(|call| (extract_resource_lock_key_scoped(&call, &scope), call))
            .collect();
        let finished = tokio::time::timeout(
            Duration::from_secs(5),
            run_indexed_batch_resilient(
                items,
                4,
                Arc::new(KeyedResourceLocks::new()),
                Some(RUN_ID.into()),
                |index, call: ToolCallRequest| async move {
                    if index == 0 {
                        panic!("ordered call failed unexpectedly");
                    }
                    call.id
                },
            ),
        )
        .await
        .expect("the batch must not wait forever behind a panicked call");
        assert!(finished[0].is_err(), "the panicked call is reported");
        assert_eq!(finished[1].as_deref(), Ok("after-read"));
        assert_eq!(finished[2].as_deref(), Ok("after-edit"));
    });
}
