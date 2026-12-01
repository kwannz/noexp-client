//! Card 6.4 (R6 Message Queue + `inject`) & Card 6.5 (R7 Gateway-Only Token Usage) E2E tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use app::{AppContext, SecretBackendMode};
use kernel::{
    Command, EventSink, GlobalConfig, MessageQueueSnapshot, PermissionMode, QueuedMessageStatus,
    RunEvent, RunPhase, SendMessageRequest,
};

async fn read_http_req(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = socket.read(&mut chunk).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().ok();
                        }
                    }
                }
            }
        }
        if let Some(hend) = header_end {
            let expected = hend + content_len.unwrap_or(0);
            if buf.len() >= expected {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn extract_http_body(raw: &str) -> Value {
    let body = raw
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or("");
    serde_json::from_str(body).unwrap_or_else(|_| json!({}))
}

fn sse_resp(sse: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sse.len(),
        sse
    )
}

fn sse_text_reply(content: &str) -> String {
    let payload = json!({
        "choices": [{
            "delta": { "content": content }
        }]
    });
    format!("data: {payload}\n\ndata: [DONE]\n\n")
}

fn sse_tool_call(id: &str, name: &str, arguments: Value) -> String {
    let payload = json!({
        "choices": [{
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments.to_string(),
                    }
                }]
            }
        }]
    });
    format!("data: {payload}\n\ndata: [DONE]\n\n")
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

fn configure_local_gateway(ctx: &AppContext, base_url: &str) {
    let mut cfg = GlobalConfig::default();
    cfg.gateway_base_url = base_url.to_string();
    cfg.default_model = "gpt-4.1".to_string();
    cfg.max_self_heal_retries = 0;
    ctx.save_config(&cfg).expect("save local gateway config");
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
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let fs = Arc::clone(&first_started_srv);
            let rf = Arc::clone(&release_first_srv);
            let obs = Arc::clone(&observed_srv);
            let ctr = Arc::clone(&counter_srv);
            tokio::spawn(async move {
                let raw = read_http_req(&mut socket).await;
                let body = extract_http_body(&raw);
                let last_user = body["messages"]
                    .as_array()
                    .and_then(|arr| {
                        arr.iter()
                            .rev()
                            .find(|m| m["role"] == "user")
                            .and_then(|m| m["content"].as_str())
                            .map(ToString::to_string)
                    })
                    .unwrap_or_default();
                let idx = ctr.fetch_add(1, Ordering::SeqCst);
                obs.lock().expect("lock obs").push(last_user.clone());
                if idx == 0 {
                    fs.notify_one();
                    rf.notified().await;
                }
                let resp = sse_resp(&sse_text_reply(&format!("reply-for-{last_user}")));
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let ctx = AppContext::open_in_memory().expect("open ctx");
    configure_local_gateway(&ctx, &format!("http://{addr}/v1"));
    let conv = ctx
        .create_conversation(Some("R6 Queue Order".into()), Some("gpt-4.1".into()), None)
        .expect("create conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        events_sink.lock().expect("lock events").push(ev);
    });

    // Start active run #1
    let started1 = ctx
        .send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "FIRST_ACTIVE".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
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
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let ctr = Arc::clone(&ctr_srv);
            let cs = Arc::clone(&cancel_srv);
            let fs = Arc::clone(&fail_srv);
            let fr = Arc::clone(&fail_rel_srv);
            tokio::spawn(async move {
                let _raw = read_http_req(&mut socket).await;
                let idx = ctr.fetch_add(1, Ordering::SeqCst);
                if idx == 0 {
                    // Request 0: wait briefly so queue item can be enqueued, then return 500 failure
                    fs.notify_one();
                    fr.notified().await;
                    let err_body = r#"{"error":{"message":"simulated failure"}}"#;
                    let resp = format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err_body.len(),
                        err_body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                } else if idx == 1 {
                    // Request 1 (resumed queued msg): succeed immediately
                    let resp = sse_resp(&sse_text_reply("resumed-ok"));
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                } else if idx == 2 {
                    // Request 2: hang until client cancels
                    cs.notify_one();
                    tokio::time::sleep(Duration::from_secs(10)).await;
                } else {
                    let resp = sse_resp(&sse_text_reply("after-cancel-resume"));
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                }
            });
        }
    });

    let ctx = AppContext::open_in_memory().expect("open ctx");
    configure_local_gateway(&ctx, &format!("http://{addr}/v1"));
    let conv = ctx
        .create_conversation(Some("R6 Pause Resume".into()), Some("gpt-4.1".into()), None)
        .expect("create conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let evs_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        evs_sink.lock().expect("lock events").push(ev);
    });

    // 1) Failed run must pause queue
    let _started = ctx
        .send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "WILL_FAIL".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            Arc::clone(&sink),
        )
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
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "WILL_CANCEL".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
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
    let ws = tempfile::tempdir().expect("ws tempdir");
    std::fs::write(ws.path().join("hello.txt"), "hello world\n").expect("write fixture");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let turn1_started = Arc::new(Notify::new());
    let release_turn1 = Arc::new(Notify::new());
    let turn2_messages: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let turn_counter = Arc::new(AtomicUsize::new(0));

    let t1_start = Arc::clone(&turn1_started);
    let t1_rel = Arc::clone(&release_turn1);
    let t2_msgs = Arc::clone(&turn2_messages);
    let ctr_srv = Arc::clone(&turn_counter);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let s1 = Arc::clone(&t1_start);
            let r1 = Arc::clone(&t1_rel);
            let m2 = Arc::clone(&t2_msgs);
            let ctr = Arc::clone(&ctr_srv);
            tokio::spawn(async move {
                let raw = read_http_req(&mut socket).await;
                let body = extract_http_body(&raw);
                let idx = ctr.fetch_add(1, Ordering::SeqCst);
                if idx == 0 {
                    s1.notify_one();
                    r1.notified().await;
                    let resp = sse_resp(&sse_tool_call(
                        "tc_read_1",
                        "workspace_read_file",
                        json!({ "path": "hello.txt" }),
                    ));
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                } else {
                    if let Some(arr) = body["messages"].as_array() {
                        *m2.lock().expect("lock t2") = arr.clone();
                    }
                    let resp = sse_resp(&sse_text_reply("saw injected message"));
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                }
            });
        }
    });

    let ctx = AppContext::open_in_memory().expect("open ctx");
    configure_local_gateway(&ctx, &format!("http://{addr}/v1"));
    let conv = ctx
        .create_conversation(Some("R6 Inject".into()), Some("gpt-4.1".into()), None)
        .expect("create conv");
    ctx.bind_workspace(&conv.id, Some(&ws.path().to_string_lossy()))
        .expect("bind ws");
    ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .await
        .expect("set perm");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let evs_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        evs_sink.lock().expect("lock events").push(ev);
    });

    let started = ctx
        .send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Read hello.txt".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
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
            },
            Arc::clone(&sink),
        )
        .await
        .expect("inject mid run");
    assert_eq!(inject_res["mode"], "queued_into_active_run");
    assert_eq!(inject_res["runId"], started.run_id);

    // Queued item was removed from queue upon immediate inject
    let snap = ctx
        .store
        .list_message_queue(&conv.id)
        .expect("list after inject");
    assert!(snap.items.is_empty());

    release_turn1.notify_one();

    let done = wait_until(Duration::from_secs(8), || {
        events
            .lock()
            .expect("lock events")
            .iter()
            .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == started.run_id))
    })
    .await;
    assert!(done, "Active run must complete after receiving injected message");

    let msgs = turn2_messages.lock().expect("lock t2");
    assert!(
        msgs.iter().any(|m| {
            m["role"] == "user"
                && m["content"]
                    .as_str()
                    .is_some_and(|c| c.contains("URGENT_MID_RUN_INJECT"))
        }),
        "Turn 2 gateway request must contain the mid-run injected user message; got: {msgs:?}"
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
            .create_conversation(Some("R6 Startup".into()), Some("gpt-4.1".into()), None)
            .expect("create conv");
        let q = ctx
            .store
            .enqueue_message(&conv.id, "ORPHANED_DISPATCHED_MSG", &[])
            .expect("enqueue");
        let dequeued = ctx
            .store
            .dequeue_next_queued_message(&conv.id, "ghost-run-id-never-recorded")
            .expect("dequeue");
        assert_eq!(dequeued.as_ref().map(|m| m.id.as_str()), Some(q.id.as_str()));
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
        .create_conversation(Some("R6 Dispatch Error".into()), Some("gpt-4.1".into()), None)
        .expect("create conv");
    let queued = ctx
        .store
        .enqueue_message(&conv.id, "MUST_REVERT_ON_DISPATCH_ERR", &[])
        .expect("enqueue");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    // Invoking dispatch outside a Tokio runtime causes `spawn_send_message_with_run_id_gated`
    // to fail right after `dequeue_next_queued_message` marked the row `'dispatched'`.
    let err = core::run::queue_dispatcher::dispatch_next_queued_if_ready(
        &ctx.runner,
        &conv.id,
        sink,
    );
    assert!(err.is_err(), "Expected dispatch error outside Tokio runtime");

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

fn sse_text_reply_with_usage(content: &str, prompt_tokens: u64, completion_tokens: u64) -> String {
    let chunk1 = json!({
        "choices": [{
            "delta": { "content": content }
        }]
    });
    let chunk2 = json!({
        "choices": [],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens,
        }
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

#[test]
fn r7_gateway_reported_usage_emits_exact_values_and_accumulates_per_conversation() {
    run_async(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let call_num = Arc::new(AtomicUsize::new(0));
        let call_srv = Arc::clone(&call_num);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let ctr = Arc::clone(&call_srv);
                tokio::spawn(async move {
                    let _raw = read_http_req(&mut socket).await;
                    let idx = ctr.fetch_add(1, Ordering::SeqCst);
                    let sse = if idx == 0 {
                        sse_text_reply_with_usage("first reply", 420, 85)
                    } else {
                        sse_text_reply_with_usage("second reply", 610, 90)
                    };
                    let resp = sse_resp(&sse);
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        let ctx = AppContext::open_in_memory().expect("open ctx");
        configure_local_gateway(&ctx, &format!("http://{addr}/v1"));
        let conv = ctx
            .create_conversation(Some("R7 Exact Usage".into()), Some("gpt-4.1".into()), None)
            .expect("create conv");

        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let evs_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            evs_sink.lock().expect("lock events").push(ev);
        });

        // Call 1
        let started1 = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "turn 1".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .expect("send 1");
        let done1 = wait_until(Duration::from_secs(5), || {
            events
                .lock()
                .expect("lock")
                .iter()
                .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == started1.run_id))
        })
        .await;
        assert!(done1, "run 1 must complete");

        // Call 2 in same conversation
        let started2 = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: Some(started1.assistant_message_id.clone()),
                    content: "turn 2".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .expect("send 2");
        let done2 = wait_until(Duration::from_secs(5), || {
            events
                .lock()
                .expect("lock")
                .iter()
                .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == started2.run_id))
        })
        .await;
        assert!(done2, "run 2 must complete");

        let usage_events: Vec<kernel::RunUsagePayload> = events
            .lock()
            .expect("lock")
            .iter()
            .filter_map(|e| match e {
                RunEvent::UsageUpdate(u) => Some(u.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(usage_events.len(), 2, "Expected 1 UsageUpdate per model call");

        assert_eq!(usage_events[0].input_tokens, Some(420));
        assert_eq!(usage_events[0].output_tokens, Some(85));
        assert_eq!(usage_events[0].context_tokens, Some(420));
        assert!(usage_events[0].context_window.is_some_and(|w| w > 0));
        assert_eq!(usage_events[0].conversation_input_tokens, Some(420));
        assert_eq!(usage_events[0].conversation_output_tokens, Some(85));

        assert_eq!(usage_events[1].input_tokens, Some(610));
        assert_eq!(usage_events[1].output_tokens, Some(90));
        assert_eq!(usage_events[1].context_tokens, Some(610));
        assert_eq!(usage_events[1].conversation_input_tokens, Some(1030));
        assert_eq!(usage_events[1].conversation_output_tokens, Some(175));
    });
}

#[test]
fn r7_gateway_omitted_usage_emits_null_with_zero_estimation() {
    run_async(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let _raw = read_http_req(&mut socket).await;
                let resp = sse_resp(&sse_text_reply("reply without any gateway usage field"));
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        let ctx = AppContext::open_in_memory().expect("open ctx");
        configure_local_gateway(&ctx, &format!("http://{addr}/v1"));
        let conv = ctx
            .create_conversation(Some("R7 Null Usage".into()), Some("gpt-4.1".into()), None)
            .expect("create conv");

        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let evs_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            evs_sink.lock().expect("lock events").push(ev);
        });

        let started = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "tell me something long enough that an estimator would produce > 0 tokens".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
                Arc::clone(&sink),
            )
            .expect("send");
        let done = wait_until(Duration::from_secs(5), || {
            events
                .lock()
                .expect("lock")
                .iter()
                .any(|e| matches!(e, RunEvent::Done(d) if d.run_id == started.run_id))
        })
        .await;
        assert!(done, "run must complete");

        let usage_events: Vec<kernel::RunUsagePayload> = events
            .lock()
            .expect("lock")
            .iter()
            .filter_map(|e| match e {
                RunEvent::UsageUpdate(u) => Some(u.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(usage_events.len(), 1, "UsageUpdate must still fire when gateway omits usage");
        let u = &usage_events[0];
        assert_eq!(u.input_tokens, None, "ZERO estimation fallback for input_tokens");
        assert_eq!(u.output_tokens, None, "ZERO estimation fallback for output_tokens");
        assert_eq!(u.context_tokens, None, "ZERO estimation fallback for context_tokens");
        assert_eq!(u.conversation_input_tokens, None);
        assert_eq!(u.conversation_output_tokens, None);

        let serialized = serde_json::to_value(u).expect("serialize RunUsagePayload");
        assert!(serialized["inputTokens"].is_null());
        assert!(serialized["outputTokens"].is_null());
        assert!(serialized["contextTokens"].is_null());
        assert!(serialized["conversationInputTokens"].is_null());
        assert!(serialized["conversationOutputTokens"].is_null());
    });
}
