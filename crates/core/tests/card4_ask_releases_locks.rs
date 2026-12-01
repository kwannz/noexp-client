//! Card 4.4 (M14) TDD test:
//! Verifies that a run holding a resource lock releases it BEFORE entering `AskGate::ask_and_wait`,
//! asserts `held_locks_count(run_id) == 0` while waiting for the user's answer (allowing another
//! run to acquire that exact resource lock immediately without deadlock), and re-acquires the lock
//! after the user approves.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use core::guard::ask_gate::{AskGate, AskOutcome};
use core::run::concurrency::{run_indexed_batch_resilient, KeyedResourceLocks};
use kernel::{AskKind, AskRequest, EventSink, RiskCategory, RunEvent};
use tokio::sync::{watch, Notify};

struct AskCaptureSink {
    asked: Mutex<Vec<String>>,
    notify: Notify,
}

impl AskCaptureSink {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            notify: Notify::new(),
        }
    }

    fn take_first_request_id(&self) -> Option<String> {
        self.asked.lock().expect("lock asked").first().cloned()
    }
}

impl EventSink for AskCaptureSink {
    fn emit(&self, event: RunEvent) {
        if let RunEvent::AskRequired(req) = event {
            self.asked.lock().expect("lock asked").push(req.request_id);
            self.notify.notify_waiters();
        }
    }
}

#[test]
fn card4_ask_gate_releases_held_resource_lock_during_wait_and_reacquires_on_approve() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let locks = Arc::new(KeyedResourceLocks::new());
        let gate = Arc::new(AskGate::new());
        let counter: Arc<dyn core::guard::ask_gate::HeldLockCounter> = locks.clone();
        gate.attach_held_lock_counter(counter);
        let sink = Arc::new(AskCaptureSink::new());
        let lock_key = "browser:space:sp-44:page:p1".to_string();

        let (_cancel_tx, cancel_rx) = watch::channel(false);

        let locks_a = Arc::clone(&locks);
        let gate_a = Arc::clone(&gate);
        let sink_a = Arc::clone(&sink);
        let key_a = lock_key.clone();

        // Run A executes a tool holding `lock_key` and enters AskGate::ask_and_wait.
        let run_a = tokio::spawn(async move {
            let items = vec![(Some(key_a), ())];
            run_indexed_batch_resilient(
                items,
                3,
                locks_a.clone(),
                Some("run-ask-a".to_string()),
                move |_idx, ()| {
                    let locks_inner = Arc::clone(&locks_a);
                    let gate_inner = Arc::clone(&gate_a);
                    let sink_inner = Arc::clone(&sink_a);
                    let mut rx = cancel_rx.clone();
                    async move {
                        // Before AskGate: Run A holds exactly 1 lock.
                        let held_before = locks_inner.held_locks_count("run-ask-a");
                        let req = AskRequest {
                            request_id: String::new(),
                            conversation_id: "conv-44".to_string(),
                            space_id: Some("sp-44".to_string()),
                            kind: AskKind::GuardAction,
                            category: RiskCategory::ExternalSubmit,
                            rule_id: Some("R-TEST-44".to_string()),
                            rule_layer: None,
                            matched_snippet: None,
                            summary: "Approve action".to_string(),
                            why_asked: "Testing lock release during AskGate".to_string(),
                            target_url: None,
                            actions_preview: vec!["click submit".to_string()],
                            merged_items: Vec::new(),
                            created_at: String::new(),
                        };
                        let outcome = gate_inner
                            .ask_and_wait(
                                Some("run-ask-a"),
                                req,
                                Some(&mut rx),
                                sink_inner.as_ref(),
                            )
                            .await;
                        // After Approve returns: Run A MUST have re-acquired the lock!
                        let held_after = locks_inner.held_locks_count("run-ask-a");
                        (held_before, outcome, held_after)
                    }
                },
            )
            .await
        });

        // Wait until Run A has emitted AskRequired and is parked at AskGate.
        tokio::time::timeout(Duration::from_secs(3), sink.notify.notified())
            .await
            .expect("Run A must emit AskRequired");
        let req_id = sink
            .take_first_request_id()
            .expect("AskRequired request_id captured");

        // At AskGate entry/wait: Run A MUST hold 0 resource locks!
        assert_eq!(
            locks.held_locks_count("run-ask-a"),
            0,
            "Run A must have released its resource lock before waiting at AskGate"
        );

        // Run B MUST be able to acquire the EXACT SAME resource lock immediately while Run A waits!
        let guard_b = tokio::time::timeout(
            Duration::from_millis(500),
            locks.lock_key_for_run("run-ask-b", &lock_key),
        )
        .await
        .expect("Run B must acquire the released lock while Run A waits at AskGate");
        assert_eq!(locks.held_locks_count("run-ask-b"), 1);

        // User approves Run A while Run B still holds the lock -> Run A waits for Run B to drop it,
        // proving Run A genuinely re-acquires the lock before continuing!
        let resolved = gate
            .resolve_with_decision(&req_id, kernel::AskDecision::ApproveOnce)
            .expect("resolve");
        assert!(resolved, "AskGate::resolve_with_decision must succeed");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            !run_a.is_finished(),
            "Run A must wait to re-acquire the resource lock until Run B releases it"
        );

        // Release Run B's lock -> Run A now re-acquires and finishes cleanly.
        drop(guard_b);
        assert_eq!(locks.held_locks_count("run-ask-b"), 0);

        let batch_out = tokio::time::timeout(Duration::from_secs(3), run_a)
            .await
            .expect("Run A must finish after Run B drops lock")
            .expect("join Run A");
        let (held_before, outcome, held_after) = match &batch_out[0] {
            Ok(v) => v,
            Err(e) => panic!("Run A worker failed: {e}"),
        };
        assert_eq!(*held_before, 1);
        assert!(matches!(outcome, AskOutcome::Approved { .. }));
        assert_eq!(
            *held_after, 1,
            "Run A must hold its resource lock again after AskGate approval"
        );
        assert_eq!(
            locks.held_locks_count("run-ask-a"),
            0,
            "Run A must release its lock when tool batch finishes"
        );
    });
}
