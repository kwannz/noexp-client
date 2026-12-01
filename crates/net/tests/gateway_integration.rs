use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};

use kernel::{GlobalConfig, ModelClient, ModelStreamRequest, ReasoningEffort};
use net::{
    find_model, normalize_claude_messages, resolve_claude_messages_url, resolve_models_url,
    resolve_openai_chat_url, should_use_native_claude_api, synthesize_model_spec, HttpModelClient,
    ThinkStreamParser,
};

struct RawHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

async fn read_http_request(stream: &mut TcpStream) -> Option<RawHttpRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    while buf.len() < header_end + content_length {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..buf.len().min(header_end + content_length)])
        .to_string();

    Some(RawHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn spawn_mock_http_server<F, Fut>(handler: F) -> (u16, oneshot::Sender<()>)
where
    F: Fn(RawHttpRequest, TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let port = listener.local_addr().expect("local addr").port();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let h = Arc::clone(&handler);
                    tokio::spawn(async move {
                        if let Some(req) = read_http_request(&mut stream).await {
                            h(req, stream).await;
                        }
                    });
                }
            }
        }
    });

    (port, shutdown_tx)
}

async fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

fn test_config(base_url: String, api_key: &str) -> GlobalConfig {
    GlobalConfig {
        gateway_base_url: base_url,
        api_key: api_key.to_string(),
        global_user_rules: String::new(),
        balance_usd: 0.0,
        default_model: "gpt-6-luna".to_string(),
        max_self_heal_retries: 0,
        ..GlobalConfig::default()
    }
}

#[test]
fn url_resolution_and_native_claude_detection() {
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
    assert_eq!(
        resolve_models_url("https://api.anthropic.com/v1/messages"),
        "https://api.anthropic.com/v1/models"
    );
    assert_eq!(
        resolve_openai_chat_url("https://ai.noexp.net/v1"),
        "https://ai.noexp.net/v1/chat/completions"
    );
    assert_eq!(
        resolve_openai_chat_url("https://ai.noexp.net"),
        "https://ai.noexp.net/v1/chat/completions"
    );
    assert_eq!(
        resolve_claude_messages_url("https://api.anthropic.com/v1"),
        "https://api.anthropic.com/v1/messages"
    );
    assert!(should_use_native_claude_api(
        "https://api.anthropic.com/v1",
        None,
        "claude-sonnet-4"
    ));
    assert!(!should_use_native_claude_api(
        "https://ai.noexp.net/v1",
        None,
        "claude-sonnet-4"
    ));
    assert!(should_use_native_claude_api(
        "https://proxy.example/v1/messages",
        None,
        "any-model"
    ));
}

#[test]
fn think_stream_parser_handles_split_tag_boundaries_and_unclosed_tags() {
    let mut parser = ThinkStreamParser::new();
    let chunks = [
        "Pre ",
        "<th",
        "ink>step 1 ",
        "step 2</th",
        "ink>Final answer",
    ];
    let mut reasoning = String::new();
    let mut content = String::new();
    for ch in chunks {
        let out = parser.push_content(ch);
        reasoning.push_str(&out.reasoning);
        content.push_str(&out.content);
    }
    let tail = parser.finish();
    reasoning.push_str(&tail.reasoning);
    content.push_str(&tail.content);
    assert_eq!(reasoning, "step 1 step 2");
    assert_eq!(content, "Pre Final answer");

    let mut p2 = ThinkStreamParser::new();
    let o1 = p2.push_content("Hello <th");
    let o2 = p2.finish();
    assert_eq!(format!("{}{}", o1.content, o2.content), "Hello <th");
}

#[test]
fn normalize_claude_messages_merges_consecutive_same_role_and_drops_leading_assistant() {
    let input = vec![
        json!({ "role": "assistant", "content": "Leading assistant ignored" }),
        json!({ "role": "user", "content": "First part" }),
        json!({ "role": "user", "content": "Second part" }),
        json!({ "role": "assistant", "content": "Reply" }),
        json!({ "role": "user", "content": [{ "type": "text", "text": "Third" }] }),
        json!({ "role": "user", "content": "Fourth" }),
    ];

    let normalized = normalize_claude_messages(&input);
    let roles: Vec<&str> = normalized
        .iter()
        .filter_map(|m| m.get("role").and_then(Value::as_str))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "user"]);

    let first_blocks = normalized[0]["content"]
        .as_array()
        .expect("merged user turns become block array");
    assert_eq!(first_blocks.len(), 2);
    assert_eq!(first_blocks[0]["text"], "First part");
    assert_eq!(first_blocks[1]["text"], "Second part");

    assert_eq!(normalized[1]["content"], "Reply");

    let third_blocks = normalized[2]["content"]
        .as_array()
        .expect("merged array + string user turns become block array");
    assert_eq!(third_blocks.len(), 2);
    assert_eq!(third_blocks[0]["text"], "Third");
    assert_eq!(third_blocks[1]["text"], "Fourth");
}

#[test]
fn synthesize_model_spec_is_unified_in_net_catalog() {
    let luna = synthesize_model_spec("gpt-6-luna", None, Some("openai"), None);
    assert_eq!(luna.provider, "openai");
    assert_eq!(luna.context_window, 200_000);
    assert!(luna.tags.contains(&"Fast".to_string()));
    assert!((luna.billing_multiplier - 0.2).abs() < f64::EPSILON);

    let claude = synthesize_model_spec("claude-opus-4", Some("Claude Opus 4"), None, None);
    assert_eq!(claude.provider, "claude");
    assert_eq!(claude.name, "Claude Opus 4");
}

#[tokio::test]
async fn real_http_gateway_models_openai_stream_options_retry_claude_sse_and_cancel() {
    let rejected_once = Arc::new(Mutex::new(false));
    let rejected_flag = Arc::clone(&rejected_once);

    let (port, shutdown_tx) = spawn_mock_http_server(move |req, mut stream| {
        let rejected_flag = Arc::clone(&rejected_flag);
        async move {
            if req.method == "GET" && req.path == "/v1/models" {
                if req.headers.get("authorization").map(String::as_str) != Some("Bearer sk-test-live")
                {
                    write_response(
                        &mut stream,
                        "401 Unauthorized",
                        "application/json",
                        r#"{"error":{"message":"Invalid API key"}}"#,
                    )
                    .await;
                    return;
                }
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    r#"{"data":[{"id":"gpt-6-luna"},{"id":"claude-sonnet-4"}]}"#,
                )
                .await;
                return;
            }

            if req.method == "POST" && req.path == "/v1/chat/completions" {
                let parsed: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
                let should_reject = {
                    let mut rejected = rejected_flag.lock().unwrap();
                    if parsed.get("stream_options").is_some() && !*rejected {
                        *rejected = true;
                        true
                    } else {
                        false
                    }
                };
                if should_reject {
                    write_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json",
                        r#"{"error":{"message":"Unknown field: stream_options"}}"#,
                    )
                    .await;
                    return;
                }

                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Planning 3D mesh. \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"<think>Check WebGL.</think>Hello \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Shenron!\"}}],\"usage\":{\"prompt_tokens\":42,\"completion_tokens\":18}}\n\n",
                    "data: [DONE]\n\n"
                );
                write_response(&mut stream, "200 OK", "text/event-stream", sse).await;
                return;
            }

            if req.method == "POST" && req.path == "/v1/messages" {
                assert_eq!(
                    req.headers.get("x-api-key").map(String::as_str),
                    Some("sk-ant-test")
                );
                let sse = concat!(
                    "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":30}}}\n\n",
                    "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Deep thought\"}}\n\n",
                    "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude live reply\"}}\n\n",
                    "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":12}}\n\n",
                    "data: {\"type\":\"message_stop\"}\n\n"
                );
                write_response(&mut stream, "200 OK", "text/event-stream", sse).await;
                return;
            }

            if req.method == "POST" && req.path == "/slow/v1/chat/completions" {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes()).await;
                let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Halfway \"}}]}\n\n";
                let _ = stream.write_all(first.as_bytes()).await;
                let _ = stream.flush().await;
                tokio::time::sleep(Duration::from_secs(5)).await;
                return;
            }

            write_response(&mut stream, "404 Not Found", "text/plain", "not found").await;
        }
    })
    .await;

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://127.0.0.1:{port}/v1"), "sk-test-live");

    // 1. /v1/models success & 401 failure
    let models = client
        .sync_gateway_models(&cfg)
        .await
        .expect("sync_gateway_models should succeed");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["gpt-6-luna", "claude-sonnet-4"]);

    let bad_cfg = test_config(format!("http://127.0.0.1:{port}/v1"), "wrong");
    let err = client
        .sync_gateway_models(&bad_cfg)
        .await
        .expect_err("wrong key must fail with 401");
    assert_eq!(err.code(), "NET-401", "expected NET-401, got: {err}");
    assert!(
        err.to_string().contains("HTTP 401") && !err.to_string().contains("Invalid API key"),
        "D8b: 401 error must include status code and not echo upstream body: {err}"
    );

    // 2. OpenAI SSE + stream_options 400 retry + <think> tags + usage
    let openai_msgs = vec![json!({ "role": "user", "content": "Hi" })];
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let streamed_reasoning = Arc::new(Mutex::new(String::new()));
    let streamed_content = Arc::new(Mutex::new(String::new()));
    let r_cb = Arc::clone(&streamed_reasoning);
    let c_cb = Arc::clone(&streamed_content);

    let out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &cfg,
                model_id: "gpt-6-luna",
                enable_thinking: true,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &openai_msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &move |r, c| {
                r_cb.lock().unwrap().push_str(r);
                c_cb.lock().unwrap().push_str(c);
            },
        )
        .await
        .expect("OpenAI stream should succeed after stream_options retry");
    assert!(*rejected_once.lock().unwrap());
    assert_eq!(out.reasoning, "Planning 3D mesh. Check WebGL.");
    assert_eq!(out.content, "Hello Shenron!");
    assert_eq!(*streamed_reasoning.lock().unwrap(), out.reasoning);
    assert_eq!(*streamed_content.lock().unwrap(), out.content);
    assert_eq!(out.reported_usage.prompt_tokens, Some(42));
    assert_eq!(out.reported_usage.completion_tokens, Some(18));

    // 3. Native Claude SSE
    let claude_cfg = test_config(format!("http://127.0.0.1:{port}/v1/messages"), "sk-ant-test");
    let claude_msgs = vec![json!({ "role": "user", "content": "Hi Claude" })];
    let (_c_tx, mut c_rx) = watch::channel(false);
    let claude_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: true,
                config: &claude_cfg,
                model_id: "claude-sonnet-4",
                enable_thinking: true,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &[],
                openai_tools: &[],
                claude_system: "sys",
                claude_messages: &claude_msgs,
                claude_tools: &[],
            },
            &mut c_rx,
            &|_, _| {},
        )
        .await
        .expect("Claude SSE should succeed");
    assert_eq!(claude_out.reasoning, "Deep thought");
    assert_eq!(claude_out.content, "Claude live reply");
    assert_eq!(claude_out.reported_usage.prompt_tokens, Some(30));
    assert_eq!(claude_out.reported_usage.completion_tokens, Some(12));

    // 4. Mid-stream cancellation preserves partial text
    let slow_cfg = test_config(format!("http://127.0.0.1:{port}/slow/v1"), "sk-test-live");
    let (cancel_tx, mut cancel_rx2) = watch::channel(false);
    let cancel_trigger = cancel_tx.clone();
    let cancelled_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &slow_cfg,
                model_id: "gpt-6-luna",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &openai_msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx2,
            &move |_r, c| {
                if c.contains("Halfway") {
                    let _ = cancel_trigger.send(true);
                }
            },
        )
        .await
        .expect("cancelled stream returns Ok with cancelled=true");
    assert!(cancelled_out.cancelled);
    assert_eq!(cancelled_out.content, "Halfway ");

    let _ = shutdown_tx.send(());
}

#[tokio::test]
async fn gateway_http_200_error_payloads_and_claude_role_alternation() {
    let received_claude_roles: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let roles_capture = Arc::clone(&received_claude_roles);

    let (port, shutdown_tx) = spawn_mock_http_server(move |req, mut stream| {
        let roles_capture = Arc::clone(&roles_capture);
        async move {
            match req.path.as_str() {
                "/err-json/v1/chat/completions" => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        r#"{"error":{"message":"Insufficient quota"}}"#,
                    )
                    .await;
                }
                "/err-raw/v1/chat/completions" => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/plain",
                        r#"{"error":{"message":"Raw JSON error body"}}"#,
                    )
                    .await;
                }
                "/err-sse/v1/chat/completions" => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/event-stream",
                        "data: {\"error\":{\"message\":\"Stream rate limit\"}}\n\n",
                    )
                    .await;
                }
                "/err-claude-sse/v1/messages" => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/event-stream",
                        "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Anthropic overloaded\"}}\n\n",
                    )
                    .await;
                }
                "/err-claude-json/v1/messages" => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        r#"{"type":"error","error":{"type":"rate_limit_error","message":"Claude bare JSON 200 error"}}"#,
                    )
                    .await;
                }
                "/ok-claude/v1/messages" => {
                    let parsed: Value = serde_json::from_str(&req.body).expect("valid claude JSON");
                    let roles: Vec<String> = parsed["messages"]
                        .as_array()
                        .expect("messages array")
                        .iter()
                        .filter_map(|m| m.get("role").and_then(Value::as_str).map(String::from))
                        .collect();
                    *roles_capture.lock().unwrap() = roles;
                    write_response(
                        &mut stream,
                        "200 OK",
                        "text/event-stream",
                        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Merged OK\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
                    )
                    .await;
                }
                _ => {
                    write_response(&mut stream, "404 Not Found", "text/plain", "not found").await;
                }
            }
        }
    })
    .await;

    let client = HttpModelClient::default();
    let base_msgs = vec![json!({ "role": "user", "content": "Hi" })];

    // 1. OpenAI HTTP 200 application/json error
    let (_tx, mut rx) = watch::channel(false);
    let err1 = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &test_config(format!("http://127.0.0.1:{port}/err-json/v1"), "sk-test"),
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &base_msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect_err("HTTP 200 JSON error must fail");
    assert!(err1.error.to_string().contains("Insufficient quota"));

    // 2. OpenAI HTTP 200 text/plain raw JSON error
    let err2 = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &test_config(format!("http://127.0.0.1:{port}/err-raw/v1"), "sk-test"),
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &base_msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect_err("HTTP 200 raw text JSON error must fail");
    assert!(err2.error.to_string().contains("Raw JSON error body"));

    // 3. OpenAI SSE inline error
    let err3 = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                config: &test_config(format!("http://127.0.0.1:{port}/err-sse/v1"), "sk-test"),
                model_id: "gpt-4.1",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &base_msgs,
                openai_tools: &[],
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect_err("OpenAI SSE error must fail");
    assert!(err3.error.to_string().contains("Stream rate limit"));

    // 4. Anthropic SSE inline error
    let err4 = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: true,
                config: &test_config(
                    format!("http://127.0.0.1:{port}/err-claude-sse/v1/messages"),
                    "sk-test",
                ),
                model_id: "claude-sonnet-4",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &[],
                openai_tools: &[],
                claude_system: "sys",
                claude_messages: &base_msgs,
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect_err("Anthropic SSE error must fail");
    assert!(err4.error.to_string().contains("Anthropic overloaded"));

    // 5. Anthropic HTTP 200 bare JSON error (Protocol drift #2 fixed!)
    let err5 = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: true,
                config: &test_config(
                    format!("http://127.0.0.1:{port}/err-claude-json/v1/messages"),
                    "sk-test",
                ),
                model_id: "claude-sonnet-4",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &[],
                openai_tools: &[],
                claude_system: "sys",
                claude_messages: &base_msgs,
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect_err("Anthropic HTTP 200 bare JSON error must fail");
    assert!(err5.error.to_string().contains("Claude bare JSON 200 error"));

    // 6. Anthropic consecutive same-role messages merge cleanly (Protocol drift #1 fixed!)
    let consecutive_user_msgs = vec![
        json!({ "role": "user", "content": "First part" }),
        json!({ "role": "user", "content": "Second part" }),
    ];
    let merged_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: true,
                config: &test_config(
                    format!("http://127.0.0.1:{port}/ok-claude/v1/messages"),
                    "sk-test",
                ),
                model_id: "claude-sonnet-4",
                enable_thinking: false,
                reasoning_effort: ReasoningEffort::Default,
                openai_messages: &[],
                openai_tools: &[],
                claude_system: "sys",
                claude_messages: &consecutive_user_msgs,
                claude_tools: &[],
            },
            &mut rx,
            &|_, _| {},
        )
        .await
        .expect("merged consecutive Claude user messages should succeed");
    assert_eq!(merged_out.content, "Merged OK");
    assert_eq!(*received_claude_roles.lock().unwrap(), vec!["user"]);

    let _ = shutdown_tx.send(());
}

#[tokio::test]
async fn t09_curated_models_are_exact_and_synthesized_models_mark_is_estimated() {
    // 1. Known model metadata lookup helper returns exact pricing metadata only for known IDs.
    for known_id in [
        "claude-sonnet-4",
        "gpt-4.1",
        "o3-mini",
        "deepseek-r1",
        "gemini-2.5-pro",
    ] {
        let model = find_model(known_id).expect("known metadata entry must exist");
        assert!(
            !model.is_estimated,
            "known metadata entry `{}` must have is_estimated=false",
            model.id
        );
    }
    assert!(
        find_model("unknown-gateway-model").is_none(),
        "unknown model ID must not match known pricing metadata"
    );

    // 2. Synthesized models must always mark is_estimated=true even when explicit context is supplied.
    let synth_no_ctx = synthesize_model_spec("custom-llama-4", None, Some("meta"), None);
    assert!(synth_no_ctx.is_estimated);
    let synth_with_ctx = synthesize_model_spec("gpt-6-luna", Some("GPT-6 Luna"), Some("openai"), Some(256_000));
    assert!(synth_with_ctx.is_estimated);
    assert_eq!(synth_with_ctx.context_window, 256_000);

    // 3. Wire serialization uses camelCase `isEstimated`.
    let wire = serde_json::to_value(&synth_with_ctx).expect("serialize ModelSpec");
    assert_eq!(wire["isEstimated"], json!(true));

    // 4. Live sync_gateway_models preserves curated is_estimated=false and marks dynamic models true.
    let (port, shutdown_tx) = spawn_mock_http_server(|_req, mut stream| async move {
        write_response(
            &mut stream,
            "200 OK",
            "application/json",
            r#"{"data":[{"id":"claude-sonnet-4"},{"id":"gpt-6-luna","context_window":256000},{"id":"vendor/mystery-70b"}]}"#,
        )
        .await;
    })
    .await;

    let client = HttpModelClient::default();
    let cfg = test_config(format!("http://127.0.0.1:{port}/v1"), "sk-t09");
    let synced = client
        .sync_gateway_models(&cfg)
        .await
        .expect("sync_gateway_models");
    assert_eq!(synced.len(), 3);
    assert_eq!(synced[0].id, "claude-sonnet-4");
    assert!(!synced[0].is_estimated, "curated model merged during sync must stay is_estimated=false");
    assert_eq!(synced[1].id, "gpt-6-luna");
    assert!(synced[1].is_estimated, "synthesized model must report is_estimated=true");
    assert_eq!(synced[1].context_window, 256_000);
    assert_eq!(synced[2].id, "vendor/mystery-70b");
    assert!(synced[2].is_estimated, "unknown synthesized model must report is_estimated=true");

    let _ = shutdown_tx.send(());
}
