//! 职责：`crates/app` 集成测试用例模块 `card6_r6_r7`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Card 6.4 (R6 Message Queue + `inject`) & Card 6.5 (R7 Gateway-Only Token Usage) E2E tests.
//! Model turns travel through the real NOEXP Responses client to a loopback Responses gateway.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::responses;
use crate::support;

use app::Command;
use app::{AppContext, SecretBackendMode};
use kernel::{
    EventSink, MessageQueueSnapshot, PermissionMode, QueuedMessageStatus, RunEvent, RunPhase,
    SendMessageRequest, DEFAULT_MODEL_ID,
};

/// The text an `input` item carries, whether its content is a string or `input_text` parts.
fn item_text(item: &Value) -> String {
    match &item["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}

/// Texts of every user item in a Responses request body's `input`, in order.
fn user_texts(body: &Value) -> Vec<String> {
    body["input"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|i| i["role"] == "user")
                .map(item_text)
                .collect()
        })
        .unwrap_or_default()
}

fn text_reply(text: &str) -> String {
    responses::streamed("resp_text", "", &[text], None)
}

fn usage_reply(text: &str, input_tokens: u64, output_tokens: u64) -> String {
    let usage = json!({
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "total_tokens": input_tokens + output_tokens,
    });
    responses::streamed("resp_usage", "", &[text], Some(usage))
}

async fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if pred() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

/// The shared NOEXP fixture with self-heal retries off, so one gateway reply is one model turn.
fn gateway_context(dir: &Path, addr: SocketAddr) -> AppContext {
    let ctx = support::context(dir, addr, "loopback-test");
    let mut cfg = ctx.get_config().expect("read NOEXP configuration");
    cfg.max_self_heal_retries = 0;
    ctx.save_config(&cfg).expect("disable self-heal retries");
    ctx
}

fn send_request(
    conversation_id: &str,
    parent_id: Option<String>,
    content: &str,
) -> SendMessageRequest {
    SendMessageRequest {
        conversation_id: conversation_id.to_string(),
        parent_id,
        content: content.to_string(),
        model: Some(DEFAULT_MODEL_ID.to_string()),
        skill_id: None,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    }
}

fn recording_sink() -> (Arc<Mutex<Vec<RunEvent>>>, Arc<dyn EventSink>) {
    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        captured.lock().expect("lock events").push(ev);
    });
    (events, sink)
}

fn run_async<F: std::future::Future<Output = ()>>(fut: F) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    rt.block_on(fut);
}

#[test]
fn r6_queue_crud_ordering_and_completion_dispatch() {
    run_async(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let first_started = Arc::new(Notify::new());
        let release_first = Arc::new(Notify::new());
        let observed_user_prompts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let req_counter = Arc::new(AtomicUsize::new(0));

        let first_started_srv = Arc::clone(&first_started);
        let release_first_srv = Arc::clone(&release_first);
        let observed_srv = Arc::clone(&observed_user_prompts);
        let counter_srv = Arc::clone(&req_counter);

        tokio::spawn(async move {
            loop {
                let (socket, request) = responses::accept(&listener).await;
                let fs = Arc::clone(&first_started_srv);
                let rf = Arc::clone(&release_first_srv);
                let obs = Arc::clone(&observed_srv);
                let ctr = Arc::clone(&counter_srv);
                tokio::spawn(async move {
                    let last_user = user_texts(&request.body).pop().unwrap_or_default();
                    let idx = ctr.fetch_add(1, Ordering::SeqCst);
                    obs.lock().expect("lock obs").push(last_user.clone());
                    if idx == 0 {
                        fs.notify_one();
                        rf.notified().await;
                    }
                    let body = text_reply(&format!("reply-for-{last_user}"));
                    responses::reply(socket, "200 OK", "text/event-stream", &body).await;
                });
            }
        });

        let ctx = gateway_context(dir.path(), addr);
        let conv = ctx
            .create_conversation(
                Some("R6 Queue Order".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let (events, sink) = recording_sink();

        // Start active run #1
        let started1 = ctx
            .send_message(
                send_request(&conv.id, None, "FIRST_ACTIVE"),
                Arc::clone(&sink),
            )
            .expect("send first");

        first_started.notified().await;

        // Enqueue 3 messages while run #1 is active, edit #1, delete #3
        let q1_val = ctx
            .dispatch(
                Command::EnqueueMessage {
                    conversation_id: conv.id.clone(),
                    content: "QUEUED_ONE_RAW".to_string(),
                    attachments: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("enqueue q1");
        let q1_id = q1_val["id"].as_str().expect("q1 id").to_string();

        let _q2_val = ctx
            .dispatch(
                Command::EnqueueMessage {
                    conversation_id: conv.id.clone(),
                    content: "QUEUED_TWO".to_string(),
                    attachments: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("enqueue q2");

        let q3_val = ctx
            .dispatch(
                Command::EnqueueMessage {
                    conversation_id: conv.id.clone(),
                    content: "QUEUED_DELETE_ME".to_string(),
                    attachments: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("enqueue q3");
        let q3_id = q3_val["id"].as_str().expect("q3 id").to_string();

        ctx.dispatch(
            Command::UpdateQueuedMessage {
                message_id: q1_id.clone(),
                content: "QUEUED_ONE_EDITED".to_string(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("update q1");

        ctx.dispatch(
            Command::DeleteQueuedMessage { message_id: q3_id },
            Arc::clone(&sink),
        )
        .await
        .expect("delete q3");

        let snap_val = ctx
            .dispatch(
                Command::ListQueuedMessages {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("list queued");
        let snap: MessageQueueSnapshot = serde_json::from_value(snap_val).expect("parse snap");
        assert!(!snap.paused);
        assert_eq!(snap.items.len(), 2);
        assert_eq!(snap.items[0].content, "QUEUED_ONE_EDITED");
        assert_eq!(snap.items[1].content, "QUEUED_TWO");

        // Release run #1 and wait for all 3 runs to emit Done
        release_first.notify_one();

        let all_done = wait_until(Duration::from_secs(10), || {
            let evs = events.lock().expect("lock events");
            let done_count = evs
                .iter()
                .filter(|e| matches!(e, RunEvent::Done(_)))
                .count();
            done_count >= 3
        })
        .await;
        assert!(all_done, "Expected 3 completed runs (1 active + 2 queued)");

        let prompts = observed_user_prompts.lock().expect("lock obs").clone();
        assert_eq!(
            prompts,
            vec!["FIRST_ACTIVE", "QUEUED_ONE_EDITED", "QUEUED_TWO"],
            "Queued messages must dispatch strictly in FIFO order"
        );

        // Every dispatched run emitted exactly 1 terminal Done event
        let done_run_ids: Vec<String> = events
            .lock()
            .expect("lock events")
            .iter()
            .filter_map(|e| match e {
                RunEvent::Done(d) => Some(d.run_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(done_run_ids.len(), 3);
        assert_eq!(done_run_ids[0], started1.run_id);
        assert_ne!(done_run_ids[1], done_run_ids[2]);

        // Queue should now be empty and queue:updated events emitted
        let final_snap: MessageQueueSnapshot = serde_json::from_value(
            ctx.dispatch(
                Command::ListQueuedMessages {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("final list"),
        )
        .expect("parse final snap");
        assert!(final_snap.items.is_empty());
        assert!(events
            .lock()
            .expect("lock events")
            .iter()
            .any(|e| matches!(e, RunEvent::QueueUpdated(_))));
    });
}

#[test]
fn r6_failed_and_cancelled_runs_pause_queue_and_resume_dispatches() {
    run_async(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let req_counter = Arc::new(AtomicUsize::new(0));
        let cancel_started = Arc::new(Notify::new());
        let fail_started = Arc::new(Notify::new());
        let fail_release = Arc::new(Notify::new());

        let ctr_srv = Arc::clone(&req_counter);
        let cancel_srv = Arc::clone(&cancel_started);
        let fail_srv = Arc::clone(&fail_started);
        let fail_rel_srv = Arc::clone(&fail_release);

        tokio::spawn(async move {
            loop {
                let (socket, _request) = responses::accept(&listener).await;
                let ctr = Arc::clone(&ctr_srv);
                let cs = Arc::clone(&cancel_srv);
                let fs = Arc::clone(&fail_srv);
                let fr = Arc::clone(&fail_rel_srv);
                tokio::spawn(async move {
                    let idx = ctr.fetch_add(1, Ordering::SeqCst);
                    if idx == 0 {
                        // Request 0: wait so a queue item can be enqueued, then fail with HTTP 500
                        fs.notify_one();
                        fr.notified().await;
                        let err_body = r#"{"error":{"message":"simulated failure"}}"#;
                        responses::reply(
                            socket,
                            "500 Internal Server Error",
                            "application/json",
                            err_body,
                        )
                        .await;
                    } else if idx == 1 {
                        // Request 1 (resumed queued msg): succeed immediately
                        let body = text_reply("resumed-ok");
                        responses::reply(socket, "200 OK", "text/event-stream", &body).await;
                    } else if idx == 2 {
                        // Request 2: keep the connection open without replying until the client cancels
                        cs.notify_one();
                        let _held = socket;
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    } else {
                        let body = text_reply("after-cancel-resume");
                        responses::reply(socket, "200 OK", "text/event-stream", &body).await;
                    }
                });
            }
        });

        let ctx = gateway_context(dir.path(), addr);
        let conv = ctx
            .create_conversation(
                Some("R6 Pause Resume".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let (events, sink) = recording_sink();

        // 1) Failed run must pause queue
        let _started = ctx
            .send_message(send_request(&conv.id, None, "WILL_FAIL"), Arc::clone(&sink))
            .expect("send failing run");

        fail_started.notified().await;
        ctx.dispatch(
            Command::EnqueueMessage {
                conversation_id: conv.id.clone(),
                content: "QUEUED_AFTER_FAIL".to_string(),
                attachments: Vec::new(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("enqueue after fail");
        fail_release.notify_one();

        let failed_seen = wait_until(Duration::from_secs(5), || {
            events
                .lock()
                .expect("lock events")
                .iter()
                .any(|e| matches!(e, RunEvent::Phase(p) if p.phase == RunPhase::Failed))
        })
        .await;
        assert!(failed_seen, "Expected Failed phase");

        // Wait briefly to ensure paused queue did NOT auto-dispatch
        let paused_ok = wait_until(Duration::from_secs(3), || {
            ctx.store
                .list_message_queue(&conv.id)
                .map(|s| s.paused && s.items.len() == 1)
                .unwrap_or(false)
        })
        .await;
        assert!(paused_ok, "Queue must pause after failed run");
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(
            req_counter.load(Ordering::SeqCst),
            1,
            "Paused queue must NOT auto-dispatch after failure"
        );

        // Resume queue -> dispatches QUEUED_AFTER_FAIL
        ctx.dispatch(
            Command::ResumeMessageQueue {
                conversation_id: conv.id.clone(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("resume after fail");

        let resumed_done = wait_until(Duration::from_secs(5), || {
            events
                .lock()
                .expect("lock events")
                .iter()
                .any(|e| matches!(e, RunEvent::Done(_)))
        })
        .await;
        assert!(resumed_done, "Resumed queued message must run and complete");

        // 2) Cancelled run must pause queue
        let started_cancel = ctx
            .send_message(
                send_request(&conv.id, None, "WILL_CANCEL"),
                Arc::clone(&sink),
            )
            .expect("send cancellable run");

        cancel_started.notified().await;
        ctx.dispatch(
            Command::EnqueueMessage {
                conversation_id: conv.id.clone(),
                content: "QUEUED_AFTER_CANCEL".to_string(),
                attachments: Vec::new(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("enqueue after cancel");

        assert!(ctx.cancel_run(&started_cancel.run_id));
        let cancelled_paused = wait_until(Duration::from_secs(5), || {
            ctx.store
                .list_message_queue(&conv.id)
                .map(|s| s.paused && s.items.len() == 1)
                .unwrap_or(false)
        })
        .await;
        assert!(cancelled_paused, "Queue must pause after cancelled run");
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(
            req_counter.load(Ordering::SeqCst),
            3,
            "Paused queue must NOT auto-dispatch after cancellation"
        );
    });
}

#[test]
fn r6_inject_delivers_mid_run_between_tool_calls() {
    run_async(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let ws = tempfile::tempdir().expect("ws tempdir");
        std::fs::write(ws.path().join("hello.txt"), "hello world\n").expect("write fixture");

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let turn1_started = Arc::new(Notify::new());
        let release_turn1 = Arc::new(Notify::new());
        let turn2_body: Arc<Mutex<Value>> = Arc::new(Mutex::new(Value::Null));
        let turn_counter = Arc::new(AtomicUsize::new(0));

        let t1_start = Arc::clone(&turn1_started);
        let t1_rel = Arc::clone(&release_turn1);
        let t2_body = Arc::clone(&turn2_body);
        let ctr_srv = Arc::clone(&turn_counter);

        tokio::spawn(async move {
            loop {
                let (socket, request) = responses::accept(&listener).await;
                let s1 = Arc::clone(&t1_start);
                let r1 = Arc::clone(&t1_rel);
                let b2 = Arc::clone(&t2_body);
                let ctr = Arc::clone(&ctr_srv);
                tokio::spawn(async move {
                    let idx = ctr.fetch_add(1, Ordering::SeqCst);
                    let body = if idx == 0 {
                        s1.notify_one();
                        r1.notified().await;
                        responses::tool_call(
                            "tc_read_1",
                            "workspace_read_file",
                            r#"{"path":"hello.txt"}"#,
                        )
                    } else {
                        *b2.lock().expect("lock t2") = request.body;
                        text_reply("saw injected message")
                    };
                    responses::reply(socket, "200 OK", "text/event-stream", &body).await;
                });
            }
        });

        let ctx = gateway_context(dir.path(), addr);
        let conv = ctx
            .create_conversation(
                Some("R6 Inject".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&ws.path().to_string_lossy()))
            .expect("bind ws");
        ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
            .await
            .expect("set perm");
        let (events, sink) = recording_sink();

        let started = ctx
            .send_message(
                send_request(&conv.id, None, "Read hello.txt"),
                Arc::clone(&sink),
            )
            .expect("send");

        turn1_started.notified().await;

        // Enqueue a message then click "Interrupt now" (`InjectRunMessage` with `queued_message_id`)
        let queued = ctx
            .dispatch(
                Command::EnqueueMessage {
                    conversation_id: conv.id.clone(),
                    content: "URGENT_MID_RUN_INJECT".to_string(),
                    attachments: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("enqueue");
        let queued_id = queued["id"].as_str().expect("queued id").to_string();

        let inject_res = ctx
            .dispatch(
                Command::InjectRunMessage {
                    conversation_id: conv.id.clone(),
                    run_id: Some(started.run_id.clone()),
                    content: "URGENT_MID_RUN_INJECT".to_string(),
                    queued_message_id: Some(queued_id),
                    delivery_mode: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("inject mid run");
        assert_eq!(inject_res["mode"], "queued_into_active_run");
        assert_eq!(inject_res["runId"], started.run_id);

        // The draft stays pending (still withdrawable) until the run claims it between tool calls
        let snap = ctx
            .store
            .list_message_queue(&conv.id)
            .expect("list after inject");
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.items[0].status, QueuedMessageStatus::Pending);

        release_turn1.notify_one();

        let done = wait_until(Duration::from_secs(8), || {
            events
                .lock()
                .expect("lock events")
                .iter()
                .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == started.run_id))
        })
        .await;
        assert!(
            done,
            "Active run must complete after receiving injected message"
        );
        let after = ctx
            .store
            .list_message_queue(&conv.id)
            .expect("list after delivery");
        assert!(
            after.items.is_empty(),
            "the delivered draft leaves the queue; got {after:?}"
        );

        let body = turn2_body.lock().expect("lock t2").clone();
        let input = body["input"].as_array().cloned().unwrap_or_default();
        let tool_output_at = input
            .iter()
            .position(|i| i["type"] == "function_call_output" && i["call_id"] == "tc_read_1");
        assert!(
        tool_output_at.is_some(),
        "Turn 2 must carry the first tool call's result, i.e. the inject lands between tool calls; got: {body}"
    );
        assert!(
            user_texts(&body)
                .iter()
                .any(|c| c.contains("URGENT_MID_RUN_INJECT")),
            "Turn 2 gateway request must contain the mid-run injected user message; got: {body}"
        );
    });
}

#[test]
fn r6_startup_r5_assertion_recovers_orphaned_dispatched_message() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("r6-startup.db");

    let conv_id = {
        let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("open initial");
        let conv = ctx
            .create_conversation(
                Some("R6 Startup".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let q = ctx
            .store
            .enqueue_message(&conv.id, "ORPHANED_DISPATCHED_MSG", &[])
            .expect("enqueue");
        let dequeued = ctx
            .store
            .claim_queued_message(&conv.id, "ghost-run-id-never-recorded", None)
            .expect("dequeue");
        assert_eq!(
            dequeued.as_ref().map(|m| m.id.as_str()),
            Some(q.id.as_str())
        );
        assert_eq!(
            dequeued.as_ref().map(|m| m.status),
            Some(QueuedMessageStatus::Dispatched)
        );
        conv.id
    };

    // Reopen AppContext: startup R5 assertion must detect orphaned dispatched message,
    // recover it safely back to pending, and pause the conversation queue.
    let reopened = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("reopen with orphan recovery");
    let snap = reopened
        .store
        .list_message_queue(&conv_id)
        .expect("list after startup recovery");
    assert!(snap.paused, "Orphaned recovery must pause queue safely");
    assert_eq!(snap.items.len(), 1);
    assert_eq!(snap.items[0].content, "ORPHANED_DISPATCHED_MSG");
    assert_eq!(snap.items[0].status, QueuedMessageStatus::Pending);
    assert_eq!(snap.items[0].dispatched_run_id, None);
}

#[test]
fn r6_runtime_dispatch_error_reverts_dispatched_item_to_pending_and_pauses_queue() {
    let ctx = AppContext::open_in_memory().expect("open ctx");
    let conv = ctx
        .create_conversation(
            Some("R6 Dispatch Error".into()),
            Some(DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("create conv");
    let queued = ctx
        .store
        .enqueue_message(&conv.id, "MUST_REVERT_ON_DISPATCH_ERR", &[])
        .expect("enqueue");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    // Invoking dispatch outside a Tokio runtime causes `tokio::spawn` after dequeue to be caught
    // or rejected cleanly; verify `resume_message_queue` outside Tokio runtime fails and reverts.
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.resume_message_queue(&conv.id, sink)
    }));
    assert!(
        err.is_err() || err.is_ok_and(|r| r.is_err()),
        "Expected dispatch error outside Tokio runtime"
    );

    let snap = ctx
        .store
        .list_message_queue(&conv.id)
        .expect("list after dispatch error");
    assert!(snap.paused, "Dispatch error must pause queue");
    assert_eq!(snap.items.len(), 1);
    assert_eq!(snap.items[0].id, queued.id);
    assert_eq!(
        snap.items[0].status,
        QueuedMessageStatus::Pending,
        "Failed dispatch must revert orphaned dispatched item back to pending"
    );
    assert_eq!(snap.items[0].dispatched_run_id, None);
}

fn usage_events(events: &Mutex<Vec<RunEvent>>) -> Vec<kernel::RunUsagePayload> {
    events
        .lock()
        .expect("lock")
        .iter()
        .filter_map(|e| match e {
            RunEvent::UsageUpdate(u) => Some(u.clone()),
            _ => None,
        })
        .collect()
}

async fn wait_done(events: &Mutex<Vec<RunEvent>>, run_id: &str) -> bool {
    wait_until(Duration::from_secs(20), || {
        events
            .lock()
            .expect("lock")
            .iter()
            .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == run_id))
    })
    .await
}

#[test]
fn r7_gateway_reported_usage_emits_exact_values_and_accumulates_per_conversation() {
    run_async(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        // The real NOEXP directory carries no context window; the run reports the window NOEXP
        // publishes for its GPT-6 text models.
        let directory = responses::directory(&[DEFAULT_MODEL_ID]);
        let replies = vec![
            usage_reply("first reply", 420, 85),
            usage_reply("second reply", 610, 90),
        ];
        let (_requests, gateway) = responses::scripted_with(listener, directory, replies);

        let ctx = gateway_context(dir.path(), addr);
        let conv = ctx
            .create_conversation(
                Some("R7 Exact Usage".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let (events, sink) = recording_sink();

        // Call 1
        let started1 = ctx
            .send_message(send_request(&conv.id, None, "turn 1"), Arc::clone(&sink))
            .expect("send 1");
        assert!(
            wait_done(&events, &started1.run_id).await,
            "run 1 must complete"
        );

        // Call 2 in same conversation
        let parent = Some(started1.assistant_message_id.clone());
        let started2 = ctx
            .send_message(send_request(&conv.id, parent, "turn 2"), Arc::clone(&sink))
            .expect("send 2");
        assert!(
            wait_done(&events, &started2.run_id).await,
            "run 2 must complete"
        );

        let usage_events = usage_events(&events);
        assert_eq!(
            usage_events.len(),
            2,
            "Expected 1 UsageUpdate per model call"
        );

        assert_eq!(usage_events[0].input_tokens, Some(420));
        assert_eq!(usage_events[0].output_tokens, Some(85));
        // CTX-ACCT-01: the context figure is the request's reported total (input plus output,
        // pi `calculateContextTokens`), the same figure the budget drawer anchors on; the
        // reply's output is part of the context the next request sends.
        assert_eq!(usage_events[0].context_tokens, Some(505));
        assert_eq!(usage_events[0].context_window, Some(1_050_000));
        assert_eq!(usage_events[0].conversation_input_tokens, Some(420));
        assert_eq!(usage_events[0].conversation_output_tokens, Some(85));

        assert_eq!(usage_events[1].input_tokens, Some(610));
        assert_eq!(usage_events[1].output_tokens, Some(90));
        assert_eq!(usage_events[1].context_tokens, Some(700));
        assert_eq!(usage_events[1].conversation_input_tokens, Some(1030));
        assert_eq!(usage_events[1].conversation_output_tokens, Some(175));
        gateway.await.expect("serve both Responses turns");
    });
}

#[test]
fn r7_gateway_omitted_usage_emits_null_with_zero_estimation() {
    run_async(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let replies = vec![text_reply("reply without any gateway usage field")];
        let (_requests, gateway) = responses::scripted(listener, replies);

        let ctx = gateway_context(dir.path(), addr);
        let conv = ctx
            .create_conversation(
                Some("R7 Null Usage".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");
        let (events, sink) = recording_sink();

        let prompt = "tell me something long enough that an estimator would produce > 0 tokens";
        let started = ctx
            .send_message(send_request(&conv.id, None, prompt), Arc::clone(&sink))
            .expect("send");
        assert!(
            wait_done(&events, &started.run_id).await,
            "run must complete"
        );

        let usage_events = usage_events(&events);
        assert_eq!(
            usage_events.len(),
            1,
            "UsageUpdate must still fire when gateway omits usage"
        );
        let u = &usage_events[0];
        assert_eq!(
            u.input_tokens, None,
            "ZERO estimation fallback for input_tokens"
        );
        assert_eq!(
            u.output_tokens, None,
            "ZERO estimation fallback for output_tokens"
        );
        assert_eq!(
            u.context_tokens, None,
            "ZERO estimation fallback for context_tokens"
        );
        assert_eq!(u.conversation_input_tokens, None);
        assert_eq!(u.conversation_output_tokens, None);

        let serialized = serde_json::to_value(u).expect("serialize RunUsagePayload");
        assert!(serialized["inputTokens"].is_null());
        assert!(serialized["outputTokens"].is_null());
        assert!(serialized["contextTokens"].is_null());
        assert!(serialized["conversationInputTokens"].is_null());
        assert!(serialized["conversationOutputTokens"].is_null());
        gateway.await.expect("serve the Responses turn");
    });
}
