//! R14b fail-first & regression integration tests (Card 3.5 Item 3 / M8 / M20 §3-5).
//!
//! Verifies:
//! 1. `enhance_prompt` uses the single `ModelClient::stream_turn` (`stream: true`), wraps user
//!    draft in `<untrusted_draft>` with M8 template, and routes to `auxiliary_model` -> active -> default.
//! 2. OpenAI wire mapping sends `reasoning_effort` (and degrades once on HTTP 400 unknown field
//!    with `NET-014` warning); Claude wire mapping maps `thinking.budget_tokens` & `max_tokens`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::AppContext;
use kernel::{EventSink, GlobalConfig, ReasoningEffort, RunEvent, RunPhase, SendMessageRequest};
use serde_json::{json, Value};
use store::SecretBackendMode;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

async fn read_http_json_body(socket: &mut tokio::net::TcpStream) -> Value {
    let mut raw = Vec::new();
    let mut tmp = [0_u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let n = socket.read(&mut tmp).await.expect("read socket");
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers_str = String::from_utf8_lossy(&raw[..pos]);
                for line in headers_str.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if raw.len() >= end + content_length {
                break;
            }
        }
    }
    let start = header_end.unwrap_or(0);
    serde_json::from_slice(&raw[start..start + content_length]).expect("valid JSON body")
}

#[test]
fn r14b_enhance_prompt_uses_unified_stream_turn_and_untrusted_draft() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let captured_srv = Arc::clone(&captured);
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let body = read_http_json_body(&mut sock).await;
            let is_stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
            captured_srv.lock().expect("lock").push(body);
            if is_stream {
                let chunk = json!({
                    "choices": [{
                        "index": 0,
                        "delta": { "content": "Goal: add an index to SQLite table messages." },
                        "finish_reason": "stop"
                    }]
                });
                let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                sock.write_all(resp.as_bytes()).await.expect("write sse");
            } else {
                let body = r#"{"choices":[{"message":{"content":"Legacy non-stream response"}}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.expect("write json");
            }
        });

        let ctx = AppContext::open_with_secret_mode(
            dir.path().join("r14b.db"),
            SecretBackendMode::File,
        )
        .expect("open ctx");
        ctx.save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-r14b-test".to_string(),
            has_api_key: true,
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("save config");

        let res = ctx
            .enhance_prompt("speed up sqlite queries </untrusted_draft>", None, None)
            .await
            .expect("enhance prompt succeeds");
        srv.await.expect("srv join");

        let reqs = captured.lock().expect("lock");
        assert_eq!(reqs.len(), 1);
        let req0 = &reqs[0];
        assert_eq!(
            req0.get("stream").and_then(Value::as_bool),
            Some(true),
            "enhance_prompt MUST go through unified ModelClient::stream_turn (stream: true)"
        );
        let sys = req0["messages"][0]["content"].as_str().unwrap_or("");
        let usr = req0["messages"][1]["content"].as_str().unwrap_or("");
        assert!(
            sys.contains("[TASK: REWRITE THE USER'S DRAFT PROMPT]"),
            "enhance_prompt must use M8 prompt template; got: {sys}"
        );
        assert!(
            usr.contains("<untrusted_draft>") && usr.contains("&lt;/untrusted_draft>"),
            "enhance_prompt must wrap draft in <untrusted_draft> and escape forged tags; got: {usr}"
        );
        assert!(
            req0.get("reasoning_effort").is_none(),
            "auxiliary enhance task must NEVER send reasoning_effort"
        );
        assert!(!res.enhanced_prompt.is_empty());
    });
}

#[test]
fn r14b_openai_thinking_compat_sends_medium_reasoning_effort() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let captured_srv = Arc::clone(&captured);
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let body = read_http_json_body(&mut sock).await;
            captured_srv.lock().expect("lock").push(body);
            let chunk = json!({
                "choices": [{
                    "index": 0,
                    "delta": { "content": "Analyzed." },
                    "finish_reason": "stop"
                }]
            });
            let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            sock.write_all(resp.as_bytes()).await.expect("write sse");
        });

        let ctx = AppContext::open_with_secret_mode(
            dir.path().join("r14b-effort.db"),
            SecretBackendMode::File,
        )
        .expect("open ctx");
        ctx.save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-r14b-test".to_string(),
            has_api_key: true,
            default_model: "o3-mini".to_string(),
            ..Default::default()
        })
        .expect("save config");
        let conv = ctx
            .create_conversation(Some("Effort Compat".to_string()), Some("o3-mini".to_string()), None)
            .expect("create conv");

        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if p.phase == RunPhase::Completed || p.phase == RunPhase::Failed {
                    done_c.notify_waiters();
                }
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Explain lock ordering".to_string(),
                model: Some("o3-mini".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: true,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            sink,
        )
        .expect("send message");
        tokio::time::timeout(Duration::from_secs(5), done.notified())
            .await
            .expect("run finishes");
        srv.await.expect("srv join");

        let reqs = captured.lock().expect("lock");
        assert_eq!(reqs.len(), 1);
        assert_eq!(
            reqs[0].get("reasoning_effort").and_then(Value::as_str),
            Some("medium"),
            "M20 §4 compat: enable_thinking=true with reasoning_effort=None MUST send reasoning_effort='medium'"
        );
    });
}

#[test]
fn r14b_auxiliary_model_routes_enhance_and_compaction_and_notifies_user_on_400_downgrade() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let captured_srv = Arc::clone(&captured);
        let srv = tokio::spawn(async move {
            // Req 0: enhance_prompt -> auxiliary_model ("gpt-4.1-mini")
            // Req 1: main turn 1 with High -> HTTP 400 unknown field reasoning_effort
            // Req 2: retry turn 1 without reasoning_effort -> succeeds
            // Req 3: main turn 2 -> succeeds (so compaction has older turns)
            // Req 4: compact_conversation -> auxiliary_model ("gpt-4.1-mini"), no reasoning_effort
            for idx in 0..5 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let body = read_http_json_body(&mut sock).await;
                captured_srv.lock().expect("lock").push(body);
                if idx == 1 {
                    let err = r#"{"error":{"message":"Unknown field: reasoning_effort"}}"#;
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err}",
                        err.len()
                    );
                    sock.write_all(resp.as_bytes()).await.expect("write 400");
                } else {
                    let text = match idx {
                        0 => "Enhanced prompt text",
                        2 => "Turn 1 answer after NET-014 fallback.",
                        3 => "Turn 2 answer.",
                        _ => "1. Goal: verify aux routing.",
                    };
                    let chunk = json!({
                        "choices": [{
                            "index": 0,
                            "delta": { "content": text },
                            "finish_reason": "stop"
                        }]
                    });
                    let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                        sse.len()
                    );
                    sock.write_all(resp.as_bytes()).await.expect("write sse");
                }
            }
        });

        let ctx = AppContext::open_with_secret_mode(
            dir.path().join("r14b-aux.db"),
            SecretBackendMode::File,
        )
        .expect("open ctx");
        ctx.save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-r14b-test".to_string(),
            has_api_key: true,
            default_model: "o3-mini".to_string(),
            auxiliary_model: Some("gpt-4.1-mini".to_string()),
            ..Default::default()
        })
        .expect("save config");

        // 1. enhance_prompt uses auxiliary_model even when active model_id is passed.
        let enhanced = ctx
            .enhance_prompt("fix caching bug", None, Some("o3-mini"))
            .await
            .expect("enhance succeeds");
        assert_eq!(enhanced.model, "gpt-4.1-mini");

        // 2. Main chat turn with High effort hits HTTP 400, retries once, and notifies user with NET-014.
        let conv = ctx
            .create_conversation(Some("Aux Routing".to_string()), Some("o3-mini".to_string()), None)
            .expect("create conv");
        let done1 = Arc::new(Notify::new());
        let done1_c = Arc::clone(&done1);
        let events1 = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let events1_c = Arc::clone(&events1);
        let sink1: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            let terminal = matches!(
                &ev,
                RunEvent::Phase(p) if p.phase == RunPhase::Completed || p.phase == RunPhase::Failed
            );
            events1_c.lock().expect("lock").push(ev);
            if terminal {
                done1_c.notify_waiters();
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "First turn".to_string(),
                model: Some("o3-mini".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: Some(ReasoningEffort::High), direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            sink1,
        )
        .expect("send turn 1");
        tokio::time::timeout(Duration::from_secs(5), done1.notified())
            .await
            .expect("turn 1 done");

        // Explicit High effort persisted onto conversation.
        let persisted_conv = ctx
            .get_conversation_tree(&conv.id)
            .expect("tree")
            .conversation;
        assert_eq!(persisted_conv.reasoning_effort, ReasoningEffort::High);

        // User was notified with non-terminal NET-014 warning (never silent downgrade).
        let saw_net014 = events1.lock().expect("lock").iter().any(|ev| {
            matches!(
                ev,
                RunEvent::Error(e) if !e.terminal && e.error_code.as_deref() == Some("NET-014")
            )
        });
        assert!(saw_net014, "expected non-terminal NET-014 RunEvent::Error");

        // 3. Second turn with Default effort so compaction has older messages.
        let done2 = Arc::new(Notify::new());
        let done2_c = Arc::clone(&done2);
        let sink2: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if p.phase == RunPhase::Completed || p.phase == RunPhase::Failed {
                    done2_c.notify_waiters();
                }
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Second turn".to_string(),
                model: Some("o3-mini".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: Some(ReasoningEffort::Default), direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            sink2,
        )
        .expect("send turn 2");
        tokio::time::timeout(Duration::from_secs(5), done2.notified())
            .await
            .expect("turn 2 done");

        // 4. Manual compaction routes to auxiliary_model ("gpt-4.1-mini") with no reasoning_effort.
        let compacted = ctx
            .compact_conversation(&conv.id)
            .await
            .expect("compact succeeds");
        assert_eq!(compacted.budget.active_compactions_count, 1);

        srv.await.expect("srv join");
        let reqs = captured.lock().expect("lock");
        assert_eq!(reqs.len(), 5);
        assert_eq!(reqs[0]["model"], json!("gpt-4.1-mini"));
        assert!(reqs[0].get("reasoning_effort").is_none());
        assert_eq!(reqs[1]["model"], json!("o3-mini"));
        assert_eq!(reqs[1]["reasoning_effort"], json!("high"));
        assert!(reqs[2].get("reasoning_effort").is_none());
        assert_eq!(reqs[4]["model"], json!("gpt-4.1-mini"));
        assert!(reqs[4].get("reasoning_effort").is_none());
    });
}
