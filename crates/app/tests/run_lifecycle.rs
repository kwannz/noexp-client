//! 职责：验证 `PiRuntime` 运行生命周期不变量（空助手节点清理、流中途取消保留已收片段、重启崩溃恢复 `R5`、HTTP 200 错误体单次失败不盲目重发）。
//! 边界与依赖：位于 `crates/app/tests`，驱动真实 `AppContext`、SQLite 与回环 Responses 网关。
//! 核心不变量/约束：零内容失败或取消必须删除空助手节点；流中途取消保留已接收增量；崩溃恢复后 `in_progress_run_count == 0`。

use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use kernel::{
    EventSink, MessageRole, RunEvent, RunPhase, SendMessageRequest, Store, DEFAULT_MODEL_ID,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

#[test]
fn failed_or_cancelled_empty_reply_is_removed_from_the_message_tree() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        for cancel in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ctx = support::open(dir.path(), peer.local_addr().unwrap());
            let _peer_task = tokio::spawn(async move {
                while let Ok((sock, _)) = peer.accept().await {
                    if !cancel {
                        responses::reply(
                            sock,
                            "401 Unauthorized",
                            "application/json",
                            r#"{"code":"INVALID_API_KEY","message":"bad key"}"#,
                        )
                        .await;
                    } else {
                        tokio::time::sleep(Duration::from_secs(15)).await;
                        drop(sock);
                    }
                }
            });
            let conversation = ctx.create_conversation(None, None, None).unwrap();

            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&events);
            let done = Arc::new(Notify::new());
            let done_c = Arc::clone(&done);
            let sink: Arc<dyn EventSink> = Arc::new(move |event| {
                let is_term = matches!(&event, RunEvent::Phase(p) if p.terminal);
                captured.lock().unwrap().push(event);
                if is_term {
                    done_c.notify_one();
                }
            });

            let started = ctx
                .send_message(
                    SendMessageRequest {
                        conversation_id: conversation.id.clone(),
                        parent_id: None,
                        content: "Keep this user message when generation fails.".into(),
                        model: None,
                        skill_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None,
                        direct_delegations: Vec::new(),
                        preload_skills: Vec::new(),
                    },
                    sink,
                )
                .unwrap();

            if cancel {
                let _ = ctx.cancel_run(&started.run_id);
            }
            tokio::time::timeout(Duration::from_secs(10), done.notified())
                .await
                .expect("terminal phase");

            let terminal_count = events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| matches!(event, RunEvent::Phase(p) if p.terminal))
                .count();
            assert_eq!(terminal_count, 1);
            let view = ctx.store.get_tree_view(&conversation.id).unwrap();
            assert!(
                !view.nodes.contains_key(&started.assistant_message_id),
                "M4: failed/cancelled empty assistant must be deleted (cancel={cancel})"
            );
            assert_eq!(view.active_path.len(), 1);
            assert!(view.active_path[0].children_ids.is_empty());
            assert_eq!(view.active_path[0].active_child_id, None);
        }
    });
}

#[test]
fn mid_stream_cancel_preserves_received_chunks() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let (mut socket, request) = responses::accept(&listener).await;
            assert_eq!(request.body["model"], DEFAULT_MODEL_ID);
            assert!(request.has_bearer);
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            let created = serde_json::json!({
                "type": "response.created",
                "response": { "id": "resp_stream_1", "status": "in_progress", "output": [] }
            });
            let added = serde_json::json!({
                "type": "response.output_item.added",
                "output_index": 0,
                "item": { "id": "m", "type": "message", "status": "in_progress", "role": "assistant", "content": [] }
            });
            let part = serde_json::json!({
                "type": "response.content_part.added",
                "item_id": "m",
                "output_index": 0,
                "content_index": 0,
                "part": { "type": "output_text", "text": "" }
            });
            for ev in [created, added, part] {
                socket
                    .write_all(format!("data: {ev}\n\n").as_bytes())
                    .await
                    .unwrap();
            }
            for delta in ["partial-", "chunk-"] {
                let event = serde_json::json!({
                    "type": "response.output_text.delta",
                    "item_id": "m",
                    "output_index": 0,
                    "content_index": 0,
                    "delta": delta
                });
                socket
                    .write_all(format!("data: {event}\n\n").as_bytes())
                    .await
                    .unwrap();
            }
            let mut eof = [0; 1];
            let _ = socket.read(&mut eof).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let ctx = support::context(dir.path(), addr, "loopback-test");
        let conversation = ctx
            .create_conversation(None, Some(DEFAULT_MODEL_ID.into()), None)
            .unwrap();

        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<RunPhase>();
        let done_tx = Mutex::new(Some(done_tx));
        let ctx_for_cancel = ctx.clone();
        let delta_seen = Arc::new(Mutex::new(String::new()));
        let delta_seen_c = Arc::clone(&delta_seen);
        let sink: Arc<dyn EventSink> = Arc::new(move |event| match event {
            RunEvent::Delta(d) => {
                let mut buf = delta_seen_c.lock().unwrap();
                buf.push_str(&d.delta);
                if buf.contains("partial-chunk-") {
                    ctx_for_cancel.cancel_run(&d.run_id);
                }
            }
            RunEvent::Phase(p) if p.terminal => {
                if let Some(tx) = done_tx.lock().unwrap().take() {
                    let _ = tx.send(p.phase);
                }
            }
            _ => {}
        });

        let started = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conversation.id.clone(),
                    parent_id: None,
                    content: "Stream partial text then cancel.".into(),
                    model: Some(DEFAULT_MODEL_ID.into()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: Vec::new(),
                    preload_skills: Vec::new(),
                },
                sink,
            )
            .unwrap();

        let phase = tokio::time::timeout(Duration::from_secs(15), done_rx)
            .await
            .expect("cancel finishes")
            .unwrap();
        assert_eq!(phase, RunPhase::Cancelled);
        let view = ctx.store.get_tree_view(&conversation.id).unwrap();
        let assistant = view
            .nodes
            .get(&started.assistant_message_id)
            .expect("partial assistant message must be preserved on mid-stream cancel");
        assert_eq!(assistant.content, "partial-chunk-");
        tokio::time::timeout(Duration::from_secs(3), server_task)
            .await
            .expect("cancelled socket closes")
            .unwrap();
    });
}

#[test]
fn startup_crash_recovery_marks_in_progress_run_interrupted_and_preserves_partial_text() {
    let dir = tempfile::tempdir().unwrap();
    let peer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = peer.local_addr().unwrap();
    let (conv_id, run_id, assistant_msg_id) = {
        let ctx = support::open(dir.path(), address);
        let conv = ctx
            .create_conversation(Some("Crash Test".into()), None, None)
            .unwrap();
        let user_msg = ctx
            .store
            .add_message_branch(
                &conv.id,
                None,
                MessageRole::User,
                None,
                "Start a long task before crash".into(),
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        let asst_msg = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(user_msg.id),
                MessageRole::Assistant,
                Some(DEFAULT_MODEL_ID.into()),
                "already received text before crash".into(),
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        let rid = "run-crash-1".to_string();
        ctx.store
            .upsert_run_state(
                &rid,
                None,
                &conv.id,
                &asst_msg.id,
                DEFAULT_MODEL_ID,
                RunPhase::ExecutingTool,
            )
            .unwrap();
        ctx.store
            .append_run_trace(&kernel::RunTraceEvent {
                run_id: rid.clone(),
                parent_run_id: None,
                conversation_id: conv.id.clone(),
                seq: 1,
                ts: String::new(),
                phase: "compiling_prompt".into(),
                turn: 0,
                attempt: 0,
                step: 0,
                role: Some("assistant".into()),
                event: "run_start".into(),
                error_code: None,
                summary: format!("model={DEFAULT_MODEL_ID}"),
            })
            .unwrap();
        ctx.store
            .append_run_trace(&kernel::RunTraceEvent {
                run_id: rid.clone(),
                parent_run_id: None,
                conversation_id: conv.id.clone(),
                seq: 2,
                ts: String::new(),
                phase: "executing_tool".into(),
                turn: 1,
                attempt: 0,
                step: 1,
                role: Some("assistant".into()),
                event: "tool_start".into(),
                error_code: None,
                summary: "tool=bash".into(),
            })
            .unwrap();
        (conv.id, rid, asst_msg.id)
    };

    let ctx_reopened = support::open(dir.path(), address);
    let trace = ctx_reopened
        .store
        .list_run_trace(Some(&run_id), None, 100)
        .unwrap();
    let interrupted_events: Vec<_> = trace
        .iter()
        .filter(|e| e.run_id == run_id && e.event == "run_interrupted")
        .collect();
    assert_eq!(interrupted_events.len(), 1);
    assert_eq!(interrupted_events[0].phase, "interrupted");
    assert!(trace
        .iter()
        .any(|e| e.run_id == run_id && e.event == "tool_interrupted"));

    let view = ctx_reopened.store.get_tree_view(&conv_id).unwrap();
    let msg = view
        .nodes
        .get(&assistant_msg_id)
        .expect("partial assistant text must survive crash recovery");
    assert_eq!(msg.content, "already received text before crash");
    assert_eq!(ctx_reopened.store.count_in_progress_runs().unwrap(), 0);
    assert_eq!(view.interrupted_runs.len(), 1);
    assert_eq!(view.interrupted_runs[0].run_id, run_id);
    assert_eq!(view.interrupted_runs[0].message_id, assistant_msg_id);
    assert!(view.interrupted_runs[0].had_in_progress_tool);
    assert_eq!(
        view.interrupted_runs[0].last_tool_name.as_deref(),
        Some("bash")
    );
}

#[test]
fn http_200_json_error_body_fails_once_without_resending() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let posts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&posts);
        let gateway = tokio::spawn(async move {
            let body = serde_json::json!({
                "error": {
                    "message": "The model is overloaded",
                    "type": "server_error",
                    "code": "overloaded"
                }
            })
            .to_string();
            loop {
                let (socket, _) = responses::accept(&listener).await;
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                responses::reply(socket, "200 OK", "application/json", &body).await;
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let ctx = support::context(dir.path(), addr, "loopback-test");
        let conversation = ctx
            .create_conversation(None, Some(DEFAULT_MODEL_ID.into()), None)
            .unwrap();

        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            let is_term = matches!(&event, RunEvent::Phase(p) if p.terminal);
            captured.lock().unwrap().push(event);
            if is_term {
                done_c.notify_one();
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conversation.id.clone(),
                parent_id: None,
                content: "The gateway answers 200 with an error document.".into(),
                model: Some(DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            },
            sink,
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(15), done.notified())
            .await
            .expect("terminal");
        gateway.abort();

        let evs = events.lock().unwrap();
        let err_msg = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::Error(err) if err.terminal => Some(err.message.clone()),
                _ => None,
            })
            .expect("terminal RunEvent::Error");
        assert!(
            err_msg.contains("The model is overloaded"),
            "gateway reason reaches the user: {err_msg}"
        );
        let terminals = evs
            .iter()
            .filter(|event| matches!(event, RunEvent::Phase(p) if p.terminal))
            .count();
        let failed = evs
            .iter()
            .any(|event| matches!(event, RunEvent::Phase(p) if p.phase == RunPhase::Failed));
        assert_eq!((terminals, failed), (1, true));
        assert_eq!(
            posts.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the error body must not be re-sent"
        );
    });
}
