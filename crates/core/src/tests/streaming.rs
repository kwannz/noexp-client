use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use kernel::AppError;
use net::sync_gateway_models;
use kernel::{EventSink, RunEvent};
use net::resolve_models_url;
use super::{read_http_request, setup_runner_with_gateway};
use kernel::{
    GlobalConfig, RunPhase, MessageRole, RetryMessageRequest, SendMessageRequest, Store,
};

#[tokio::test]
async fn openai_sse_split_think_tags_usage_auto_title_and_reasoning_duration() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_request(&mut socket).await;
        assert!(req.contains("POST /v1/chat/completions"));
        assert!(req
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-test-gateway-key"));

        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        socket.write_all(headers.as_bytes()).await.expect("write headers");

        let frames = [
            "data: {\"choices\":[{\"delta\":{\"content\":\"<thi\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"nk>Checking facts\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"</thi\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"nk>Hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Prism!\"}}],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500,\"total_tokens\":1500}}\n\n",
            "data: [DONE]\n\n",
        ];
        for frame in frames {
            let chunk = format!("{:x}\r\n{}\r\n", frame.len(), frame);
            socket.write_all(chunk.as_bytes()).await.expect("write chunk");
            socket.flush().await.expect("flush");
        }
        socket.write_all(b"0\r\n\r\n").await.expect("write end");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
    // Create conversation with UI's default "New Chat" title to verify auto-title fix.
    let conv = store
        .create_conversation(
            Some("New Chat".to_string()),
            Some("gpt-4.1".to_string()),
            Some("code-review".to_string()),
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
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: true,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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
    assert_eq!(usage.prompt_tokens, 1000);
    assert_eq!(usage.completion_tokens, 500);
    assert_eq!(usage.total_tokens, 1500);
    assert!((usage.cost_usd - 0.006).abs() < 1e-6);
    assert!((outcome.balance_usd - 9.994).abs() < 1e-6);

    let persisted = store
        .get_message_node(&started.assistant_message_id)
        .expect("persisted node");
    assert_eq!(persisted.content, "Hello Prism!");
    assert_eq!(persisted.reasoning.as_deref(), Some("Checking facts"));
    assert!(persisted.reasoning_duration_ms.is_some());
    assert!(persisted.token_usage.is_some());

    let captured = events.lock().expect("lock").clone();
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::Done(d) if d.reasoning_duration_ms.is_some()
    )));

    server.await.expect("server join");
}

#[tokio::test]
async fn claude_sse_thinking_delta_and_text_delta() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_request(&mut socket).await;
        assert!(req.contains("POST /v1/messages"));
        assert!(req
            .to_ascii_lowercase()
            .contains("x-api-key: sk-test-gateway-key"));
        assert!(req
            .to_ascii_lowercase()
            .contains("anthropic-version: 2023-06-01"));

        let sse = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":500,\"output_tokens\":0}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Analyzing borrow lifetimes...\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Lifetimes ensure references stay valid.\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":200}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1/messages"), 2, 15.0);
    let conv = store
        .create_conversation(
            Some("Claude Test".to_string()),
            Some("claude-sonnet-4".to_string()),
            None,
        )
        .expect("create conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Explain Rust lifetimes".to_string(),
        model: Some("claude-sonnet-4".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: true,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("execute");

    assert_eq!(
        outcome.reasoning.as_deref(),
        Some("Analyzing borrow lifetimes...")
    );
    assert!(outcome.reasoning_duration_ms.is_some());
    assert_eq!(outcome.content, "Lifetimes ensure references stay valid.");
    let usage = outcome.usage.expect("usage");
    assert_eq!(usage.prompt_tokens, 500);
    assert_eq!(usage.completion_tokens, 200);
    assert!((usage.cost_usd - 0.0045).abs() < 1e-6);
    assert!((outcome.balance_usd - 14.9955).abs() < 1e-6);

    server.await.expect("server join");
}

#[tokio::test]
async fn cancellation_mid_stream_persists_partial_content_and_emits_cancelled() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let _ = read_http_request(&mut socket).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        socket.write_all(headers.as_bytes()).await.expect("headers");

        let frame1 = "data: {\"choices\":[{\"delta\":{\"content\":\"Partial answer \"}}]}\n\n";
        let chunk1 = format!("{:x}\r\n{}\r\n", frame1.len(), frame1);
        socket.write_all(chunk1.as_bytes()).await.expect("chunk1");
        socket.flush().await.expect("flush");

        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
    let conv = store
        .create_conversation(
            Some("Cancel Test".to_string()),
            Some("gpt-4.1".to_string()),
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
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("cancelled ok");

    assert!(outcome.cancelled);
    assert_eq!(outcome.content, "Partial answer ");
    let persisted = store
        .get_message_node(&started.assistant_message_id)
        .expect("persisted partial");
    assert_eq!(persisted.content, "Partial answer ");

    let captured = events.lock().expect("lock").clone();
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::Phase(p) if p.phase == RunPhase::Cancelled
    )));

    server.abort();
}

#[tokio::test]
async fn bounded_self_healing_retries_transient_500_with_non_terminal_flag_and_terminal_on_exhaustion()
{
    // Case 1: transient 503 succeeds on retry 1 (`terminal: false`)
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let attempts = Arc::new(AtomicUsize::new(0));
    let server_attempts = Arc::clone(&attempts);

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let _ = read_http_request(&mut socket).await;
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
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered response\"}}]}\n\n",
                    "data: [DONE]\n\n"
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

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
    let conv = store
        .create_conversation(
            Some("Retry Test".to_string()),
            Some("gpt-4.1".to_string()),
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
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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
            let (mut socket, _) = listener2.accept().await.expect("accept2");
            let _ = read_http_request(&mut socket).await;
            let body = "still failing";
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write 502");
        }
    });

    let (store2, runner2) =
        setup_runner_with_gateway(format!("http://{addr2}/v1"), 1, 10.0);
    let conv2 = store2
        .create_conversation(
            Some("Exhausted Retry".to_string()),
            Some("gpt-4.1".to_string()),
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
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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
async fn retry_message_with_model_creates_sibling_branch_and_streams() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let _ = read_http_request(&mut socket).await;
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"DeepSeek reasoning\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"DeepSeek sibling answer\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
    let conv = store
        .create_conversation(
            Some("Sibling Test".to_string()),
            Some("gpt-4.1".to_string()),
            None,
        )
        .expect("conv");
    let u1 = store
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Compare models".to_string(),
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
            Some("gpt-4.1".to_string()),
            "GPT answer".to_string(),
            None,
            vec![],
            None,
        )
        .expect("a1");

    let retry_req = RetryMessageRequest {
        conversation_id: conv.id.clone(),
        target_assistant_id: a1.id.clone(),
        model: "deepseek-r1".to_string(),
        enable_thinking: true,
        enable_browser: false,
        reasoning_effort: None,
    };
    let (started, prepared) = runner.prepare_retry_message(&retry_req).expect("prepare retry");
    assert!(started.user_message_id.is_none());
    assert_ne!(started.assistant_message_id, a1.id);

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let outcome = runner.execute_run(prepared, sink).await.expect("execute retry");
    assert_eq!(outcome.reasoning.as_deref(), Some("DeepSeek reasoning"));
    assert_eq!(outcome.content, "DeepSeek sibling answer");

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
async fn openai_stream_options_400_falls_back_cleanly() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        // Request 1 includes stream_options -> reject with HTTP 400
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let req1 = read_http_request(&mut s1).await;
        assert!(req1.contains("\"stream_options\""));
        let err_body = r#"{"error":{"message":"Unknown field: stream_options"}}"#;
        let resp1 = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        s1.write_all(resp1.as_bytes()).await.expect("write 400");

        // Request 2 omits stream_options -> succeed
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let req2 = read_http_request(&mut s2).await;
        assert!(!req2.contains("\"stream_options\""));
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Fallback succeeded.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp2 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        s2.write_all(resp2.as_bytes()).await.expect("write 200");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 0, 10.0);
    let conv = store
        .create_conversation(Some("Stream Options".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Test stream_options fallback".to_string(),
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("fallback ok");
    assert_eq!(outcome.content, "Fallback succeeded.");

    server.await.expect("server join");
}

#[tokio::test]
async fn openai_http_200_raw_json_error_returns_gateway_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let _ = read_http_request(&mut socket).await;
        let body = r#"{"error":{"message":"Quota exceeded for token"}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
    let conv = store
        .create_conversation(Some("Raw JSON Error".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Trigger proxy 200 error".to_string(),
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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
async fn sync_gateway_models_discovers_dynamic_gpt6_and_merges_known_specs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_request(&mut socket).await;
        assert!(req.contains("GET /v1/models"));
        assert!(!req.contains("/v1/v1/models"));
        assert!(req
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-noexp-test"));

        let body = r#"{"object":"list","data":[{"id":"gpt-6-luna"},{"id":"gpt-6.1-terra"},{"id":"claude-sonnet-4"},{"id":"gpt-6-luna"}]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let http_client = net::HttpModelClient::default();
    let client = http_client.client();
    let config = GlobalConfig {
        gateway_base_url: format!("http://{addr}/v1/"),
        api_key: "sk-noexp-test".to_string(),
        ..Default::default()
    };

    let models = sync_gateway_models(&client, &config)
        .await
        .expect("sync models");
    assert_eq!(models.len(), 3);
    assert_eq!(models[0].id, "gpt-6-luna");
    assert!(models[0].tags.iter().any(|t| t == "Fast"));
    assert!((models[0].input_price_per_1k - 0.00006).abs() < 1e-9);
    assert_eq!(models[1].id, "gpt-6.1-terra");
    assert!((models[1].input_price_per_1k - 0.0006).abs() < 1e-9);
    assert_eq!(models[2].id, "claude-sonnet-4");
    assert_eq!(models[2].name, "Claude Sonnet 4");

    // Verify resolve_models_url normalization across URL formats
    assert_eq!(
        resolve_models_url("https://ai.noexp.net"),
        "https://ai.noexp.net/v1/models"
    );
    assert_eq!(
        resolve_models_url("https://ai.noexp.net/v1/"),
        "https://ai.noexp.net/v1/models"
    );
    assert_eq!(
        resolve_models_url("https://ai.noexp.net/v1/chat/completions"),
        "https://ai.noexp.net/v1/models"
    );

    server.await.expect("server join");
}

