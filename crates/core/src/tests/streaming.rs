use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use super::{accept_generation, setup_runner_with_gateway};
use kernel::AppError;
use kernel::{EventSink, RunEvent};
use kernel::{MessageRole, RetryMessageRequest, RunPhase, SendMessageRequest, Store};

#[tokio::test]
async fn responses_stream_preserves_usage_auto_title_reasoning_and_duration() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, req) = accept_generation(&listener).await;
        assert_eq!(
            req.authorization.as_deref(),
            Some("Bearer sk-test-gateway-key")
        );

        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        socket
            .write_all(headers.as_bytes())
            .await
            .expect("write headers");

        let frames = [
            r#"{"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":0,"delta":"Checking facts"}"#,
            r#"{"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"Hello "}"#,
            r#"{"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"Prism!"}"#,
            r#"{"type":"response.completed","response":{"id":"resp_1","status":"completed","output":[],"usage":{"input_tokens":1000,"output_tokens":500,"total_tokens":1500}}}"#,
        ].map(|event| format!("data: {event}\n\n"));
        for frame in frames {
            let chunk = format!("{:x}\r\n{}\r\n", frame.len(), frame);
            socket
                .write_all(chunk.as_bytes())
                .await
                .expect("write chunk");
            socket.flush().await.expect("flush");
        }
        socket.write_all(b"0\r\n\r\n").await.expect("write end");
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 2);
    // Create conversation with UI's default "New Chat" title to verify auto-title fix.
    let conv = store
        .create_conversation(
            Some("New Chat".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            Some("skill-review".to_string()),
        )
        .expect("create conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        sink_events.lock().expect("lock events").push(ev);
    });

    let req = SendMessageRequest {
        conversation_id: conv.id.clone(),
        parent_id: None,
        content: "Say hello to Prism workspace".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: true,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    assert!(started.user_message_id.is_some());

    let updated_conv = store.get_conversation(&conv.id).expect("updated conv");
    assert_eq!(updated_conv.title, "Say hello to Prism workspace");

    let outcome = runner.execute_run(prepared, sink).await.expect("execute");
    assert!(!outcome.cancelled);
    assert_eq!(outcome.reasoning.as_deref(), Some("Checking facts"));
    assert_eq!(outcome.content, "Hello Prism!");
    assert!(outcome.reasoning_duration_ms.is_some());

    let usage = outcome.usage.expect("usage recorded");
    assert_eq!(usage.prompt_tokens, Some(1000));
    assert_eq!(usage.completion_tokens, Some(500));
    assert_eq!(usage.total_tokens, Some(1500));
    assert!(usage.cost_usd.is_none());

    let persisted = store
        .get_message_node(&started.assistant_message_id)
        .expect("persisted node");
    assert_eq!(persisted.content, "Hello Prism!");
    assert_eq!(persisted.reasoning.as_deref(), Some("Checking facts"));
    assert!(persisted.reasoning_duration_ms.is_some());
    assert!(persisted.token_usage.is_some());

    let captured = events.lock().expect("lock").clone();
    let done = captured
        .iter()
        .find(|e| matches!(e, RunEvent::Done(d) if d.reasoning_duration_ms.is_some()))
        .expect("run:done with reasoning duration");
    // ACCT-BAL-01: `run:done` carries no balance; the client has no stored one to send.
    let done_json = serde_json::to_value(done).expect("done json");
    assert!(
        done_json["payload"].get("balanceUsd").is_none(),
        "{done_json}"
    );

    server.await.expect("server join");
}

#[tokio::test]
async fn cancellation_mid_stream_persists_partial_content_and_emits_cancelled() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = accept_generation(&listener).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        socket.write_all(headers.as_bytes()).await.expect("headers");

        let frame1 = "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"content_index\":0,\"delta\":\"Partial answer \"}\n\n";
        let chunk1 = format!("{:x}\r\n{}\r\n", frame1.len(), frame1);
        socket.write_all(chunk1.as_bytes()).await.expect("chunk1");
        socket.flush().await.expect("flush");

        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 2);
    let conv = store
        .create_conversation(
            Some("Cancel Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let runner_for_cancel = runner.clone();
    let events_for_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::Delta(ref d) = ev {
            let _ = runner_for_cancel.cancel_run(&d.run_id);
        }
        events_for_sink.lock().expect("lock").push(ev);
    });

    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Stream slowly".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner
        .execute_run(prepared, sink)
        .await
        .expect("cancelled ok");

    assert!(outcome.cancelled);
    assert_eq!(outcome.content, "Partial answer ");
    let persisted = store
        .get_message_node(&started.assistant_message_id)
        .expect("persisted partial");
    assert_eq!(persisted.content, "Partial answer ");

    let captured = events.lock().expect("lock").clone();
    assert!(matches!(captured.last(), Some(RunEvent::Phase(p)) if p.phase == RunPhase::Cancelled));
    assert!(!captured
        .iter()
        .any(|event| matches!(event, RunEvent::Error(_))));

    server.abort();
}

#[tokio::test]
async fn bounded_self_healing_retries_transient_500_with_non_terminal_flag_and_terminal_on_exhaustion(
) {
    // Case 1: transient 503 succeeds on retry 1 (`terminal: false`)
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let attempts = Arc::new(AtomicUsize::new(0));
    let server_attempts = Arc::clone(&attempts);

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = accept_generation(&listener).await;
            let n = server_attempts.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                let body = "upstream overloaded";
                let resp = format!(
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                socket.write_all(resp.as_bytes()).await.expect("write 503");
            } else {
                let sse = concat!(
                    "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"content_index\":0,\"delta\":\"Recovered response\"}\n\n",
                    "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_test\",\"status\":\"completed\",\"output\":[]}}\n\n"
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                socket.write_all(resp.as_bytes()).await.expect("write 200");
            }
        }
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 2);
    let conv = store
        .create_conversation(
            Some("Retry Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        events_sink.lock().expect("lock").push(ev);
    });

    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Test transient retry".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("recovered");

    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(outcome.content, "Recovered response");

    let captured = events.lock().expect("lock").clone();
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::Error(err) if err.retry_attempt == Some(1) && !err.terminal
    )));
    server.await.expect("server join");

    // Case 2: exhausted retries emit `terminal: true`
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
    let addr2 = listener2.local_addr().expect("addr2");
    let server2 = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = accept_generation(&listener2).await;
            let body = "still failing";
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write 502");
        }
    });

    let (_temp, store2, runner2) = setup_runner_with_gateway(addr2, 1);
    let conv2 = store2
        .create_conversation(
            Some("Exhausted Retry".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv2");

    let events2: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events2_sink = Arc::clone(&events2);
    let sink2: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        events2_sink.lock().expect("lock").push(ev);
    });

    let req2 = SendMessageRequest {
        conversation_id: conv2.id,
        parent_id: None,
        content: "Fail permanently".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (_started2, prepared2) = runner2.prepare_send_message(&req2).expect("prepare2");
    let err = runner2
        .execute_run(prepared2, sink2)
        .await
        .expect_err("should fail after retries exhausted");
    assert!(matches!(err, AppError::Gateway(_)));

    let captured2 = events2.lock().expect("lock").clone();
    assert!(captured2.iter().any(|e| matches!(
        e,
        RunEvent::Error(err) if err.retry_attempt == Some(1) && !err.terminal
    )));
    assert!(captured2.iter().any(|e| matches!(
        e,
        RunEvent::Error(err) if err.retry_attempt == Some(1) && err.terminal
    )));
    server2.await.expect("server2 join");
}

#[tokio::test]
async fn retry_sends_the_selected_terra_effort_and_adds_a_sibling_answer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, request) = accept_generation(&listener).await;
        let wire = request.body;
        assert_eq!(wire["model"], kernel::DEFAULT_MODEL_ID);
        assert_eq!(wire["reasoning"]["effort"], "xhigh");
        let sse = concat!(
            "data: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"summary_index\":0,\"delta\":\"Second approach\"}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"content_index\":0,\"delta\":\"Revised answer\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_test\",\"status\":\"completed\",\"output\":[]}}\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 1);
    let conv = store
        .create_conversation(
            Some("Sibling Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv");
    let u1 = store
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Explain the result".to_string(),
            None,
            vec![],
            None,
        )
        .expect("u1");
    let a1 = store
        .add_message_branch(
            &conv.id,
            Some(u1.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Original answer".to_string(),
            None,
            vec![],
            None,
        )
        .expect("a1");

    let retry_req = RetryMessageRequest {
        conversation_id: conv.id.clone(),
        target_assistant_id: a1.id.clone(),
        model: kernel::DEFAULT_MODEL_ID.into(),
        enable_thinking: true,
        enable_browser: false,
        reasoning_effort: Some(kernel::ReasoningEffort::XHigh),
    };
    let (started, prepared) = runner
        .prepare_retry_message(&retry_req)
        .expect("prepare retry");
    assert!(started.user_message_id.is_none());
    assert_ne!(started.assistant_message_id, a1.id);

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let outcome = runner
        .execute_run(prepared, sink)
        .await
        .expect("execute retry");
    assert_eq!(outcome.reasoning.as_deref(), Some("Second approach"));
    assert_eq!(outcome.content, "Revised answer");

    let view = store.get_tree_view(&conv.id).expect("tree view");
    let parent = view.nodes.get(&u1.id).expect("parent");
    assert_eq!(parent.children_ids.len(), 2);
    assert_eq!(
        parent.active_child_id.as_deref(),
        Some(started.assistant_message_id.as_str())
    );

    server.await.expect("server join");
}

#[tokio::test]
async fn openai_http_200_raw_json_error_returns_gateway_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = accept_generation(&listener).await;
        let body = r#"{"error":{"message":"Quota exceeded for token"}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 1);
    let conv = store
        .create_conversation(
            Some("Raw JSON Error".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Trigger proxy 200 error".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let err = runner
        .execute_run(prepared, sink)
        .await
        .expect_err("raw json error must fail");
    assert!(matches!(err, AppError::Gateway(ref msg) if msg.contains("Quota exceeded")));

    server.await.expect("server join");
}

#[tokio::test]
async fn a_fork_after_output_persistence_keeps_the_settled_message_before_its_terminal_event() {
    use crate::run::events::{emit_phase, TerminalTrackingSink};
    use kernel::{RunDeltaPayload, TokenUsage};
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("isolated gateway");
    let (_temp, store, engine) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0);
    let measured = TokenUsage {
        prompt_tokens: Some(9),
        completion_tokens: Some(3),
        total_tokens: Some(12),
        cost_usd: None,
        cached_tokens: Some(4),
        reasoning_tokens: Some(1),
    };
    for usage in [None, Some(&measured)] {
        let conv = store
            .create_conversation(Some("Completed snapshot".into()), None, None)
            .expect("parent");
        let req = SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Prepare a plan".into(),
            model: None,
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: vec![],
            preload_skills: vec![],
        };
        let (_, prepared) = engine
            .prepare_send_message(&req)
            .expect("prepare real assistant node");
        let tracked = Arc::new(TerminalTrackingSink::with_persistence(
            Arc::new(|_: RunEvent| {}),
            &prepared,
            store.clone(),
        ));
        let _registered =
            engine
                .injections
                .register_active_run(&conv.id, &prepared.run_id, tracked.clone());
        emit_phase(tracked.as_ref(), &prepared, RunPhase::CompilingPrompt, None);
        emit_phase(tracked.as_ref(), &prepared, RunPhase::Streaming, None);
        tracked.emit(RunEvent::Delta(RunDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: conv.id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: "Streamed prefix".into(),
            seq: None,
        }));
        // Finalization can append a submitted plan or handoff instructions after the last delta.
        engine
            .persist_settled_output(
                &prepared,
                "Streamed prefix\nApproved plan",
                Some("Reasoning"),
                usage,
                Some(21),
                tracked.as_ref(),
            )
            .expect("real finalization write");
        let original = store
            .get_message_node(&prepared.assistant_message_id)
            .expect("persisted parent");
        let child = engine
            .fork_conversation(&conv.id, Some(&prepared.assistant_message_id))
            .expect("fork before phase transition");
        let copy = store
            .get_message_node(
                child
                    .context_end_message_id
                    .as_ref()
                    .expect("fork endpoint"),
            )
            .expect("forked node");
        assert_eq!(copy.content, original.content);
        assert_eq!(copy.reasoning, original.reasoning);
        assert_eq!(copy.reasoning_duration_ms, Some(21));
        assert_eq!(copy.token_usage.as_ref(), usage);
    }
}
