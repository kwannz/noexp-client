//! Card 1.5 / M4: exercise the real runner, SQLite message tree, and prompt compiler
//! in an isolated directory to verify empty assistant replies are removed on failure/cancel
//! while partial streamed output is preserved (B8/B10).
use std::sync::{Arc, Mutex};

use app::AppContext;
use core::compile_prompt;
use drivers::{EgoLiteDriver, SystemSshExecutor};
use kernel::{
    EventSink, GlobalConfig, HarnessEvent, HarnessPhase, MessageNode, MessageRole,
    SendMessageRequest, Store,
};
use net::HttpModelClient;
use store::{MemorySecretStore, SqliteStore};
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
            let sqlite = SqliteStore::open_with_secret_backend(
                dir.path().join("lifecycle.db"),
                Arc::new(MemorySecretStore::default()),
            )
            .unwrap();
            let store: Arc<dyn Store> = Arc::new(sqlite);
            let ctx = AppContext::with_ports_and_dirs(
                store,
                Arc::new(HttpModelClient::default()),
                Arc::new(EgoLiteDriver::default()),
                Arc::new(SystemSshExecutor::default()),
                dir.path().join("palaces"),
                dir.path(),
            )
            .unwrap();
            let conversation = ctx.create_conversation(None, None, None).unwrap();
            let (started, prepared) = ctx
                .runner
                .prepare_send_message(&SendMessageRequest {
                    conversation_id: conversation.id.clone(),
                    parent_id: None,
                    content: "Keep this user message when generation fails.".into(),
                    model: None,
                    preset_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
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
                        HarnessEvent::Phase(p)
                            if matches!(
                                p.phase,
                                HarnessPhase::Completed
                                    | HarnessPhase::Cancelled
                                    | HarnessPhase::Failed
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
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 4096];
            let _ = socket.read(&mut req_buf).await;
            let header = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Cache-Control: no-cache\r\n",
                "Connection: close\r\n\r\n"
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            for chunk in ["partial-", "chunk-"] {
                let frame = format!(
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{chunk}\"}}}}]}}\n\n"
                );
                socket.write_all(frame.as_bytes()).await.unwrap();
                socket.flush().await.unwrap();
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let sqlite = SqliteStore::open_with_secret_backend(
            dir.path().join("partial.db"),
            Arc::new(MemorySecretStore::default()),
        )
        .unwrap();
        let store: Arc<dyn Store> = Arc::new(sqlite);
        let ctx = AppContext::with_ports_and_dirs(
            store,
            Arc::new(HttpModelClient::default()),
            Arc::new(EgoLiteDriver::default()),
            Arc::new(SystemSshExecutor::default()),
            dir.path().join("palaces"),
            dir.path(),
        )
        .unwrap();
        let mut cfg = ctx.store.get_config().unwrap();
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.api_key = "test-key".to_string();
        ctx.store.save_config(&cfg).unwrap();

        let conversation = ctx.create_conversation(None, Some("gpt-4.1".into()), None).unwrap();
        let (started, prepared) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conversation.id.clone(),
                parent_id: None,
                content: "Stream partial text then cancel.".into(),
                model: Some("gpt-4.1".into()),
                preset_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
            })
            .unwrap();

        let runner_for_cancel = ctx.runner.clone();
        let run_id_for_cancel = started.run_id.clone();
        let delta_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let delta_count_sink = Arc::clone(&delta_count);
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if matches!(event, HarnessEvent::Delta(_)) {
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
        server_task.abort();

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
                model: Some("gpt-4.1".into()),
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
        let compiled = compile_prompt(
            &GlobalConfig::default(),
            None,
            None,
            &history,
            128_000,
            false,
            false,
        );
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
