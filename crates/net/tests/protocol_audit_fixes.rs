//! LLM gateway protocol & catalog regression tests covering:
//! - P1-7: `extract_json_error_message` handles `ai.noexp.net` top-level `{"code","message"}`
//! - P1-8: Non-SSE JSON fallback preserves OpenAI `tool_calls` and Claude `tool_use`
//! - P1-9: `enhance_prompt` omits `temperature` for OpenAI reasoning models (`o1`/`o3`/`o3-mini`/`o4-mini`)
//! - P2-11 & X2 & `6.1 terre`: Loopback empty `api_key` omits empty auth headers & allows `sync_gateway_models`;
//!   Claude SSE sums `cache_read_input_tokens` + `cache_creation_input_tokens`; `gpt-6.1-terre` catalog spec

use std::sync::{Arc, Mutex};

use kernel::{GatewayReportedUsage, GlobalConfig, ModelClient, ModelStreamRequest};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_incoming_http(socket: &mut TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = socket.read(&mut chunk).await.expect("read upstream req");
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
            if buf.len() >= hend + content_len.unwrap_or(0) {
                break;
            }
        }
    }
    let hend = header_end.unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..hend.min(buf.len())]).to_string();
    let body = if hend < buf.len() {
        String::from_utf8_lossy(&buf[hend..]).to_string()
    } else {
        String::new()
    };
    (head, body)
}

#[tokio::test]
async fn p1_7_p1_8_p1_9_p2_11_x2_llm_gateway_protocols_and_6_1_terre_catalog() {
    // 1. P1-7: extract_json_error_message AND SSE line parsers recognize ai.noexp.net top-level {"code","message"}
    let noexp_err = json!({
        "code": "QUOTA_EXCEEDED",
        "message": "Insufficient quota on gateway"
    });
    let extracted = net::extract_json_error_message(&noexp_err);
    assert!(
        extracted
            .as_deref()
            .is_some_and(|m| m.contains("Insufficient quota on gateway")),
        "extract_json_error_message must recognize top-level code+message, got: {extracted:?}"
    );
    let valid_chat = json!({
        "id": "chatcmpl-1",
        "choices": [{ "message": { "role": "assistant", "content": "ok" } }]
    });
    assert_eq!(net::extract_json_error_message(&valid_chat), None);

    let mut sse_parser = net::ThinkStreamParser::new();
    let mut sse_content = String::new();
    let mut sse_reasoning = String::new();
    let mut sse_tools = std::collections::BTreeMap::new();
    let mut sse_usage = GatewayReportedUsage::default();
    let sse_err = net::process_openai_sse_line(
        r#"data: {"code":"QUOTA_EXCEEDED","message":"Insufficient quota on gateway"}"#,
        &mut sse_parser,
        &mut sse_content,
        &mut sse_reasoning,
        &mut sse_tools,
        &mut sse_usage,
        &|_, _| {},
    )
    .expect_err("SSE-framed top-level code+message error must fail stream");
    assert!(sse_err.to_string().contains("Insufficient quota on gateway"));

    // 2. Claude SSE cache token accounting + non-overwrite when message_delta omits/zeros input_tokens (P2-11)
    let mut parser = net::ThinkStreamParser::new();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tools = std::collections::BTreeMap::new();
    let mut usage = GatewayReportedUsage::default();
    net::process_claude_sse_line(
        r#"data: {"type":"message_start","message":{"usage":{"input_tokens":100,"cache_creation_input_tokens":250,"cache_read_input_tokens":650,"output_tokens":1}}}"#,
        &mut parser,
        &mut content,
        &mut reasoning,
        &mut tools,
        &mut usage,
        &|_, _| {},
    )
    .expect("claude message_start");
    net::process_claude_sse_line(
        r#"data: {"type":"message_delta","usage":{"input_tokens":0,"output_tokens":42}}"#,
        &mut parser,
        &mut content,
        &mut reasoning,
        &mut tools,
        &mut usage,
        &|_, _| {},
    )
    .expect("claude message_delta");
    assert_eq!(
        usage.prompt_tokens,
        Some(1000),
        "Claude prompt_tokens must preserve cache_creation + cache_read tokens even when message_delta reports input_tokens: 0"
    );
    assert_eq!(usage.completion_tokens, Some(42));
    assert_eq!(usage.total_tokens, Some(1042));

    // 3. X2 + 6.1 terre + P1-9 + P1-8 + P2-11 empty-header check over a real local TCP gateway
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let gw_addr = listener.local_addr().expect("addr");
    let seen_headers: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sh_c = Arc::clone(&seen_headers);
    let sb_c = Arc::clone(&seen_bodies);

    let gw_task = tokio::spawn(async move {
        // Req 1: GET /v1/models (no API key on loopback -> X2 + gpt-6.1-terre)
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let (h1, b1) = read_incoming_http(&mut s1).await;
        sh_c.lock().expect("l").push(h1);
        sb_c.lock().expect("l").push(b1);
        let models_json = r#"{"data":[{"id":"gpt-6.1-terre","owned_by":"openai"},{"id":"o3-mini","owned_by":"openai"}]}"#;
        let r1 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            models_json.len(),
            models_json
        );
        s1.write_all(r1.as_bytes()).await.expect("w1");

        // Req 2: POST /v1/chat/completions for enhance_prompt with o3-mini (P1-9: no temperature!)
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let (h2, b2) = read_incoming_http(&mut s2).await;
        sh_c.lock().expect("l").push(h2);
        sb_c.lock().expect("l").push(b2);
        let enh_json = r###"{"choices":[{"message":{"content":"## Context\nEnhanced prompt"}}]}"###;
        let r2 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            enh_json.len(),
            enh_json
        );
        s2.write_all(r2.as_bytes()).await.expect("w2");

        // Req 3: POST /v1/chat/completions non-SSE JSON returning OpenAI tool_calls (P1-8 + P2-11)
        let (mut s3, _) = listener.accept().await.expect("accept 3");
        let (h3, b3) = read_incoming_http(&mut s3).await;
        sh_c.lock().expect("l").push(h3);
        sb_c.lock().expect("l").push(b3);
        let non_sse_tool = r#"{"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_json_1","type":"function","function":{"name":"workspace_read_file","arguments":"{\"path\":\"README.md\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":20,"completion_tokens":10,"total_tokens":30}}"#;
        let r3 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            non_sse_tool.len(),
            non_sse_tool
        );
        s3.write_all(r3.as_bytes()).await.expect("w3");

        // Req 4: POST /v1/messages non-SSE JSON returning Claude tool_use (P1-8 + P2-11 no empty x-api-key)
        let (mut s4, _) = listener.accept().await.expect("accept 4");
        let (h4, b4) = read_incoming_http(&mut s4).await;
        sh_c.lock().expect("l").push(h4);
        sb_c.lock().expect("l").push(b4);
        let claude_json_tool = r#"{"id":"msg_1","type":"message","role":"assistant","content":[{"type":"text","text":"Checking file."},{"type":"tool_use","id":"toolu_json_1","name":"workspace_read_file","input":{"path":"Cargo.toml"}}],"usage":{"input_tokens":15,"cache_read_input_tokens":35,"output_tokens":8}}"#;
        let r4 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            claude_json_tool.len(),
            claude_json_tool
        );
        s4.write_all(r4.as_bytes()).await.expect("w4");
    });

    let client = net::HttpModelClient::default();
    let loopback_cfg = GlobalConfig {
        gateway_base_url: format!("http://{gw_addr}/v1"),
        api_key: String::new(),
        default_model: "o3-mini".to_string(),
        ..Default::default()
    };

    // X2 + 6.1 terre
    let models = client
        .sync_gateway_models(&loopback_cfg)
        .await
        .expect("X2: loopback sync_gateway_models without api_key must succeed");
    let terre = models
        .iter()
        .find(|m| m.id == "gpt-6.1-terre")
        .expect("gpt-6.1-terre synthesized");
    assert_eq!(terre.billing_multiplier, 0.5);
    assert!(terre.tags.iter().any(|t| t == "Code"));

    // P1-9: o3-mini enhance_prompt omits temperature
    let enh = client
        .enhance_prompt(&loopback_cfg, "test prompt", None)
        .await
        .expect("enhance o3-mini");
    assert!(enh.is_some());

    // P1-8 + P2-11: OpenAI non-SSE JSON tool_calls extracted & no empty Authorization header
    let (_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    let msgs = vec![json!({ "role": "user", "content": "read README" })];
    let tools_spec = vec![json!({ "type": "function", "function": { "name": "workspace_read_file" } })];
    let turn_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: false,
                model_id: "gpt-6.1-terre",
                enable_thinking: false,
                config: &loopback_cfg,
                openai_messages: &msgs,
                openai_tools: &tools_spec,
                claude_system: "",
                claude_messages: &[],
                claude_tools: &[],
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect("OpenAI non-SSE JSON tool_calls turn");
    assert_eq!(turn_out.tool_calls.len(), 1, "P1-8: OpenAI non-SSE JSON tool_calls must be preserved");
    assert_eq!(turn_out.tool_calls[0].name, "workspace_read_file");

    // P1-8 + P2-11: Claude non-SSE JSON tool_use extracted & no empty x-api-key header
    let claude_msgs = vec![json!({ "role": "user", "content": "read Cargo.toml" })];
    let claude_tools = vec![json!({ "name": "workspace_read_file" })];
    let claude_out = client
        .stream_turn(
            ModelStreamRequest {
                is_claude: true,
                model_id: "claude-sonnet-4",
                enable_thinking: false,
                config: &loopback_cfg,
                openai_messages: &[],
                openai_tools: &[],
                claude_system: "sys",
                claude_messages: &claude_msgs,
                claude_tools: &claude_tools,
            },
            &mut cancel_rx,
            &|_, _| {},
        )
        .await
        .expect("Claude non-SSE JSON tool_use turn");
    assert_eq!(claude_out.tool_calls.len(), 1, "P1-8: Claude non-SSE JSON tool_use must be preserved");
    assert_eq!(claude_out.tool_calls[0].name, "workspace_read_file");
    assert!(claude_out.tool_calls[0].arguments.contains("Cargo.toml"));
    assert_eq!(claude_out.reported_usage.prompt_tokens, Some(50));

    gw_task.await.expect("gw task");
    let headers = seen_headers.lock().expect("l").clone();
    let bodies = seen_bodies.lock().expect("l").clone();
    for (idx, h) in headers.iter().enumerate() {
        let low = h.to_ascii_lowercase();
        assert!(
            !low.contains("authorization:") && !low.contains("x-api-key:"),
            "P2-11: request #{idx} with empty api_key must not send empty auth header: {h}"
        );
    }
    let enh_req_json: Value = serde_json::from_str(&bodies[1]).expect("enh req json");
    assert!(
        enh_req_json.get("temperature").is_none(),
        "P1-9: o3-mini enhancement payload must omit temperature, got: {enh_req_json}"
    );
}
