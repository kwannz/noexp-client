//! Card 1.5 / M4: exercise the real runner, SQLite message tree, and prompt compiler
//! in an isolated directory to verify empty assistant replies are removed on failure/cancel
//! while partial streamed output is preserved (B8/B10).
use std::sync::{Arc, Mutex};

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use core::{compile_prompt_with_segments, PromptCompileInput};
use kernel::{
    EventSink, GlobalConfig, MessageNode, MessageRole, RunEvent, RunPhase, SendMessageRequest,
    Store, DEFAULT_MODEL_ID,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
            let conversation = ctx.create_conversation(None, None, None).unwrap();
            let (started, prepared) = ctx
                .runner
                .prepare_send_message(&SendMessageRequest {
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
                })
                .unwrap();
            assert!(ctx
                .store
                .get_message_node(&started.assistant_message_id)
                .is_ok());
            if cancel {
                assert!(ctx.runner.cancel_run(&started.run_id));
            }
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&events);
            let sink: Arc<dyn EventSink> = Arc::new(move |event| {
                captured.lock().unwrap().push(event);
            });
            let result = ctx.runner.execute_run(prepared, sink).await;
            if cancel {
                assert!(result.unwrap().cancelled);
            } else {
                assert!(result.is_err(), "missing gateway credentials must fail");
            }
            let terminal_count = events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        RunEvent::Phase(p)
                            if matches!(
                                p.phase,
                                RunPhase::Completed
                                    | RunPhase::Cancelled
                                    | RunPhase::Failed
                            )
                    )
                })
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
fn mid_stream_cancel_preserves_received_chunks_while_compiler_filters_empty_assistant() {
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
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").await.unwrap();
            for delta in ["partial-", "chunk-"] {
                let event = serde_json::json!({"type":"response.output_text.delta","item_id":"m",
                    "output_index":0,"content_index":0,"delta":delta});
                socket.write_all(format!("data: {event}\n\n").as_bytes()).await.unwrap();
            }
            let mut eof = [0; 1];
            assert_eq!(socket.read(&mut eof).await.unwrap(), 0, "cancelling closes the live Responses stream");
        });
        let dir = tempfile::tempdir().unwrap();
        let ctx = support::context(dir.path(), addr, "loopback-test");
        let conversation = ctx.create_conversation(None, Some(DEFAULT_MODEL_ID.into()), None).unwrap();
        let (started, prepared) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conversation.id.clone(),
                parent_id: None,
                content: "Stream partial text then cancel.".into(),
                model: Some(DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .unwrap();

        let runner_for_cancel = ctx.runner.clone();
        let run_id_for_cancel = started.run_id.clone();
        let delta_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let delta_count_sink = Arc::clone(&delta_count);
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if matches!(event, RunEvent::Delta(_)) {
                let n = delta_count_sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                if n == 2 {
                    runner_for_cancel.cancel_run(&run_id_for_cancel);
                }
            }
        });

        let outcome = ctx.runner.execute_run(prepared, sink).await.unwrap();
        assert!(outcome.cancelled);
        let view = ctx.store.get_tree_view(&conversation.id).unwrap();
        let assistant = view
            .nodes
            .get(&started.assistant_message_id)
            .expect("partial assistant message must be preserved on mid-stream cancel");
        assert_eq!(assistant.content, "partial-chunk-");
        tokio::time::timeout(std::time::Duration::from_secs(3), server_task).await.expect("cancelled socket closes").unwrap();

        // Also verify prompt compiler filters out any empty assistant messages in history (M4)
        let history = vec![
            MessageNode {
                id: "u1".into(),
                conversation_id: conversation.id.clone(),
                parent_id: None,
                children_ids: vec!["a1".into()],
                active_child_id: Some("a1".into()),
                role: MessageRole::User,
                model: None,
                bot_id: None,
                content: "first prompt".into(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 4,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-01-01T00:00:00Z".into(),
            },
            MessageNode {
                id: "a1".into(),
                conversation_id: conversation.id.clone(),
                parent_id: Some("u1".into()),
                children_ids: vec!["u2".into()],
                active_child_id: Some("u2".into()),
                role: MessageRole::Assistant,
                model: Some(DEFAULT_MODEL_ID.into()),
                bot_id: None,
                content: "   ".into(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 1,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-01-01T00:00:01Z".into(),
            },
            MessageNode {
                id: "u2".into(),
                conversation_id: conversation.id.clone(),
                parent_id: Some("a1".into()),
                children_ids: Vec::new(),
                active_child_id: None,
                role: MessageRole::User,
                model: None,
                bot_id: None,
                content: "second prompt".into(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 4,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-01-01T00:00:02Z".into(),
            },
        ];
        let config = GlobalConfig::default();
        let compiled = compile_prompt_with_segments(&PromptCompileInput {
            config: &config,
            preset: None,
            rolling_summary: None,
            active_path: &history,
            segments: &[],
            rag_docs: &[],
            stored_outputs_count: 0,
            context_window: 128_000,
            calibration_factor: 1.0,
            window_is_estimated: false,
            enable_thinking: false,
            enable_browser: false,
            mode: config.default_permission_mode,
            runtime_info: "",
            project_context: None,
            active_plan: None,
        });
        assert!(
            !compiled
                .messages
                .iter()
                .any(|m| m.role == "assistant" && m.content.trim().is_empty()),
            "M4: prompt compiler must filter empty assistant messages from history"
        );
        assert_eq!(compiled.messages.len(), 2);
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
        let (started, _prepared) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Start a long task before crash".into(),
                model: None,
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .unwrap();
        // Simulate partial streamed output flushed before SIGKILL and an in-progress run_trace
        ctx.store
            .update_message_content_and_usage(
                &started.assistant_message_id,
                "already received text before crash",
                None,
                None,
            )
            .unwrap();
        ctx.store
            .append_run_trace(&kernel::RunTraceEvent {
                run_id: started.run_id.clone(),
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
                run_id: started.run_id.clone(),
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
                summary: "tool=workspace_terminal_exec".into(),
            })
            .unwrap();
        (conv.id, started.run_id, started.assistant_message_id)
    };

    // Reopen AppContext on the same SQLite database (simulating restart after crash).
    let ctx_reopened = support::open(dir.path(), address);

    let trace = ctx_reopened
        .store
        .list_run_trace(Some(&run_id), None, 100)
        .unwrap();
    let interrupted_events: Vec<_> = trace
        .iter()
        .filter(|e| e.run_id == run_id && e.event == "run_interrupted")
        .collect();
    assert_eq!(
        interrupted_events.len(),
        1,
        "R5: startup recovery must record exactly one run_interrupted event"
    );
    assert_eq!(interrupted_events[0].phase, "interrupted");
    assert!(
        trace
            .iter()
            .any(|e| e.run_id == run_id && e.event == "tool_interrupted"),
        "R5: in-progress tool call must be marked tool_interrupted with unknown outcome"
    );

    let view = ctx_reopened.store.get_tree_view(&conv_id).unwrap();
    let msg = view
        .nodes
        .get(&assistant_msg_id)
        .expect("partial assistant text must survive crash recovery");
    assert_eq!(msg.content, "already received text before crash");
    assert_eq!(
        ctx_reopened.store.count_in_progress_runs().unwrap(),
        0,
        "R5: in_progress_run_count must be 0 after startup recovery"
    );
    assert_eq!(view.interrupted_runs.len(), 1);
    assert_eq!(view.interrupted_runs[0].run_id, run_id);
    assert_eq!(view.interrupted_runs[0].message_id, assistant_msg_id);
    assert!(view.interrupted_runs[0].had_in_progress_tool);
    assert_eq!(
        view.interrupted_runs[0].last_tool_name.as_deref(),
        Some("workspace_terminal_exec")
    );
}

/// B7-01: an HTTP 200 reply whose JSON body is a gateway error (here a coded overload) ends the
/// run as one failure carrying that error, after exactly one request: no blind re-sends.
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
            let body = serde_json::json!({"error":{"message":"The model is overloaded",
                "type":"server_error","code":"overloaded"}}).to_string();
            loop {
                let (socket, _) = responses::accept(&listener).await;
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                responses::reply(socket, "200 OK", "application/json", &body).await;
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let ctx = support::context(dir.path(), addr, "loopback-test");
        let conversation = ctx.create_conversation(None, Some(DEFAULT_MODEL_ID.into()), None).unwrap();
        let (_started, prepared) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conversation.id.clone(),
                parent_id: None,
                content: "The gateway answers 200 with an error document.".into(),
                model: Some(DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |event| captured.lock().unwrap().push(event));
        let error = ctx.runner.execute_run(prepared, sink).await.expect_err("an error body is a failure");
        gateway.abort();
        assert!(error.detail().contains("The model is overloaded"), "gateway reason reaches the user: {error:?}");
        let terminals = events.lock().unwrap().iter().filter(|event| matches!(event,
            RunEvent::Phase(p) if matches!(p.phase, RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed))).count();
        let failed = events.lock().unwrap().iter().any(|event| matches!(event,
            RunEvent::Phase(p) if matches!(p.phase, RunPhase::Failed)));
        assert_eq!((terminals, failed), (1, true));
        assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 1, "the error body must not be re-sent");
    });
}
