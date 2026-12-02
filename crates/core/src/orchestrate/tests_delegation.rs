use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use kernel::{EventSink, MessageRole, RunEvent, Store, StoredOutput, ToolCallRequest};
use serde_json::json;
use store::SqliteStore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::orchestrate::{
    compute_remaining_child_budget, wire_orchestrator, AdaptiveConcurrency, BuiltInRole,
    DelegateToolPayload, KeyedResourceLocks,
};
use crate::run::concurrency::{batch_key_scoped, run_indexed_batch_resilient, ResourceLockScope};
use crate::run::SubRunSpec;
use crate::tests::{message_request, responses, setup_runner_with_gateway};

/// Schedules one turn's tool calls with the key function and batch runner that
/// `RunEngine::execute_turn_tool_batch` uses, returning each worker's output in emission order.
async fn run_turn_batch<R, F, Fut>(
    conversation_id: &str,
    cap: usize,
    calls: Vec<ToolCallRequest>,
    worker: F,
) -> Vec<R>
where
    R: Send + 'static,
    F: Fn(usize, ToolCallRequest) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
{
    let scope = ResourceLockScope {
        conversation_id,
        ..ResourceLockScope::default()
    };
    let items = calls
        .into_iter()
        .map(|tc| (batch_key_scoped(&tc, &scope), tc))
        .collect();
    run_indexed_batch_resilient(
        items,
        cap,
        Arc::new(KeyedResourceLocks::new()),
        None,
        worker,
    )
    .await
    .into_iter()
    .map(|outcome| outcome.expect("batch worker finished"))
    .collect()
}

#[cfg(unix)]
#[tokio::test]
async fn operator_reworks_with_stored_ssh_evidence_and_verbal_claims_remain_incomplete() {
    use crate::tests::{local_sshd::LocalSshd, tool_call, tool_output};

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local gateway");
    let (temp, store, mut engine) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let sshd = LocalSshd::start(temp.path());
    let host = sshd.host();
    store.save_ssh_profile(&host).expect("local SSH profile");
    engine.ssh = Arc::new(crate::tools::SshManager::new(
        store.clone(),
        Arc::new(sshd.executor()),
    ));
    engine
        .ssh
        .connect_profile(&host.id, true)
        .await
        .expect("loopback SSH");
    let engine = wire_orchestrator(engine);
    let chat = store
        .create_conversation(Some("Delegate evidence".into()), None, None)
        .expect("new chat");
    store
        .add_message_branch(
            &chat.id,
            None,
            MessageRole::User,
            None,
            "PRIVATE_PARENT_HISTORY_SENTINEL_XYZ".into(),
            None,
            vec![],
            None,
        )
        .expect("parent-only history");
    let feedback = "Read the marker from the local SSH service.";
    let peer = tokio::spawn(async move {
        let worker = |text: &str| {
            responses::completed("resp_worker", responses::message(&json!({
            "status":"completed", "summary":text, "evidence":[], "unverified":[], "blockers":[]
        }).to_string()))
        };
        let verdict = |passed| {
            responses::completed("resp_verifier", responses::message(&json!({
            "passed":passed,"criteria":[{"text":"Report the measured marker","result": if passed { "met" } else { "not_met" },
            "checked": if passed { "stored SSH evidence in worker results" } else { "no stored evidence" }}],
            "rework": if passed { "" } else { feedback }
        }).to_string()))
        };
        let replies = [
            tool_call(
                "call_delegate",
                "delegate",
                json!({"task":"Read our local marker","role":"operator","acceptance_criteria":"Report the measured marker"}),
            ),
            worker("No tool was run."),
            verdict(false),
            tool_call(
                "call_probe",
                "ssh_exec",
                json!({"profile_id":host.id,"command":"printf '%s' LOCAL-SSH-MARKER"}),
            ),
            worker("Read LOCAL-SSH-MARKER."),
            verdict(true),
            responses::completed(
                "resp_main",
                responses::message("Verified LOCAL-SSH-MARKER."),
            ),
            tool_call(
                "call_no_evidence",
                "delegate",
                json!({"task":"Summarize availability","role":"researcher"}),
            ),
            worker("Availability claimed without inspection."),
            responses::completed(
                "resp_no_evidence",
                responses::message("No stored evidence."),
            ),
        ];
        let mut requests = Vec::new();
        for reply in replies {
            requests.push(responses::serve(&listener, "200 OK", "text/event-stream", &reply).await);
        }
        requests
    });
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let (first, work) = engine
        .prepare_send_message(&message_request(&chat.id, "Delegate a status check."))
        .expect("prepare");
    let done = engine
        .execute_run(work, sink.clone())
        .await
        .expect("delegate");
    assert_eq!(done.content, "Verified LOCAL-SSH-MARKER.");
    let (_, work) = engine
        .prepare_send_message(&message_request(&chat.id, "Ask for an unsupported claim."))
        .expect("prepare second");
    engine
        .execute_run(work, sink)
        .await
        .expect("return incomplete delegation");

    let requests = peer.await.expect("actual upstream inputs");
    assert_eq!(requests.len(), 10);
    let advertised = |index: usize, name: &str| {
        requests[index].body["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .any(|row| row["name"] == name)
    };
    assert!(advertised(0, "delegate"));
    assert!(!advertised(1, "delegate") && !advertised(2, "delegate"));
    assert!(requests[1].body["instructions"]
        .as_str()
        .expect("operator template")
        .contains("[LAYER 3: ROLE — OPERATOR v2]"));
    assert!(!requests[1].body["input"]
        .to_string()
        .contains("PRIVATE_PARENT_HISTORY_SENTINEL_XYZ"));
    assert!(requests[3].body["input"].to_string().contains(feedback));
    assert!(tool_output(&requests[4], "call_probe").contains("LOCAL-SSH-MARKER"));
    let accepted: DelegateToolPayload =
        serde_json::from_str(tool_output(&requests[6], "call_delegate"))
            .expect("typed accepted delegation");
    assert_eq!(accepted.role, BuiltInRole::Operator);
    assert_eq!(accepted.rework_attempts, 1);
    assert_eq!(accepted.verified, Some(true));
    assert_eq!(
        accepted.result.status,
        crate::tools::DelegateStatus::Completed
    );
    let reference = accepted
        .result
        .evidence
        .iter()
        .find(|id| id.starts_with("ref_sub_"))
        .expect("worker evidence");
    assert!(store
        .get_stored_output_for_conversation(&chat.id, reference)
        .expect("persisted SSH evidence")
        .content
        .contains("LOCAL-SSH-MARKER"));
    let unsupported: DelegateToolPayload =
        serde_json::from_str(tool_output(&requests[9], "call_no_evidence"))
            .expect("typed unsupported claim");
    assert_eq!(
        unsupported.result.status,
        crate::tools::DelegateStatus::Incomplete
    );
    assert!(unsupported.result.evidence.is_empty());

    let traces = store
        .list_run_trace(None, Some(&chat.id), 200)
        .expect("parent/child traces");
    let children: Vec<_> = traces
        .iter()
        .filter(|t| t.parent_run_id.as_deref() == Some(&first.run_id))
        .collect();
    assert!(children
        .iter()
        .any(|t| t.role.as_deref() == Some("operator") && t.summary.contains(reference)));
    assert!(children
        .iter()
        .any(|t| t.role.as_deref() == Some("verifier") && t.event == "verifier_rejected"));
    assert!(traces
        .iter()
        .any(|t| t.run_id == first.run_id && t.event == "delegate_rework"));
    let saved: DelegateToolPayload = serde_json::from_str(
        &traces
            .iter()
            .find(|t| t.run_id == first.run_id && t.event == "delegate_completed")
            .expect("published delegation card")
            .summary,
    )
    .expect("typed card");
    assert_eq!(saved, accepted);
}

#[tokio::test]
async fn scenario2_same_turn_concurrency_cap1_vs_cap3_identical_order_and_429_throttle() {
    // 1. Direct scheduler comparison: cap=1 vs cap=3 with reverse completion delays
    let calls = vec![
        ToolCallRequest {
            id: "c0".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r0"}"#.to_string(),
        },
        ToolCallRequest {
            id: "c1".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r1"}"#.to_string(),
        },
        ToolCallRequest {
            id: "c2".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r2"}"#.to_string(),
        },
    ];
    let delays_ms = [60_u64, 30_u64, 5_u64];

    let serial_out = run_turn_batch("conv-1", 1, calls.clone(), move |idx, tc| async move {
        tokio::time::sleep(Duration::from_millis(delays_ms[idx])).await;
        format!("{}:{}", tc.id, tc.arguments)
    })
    .await;

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let active_c = Arc::clone(&active);
    let peak_c = Arc::clone(&peak);
    let parallel_out = run_turn_batch("conv-1", 3, calls, move |idx, tc| {
        let a = Arc::clone(&active_c);
        let p = Arc::clone(&peak_c);
        async move {
            let now = a.fetch_add(1, Ordering::SeqCst) + 1;
            p.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(delays_ms[idx])).await;
            a.fetch_sub(1, Ordering::SeqCst);
            format!("{}:{}", tc.id, tc.arguments)
        }
    })
    .await;

    assert_eq!(
        serial_out, parallel_out,
        "cap=1 and cap=3 MUST produce byte-for-byte identical ordered outputs"
    );
    assert!(
        peak.load(Ordering::SeqCst) >= 2,
        "cap=3 should execute independent calls concurrently"
    );

    // 2. AdaptiveConcurrency unit check + real HTTP 429 integration on RunEngine
    let ctrl = AdaptiveConcurrency::default();
    assert_eq!(ctrl.current_cap(), 3);
    assert_eq!(ctrl.on_rate_limit(), (3, 2));
    assert_eq!(ctrl.on_rate_limit(), (2, 1));
    assert_eq!(ctrl.on_rate_limit(), (1, 1));

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local gateway");
    let (_dir, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 1, 0.0);
    let chat = store
        .create_conversation(Some("Local 429".into()), None, None)
        .expect("chat");
    let peer = tokio::spawn(async move {
        responses::serve(
            &listener,
            "429 Too Many Requests",
            "application/json",
            r#"{"error":{"message":"rate limited"}}"#,
        )
        .await;
        let reply = responses::completed("resp_recovered", responses::message("recovered"));
        responses::serve(&listener, "200 OK", "text/event-stream", &reply).await;
    });
    let (started, prepared) = runner
        .prepare_send_message(&message_request(&chat.id, "Test rate recovery."))
        .expect("prepare");
    assert_eq!(
        runner
            .execute_run(prepared, Arc::new(|_: RunEvent| {}))
            .await
            .expect("recovered")
            .content,
        "recovered"
    );
    assert_eq!(runner.current_tool_concurrency(), 2);
    assert!(store
        .list_run_trace(Some(&started.run_id), None, 50)
        .expect("trace")
        .iter()
        .any(|t| t.event == "concurrency_throttled"));
    peer.await.expect("real HTTP 429 and retry");
}

#[tokio::test]
async fn scenario3_limit_clamping_cascade_cancel_same_resource_queue_and_sub_run_no_finish_space() {
    // 1. Cumulative limit clamping across worker + verifier + rework
    let (steps, dur) = compute_remaining_child_budget(
        BuiltInRole::General,
        Some(12),
        Some(600),
        3,
        Duration::from_secs(45),
        0,
        Duration::from_secs(0),
    )
    .expect("initial budget available");
    assert_eq!(steps, 3, "must clamp to parent remaining steps");
    assert_eq!(
        dur,
        Duration::from_secs(45),
        "must clamp to parent remaining duration"
    );

    let (steps_after, dur_after) = compute_remaining_child_budget(
        BuiltInRole::Verifier,
        None,
        None,
        3,
        Duration::from_secs(45),
        2,
        Duration::from_secs(20),
    )
    .expect("remaining budget after 2 steps / 20s");
    assert_eq!(steps_after, 1, "must subtract cumulative worker steps");
    assert_eq!(
        dur_after,
        Duration::from_secs(25),
        "must subtract elapsed time"
    );

    assert!(
        compute_remaining_child_budget(
            BuiltInRole::General,
            None,
            None,
            3,
            Duration::from_secs(45),
            3,
            Duration::from_secs(10),
        )
        .is_none(),
        "must return None when cumulative steps exhaust parent remaining steps"
    );
    assert!(
        compute_remaining_child_budget(
            BuiltInRole::General,
            None,
            None,
            3,
            Duration::from_secs(45),
            1,
            Duration::from_secs(45),
        )
        .is_none(),
        "must return None when elapsed time exhausts parent remaining duration"
    );

    // 2. Same SSH host serialized, distinct SSH hosts concurrent
    let active_host_a = Arc::new(AtomicUsize::new(0));
    let peak_host_a = Arc::new(AtomicUsize::new(0));
    let active_total = Arc::new(AtomicUsize::new(0));
    let peak_total = Arc::new(AtomicUsize::new(0));

    let calls = vec![
        ToolCallRequest {
            id: "ssh-a1".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-a","command":"uptime"}"#.to_string(),
        },
        ToolCallRequest {
            id: "ssh-a2".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-a","command":"df -h"}"#.to_string(),
        },
        ToolCallRequest {
            id: "ssh-b1".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-b","command":"uptime"}"#.to_string(),
        },
    ];
    let a_a = Arc::clone(&active_host_a);
    let p_a = Arc::clone(&peak_host_a);
    let a_t = Arc::clone(&active_total);
    let p_t = Arc::clone(&peak_total);

    let out = run_turn_batch("conv-q", 3, calls, move |_idx, tc| {
        let a_a = Arc::clone(&a_a);
        let p_a = Arc::clone(&p_a);
        let a_t = Arc::clone(&a_t);
        let p_t = Arc::clone(&p_t);
        async move {
            let is_a = tc.arguments.contains("host-a");
            let tot = a_t.fetch_add(1, Ordering::SeqCst) + 1;
            p_t.fetch_max(tot, Ordering::SeqCst);
            if is_a {
                let cur = a_a.fetch_add(1, Ordering::SeqCst) + 1;
                p_a.fetch_max(cur, Ordering::SeqCst);
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
            if is_a {
                a_a.fetch_sub(1, Ordering::SeqCst);
            }
            a_t.fetch_sub(1, Ordering::SeqCst);
            tc.id
        }
    })
    .await;
    assert_eq!(out, vec!["ssh-a1", "ssh-a2", "ssh-b1"]);
    assert_eq!(
        peak_host_a.load(Ordering::SeqCst),
        1,
        "Same SSH host calls MUST execute serially"
    );
    assert!(
        peak_total.load(Ordering::SeqCst) >= 2,
        "Distinct SSH hosts should execute concurrently"
    );

    // Keep a real driver-owned logical space. Browser execution is disabled for this test.
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local gateway");
    let (_dir, store, engine) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let chat = store
        .create_conversation(Some("Parent space".into()), None, None)
        .expect("chat");
    let parent_space = engine
        .browser
        .allocate_space(Some(chat.id.clone()))
        .await
        .expect("allocate parent space");
    let (streaming, first_chunk) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let reply = responses::completed("resp_child", responses::message("First child finished."));
        responses::serve(&listener, "200 OK", "text/event-stream", &reply).await;
        let (mut socket, _) = responses::accept(&listener).await;
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"streaming\"}\n\n")
            .await.expect("open genuine streaming request");
        socket.flush().await.expect("first delta");
        streaming.send(()).expect("notify parent");
        let mut byte = [0u8; 1];
        match socket.read(&mut byte).await {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            Ok(bytes) => panic!("received {bytes} unexpected bytes after cancellation"),
            Err(error) => panic!("unexpected socket error awaiting cancellation: {error}"),
        }
    });
    let (parent_cancel, active) = watch::channel(false);
    let spec = |id: &str, cancel_rx| SubRunSpec {
        run_id: id.into(),
        parent_run_id: "parent-local".into(),
        conversation_id: chat.id.clone(),
        role: BuiltInRole::Researcher,
        custom_role: None,
        task_brief: format!("Brief {id}"),
        model_id: kernel::DEFAULT_MODEL_ID.into(),
        enable_thinking: false,
        enable_browser: false,
        parent_tainted_by_untrusted: false,
        max_steps: 4,
        max_duration: Duration::from_secs(30),
        cancel_rx,
    };
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let normal = engine
        .execute_sub_run(spec("sub-a", active.clone()), sink.clone())
        .await
        .expect("first child");
    assert!(!normal.cancelled);
    assert!(engine
        .browser
        .list_spaces()
        .await
        .expect("spaces after child")
        .iter()
        .any(|space| space.space_id == parent_space.space_id));
    let canceller = async {
        first_chunk
            .await
            .expect("upstream child is already streaming");
        let start = Instant::now();
        parent_cancel
            .send(true)
            .expect("cancel child through parent token");
        peer.await.expect("upstream saw a closed socket");
        start.elapsed()
    };
    let (stopped, socket_elapsed) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            engine.execute_sub_run(spec("sub-b", active), sink),
            canceller
        )
    })
    .await
    .expect("child and socket closed");
    assert!(stopped.expect("orderly cancellation").cancelled);
    assert!(socket_elapsed < Duration::from_secs(1));
    assert!(engine
        .browser
        .list_spaces()
        .await
        .expect("spaces after cancel")
        .iter()
        .any(|space| space.space_id == parent_space.space_id));
}

#[tokio::test]
async fn simple_greeting_uses_one_root_request_and_no_delegated_trace() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("gateway");
    let (_dir, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let runner = wire_orchestrator(runner);
    let chat = store
        .create_conversation(Some("Greetings".into()), None, None)
        .expect("chat");
    let peer = tokio::spawn(async move {
        let reply = responses::completed("resp_hi", responses::message("Hello!"));
        responses::serve(&listener, "200 OK", "text/event-stream", &reply).await
    });
    let (_, work) = runner
        .prepare_send_message(&message_request(&chat.id, "Hello"))
        .expect("prepare");
    assert_eq!(
        runner
            .execute_run(work, Arc::new(|_: RunEvent| {}))
            .await
            .expect("greeting")
            .content,
        "Hello!"
    );
    let request = peer.await.expect("root request");
    assert!(request.body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .any(|tool| tool["name"] == "delegate"));
    let traces = store
        .list_run_trace(None, Some(&chat.id), 100)
        .expect("real traces");
    assert!(!traces
        .iter()
        .any(|t| t.parent_run_id.is_some() || t.event.contains("delegate")));
}

#[test]
fn evidence_collector_accepts_only_real_stored_refs() {
    let dir = tempfile::tempdir().expect("temp SQLite");
    let store = SqliteStore::open_with_secret_mode(
        dir.path().join("evidence.db"),
        store::SecretBackendMode::File,
    )
    .expect("db");
    let conv_a = store
        .create_conversation(Some("Evidence A".to_string()), None, None)
        .expect("conv A");
    let conv_b = store
        .create_conversation(Some("Evidence B".to_string()), None, None)
        .expect("conv B");
    store
        .save_stored_output_for_conversation(
            Some(&conv_a.id),
            &StoredOutput {
                ref_id: "ref_sub_real01".to_string(),
                source: "sub_run:test:ssh_exec".to_string(),
                preview: "ok".to_string(),
                content: "full output".to_string(),
                total_chars: 11,
                created_at: Utc::now().to_rfc3339(),
            },
        )
        .expect("save ref");

    let refs = crate::orchestrate::collect_verified_evidence(
        &store,
        &conv_a.id,
        &[
            "ref_sub_fake99".to_string(),
            "artifact_fake_01".to_string(),
            "out_fake_02".to_string(),
        ],
        "Verified via ref_sub_real01 and hallucinated ref_tool_fake00 and artifact_hallucinated_9.",
    );
    assert_eq!(refs, vec!["ref_sub_real01".to_string()]);

    let cross_refs = crate::orchestrate::collect_verified_evidence(
        &store,
        &conv_b.id,
        &["ref_sub_real01".to_string()],
        "Attempted cross-conv evidence citation ref_sub_real01.",
    );
    assert!(
        cross_refs.is_empty(),
        "conversation B must never validate conversation A's stored ref as evidence"
    );
}
