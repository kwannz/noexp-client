//! 职责：覆盖 Chat Completions 请求转换、SSE 解析、工具调用合并与属性不变量。

use super::*;
use kernel::ReasoningEffort;
use proptest::prelude::*;

fn provider() -> ModelProviderConfig {
    ModelProviderConfig {
        id: BUILTIN_DEEPSEEK_PROVIDER_ID.into(),
        name: "DeepSeek".into(),
        base_url: DEFAULT_DEEPSEEK_BASE_URL.into(),
        api_kind: ProviderApiKind::OpenAiCompletions,
        enabled: true,
        api_key: "sk-test-provider".into(),
        has_api_key: true,
    }
}

fn target(upstream: &str) -> ResolvedModelTarget {
    ResolvedModelTarget {
        provider_id: BUILTIN_DEEPSEEK_PROVIDER_ID.into(),
        upstream_model_id: upstream.into(),
    }
}

fn request<'a>(config: &'a GlobalConfig, input: &'a [Value]) -> ModelStreamRequest<'a> {
    ModelStreamRequest {
        directory_wait: std::time::Duration::ZERO,
        config,
        model: "deepseek/deepseek-chat",
        instructions: "Be precise.",
        input: input.into(),
        tools: &[],
        reasoning_effort: ReasoningEffort::Default,
        on_accepted: None,
        on_notice: None,
        prompt_cache_key: None,
    }
}

#[test]
fn converts_reasoning_tool_calls_and_tool_outputs_into_chat_messages() {
    let config = GlobalConfig::default();
    let input = vec![
        json!({"role":"user","content":[{"type":"input_text","text":"weather?"}]}),
        json!({"type":"reasoning","summary":[{"type":"summary_text","text":"need a tool"}]}),
        json!({"type":"function_call","call_id":"call_1","name":"lookup","arguments":"{\"city\":\"Paris\"}"}),
        json!({"type":"function_call_output","call_id":"call_1","output":"sunny"}),
        json!({"role":"assistant","content":[{"type":"output_text","text":"It is sunny."}]}),
    ];
    let body = build_request(
        &request(&config, &input),
        &target("deepseek-chat"),
        &provider(),
    )
    .expect("body");
    assert_eq!(body["model"], "deepseek-chat");
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    let messages = body["messages"].as_array().expect("messages");
    assert_eq!(
        messages[0],
        json!({"role":"system","content":"Be precise."})
    );
    assert_eq!(messages[1]["role"], "user");
    let assistant = &messages[2];
    assert_eq!(assistant["role"], "assistant");
    assert_eq!(assistant["reasoning_content"], "need a tool");
    assert_eq!(assistant["content"], "");
    assert_eq!(assistant["tool_calls"][0]["id"], "call_1");
    assert_eq!(assistant["tool_calls"][0]["function"]["name"], "lookup");
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "call_1");
    assert_eq!(messages[3]["content"], "sunny");
    assert_eq!(messages[4]["role"], "assistant");
    assert_eq!(messages[4]["content"], "It is sunny.");
}

#[test]
fn converts_flat_responses_tools_to_nested_chat_tools() {
    let config = GlobalConfig::default();
    let input = vec![json!({"role":"user","content":"look"})];
    let tools = vec![json!({
        "type": "function",
        "name": "read_file",
        "description": "Read a file",
        "parameters": {"type":"object","properties":{"path":{"type":"string"}}}
    })];
    let mut req = request(&config, &input);
    req.tools = &tools;
    let body = build_request(&req, &target("deepseek-chat"), &provider()).expect("body");
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "read_file");
    assert_eq!(
        body["tools"][0]["function"]["parameters"]["properties"]["path"]["type"],
        "string"
    );
}

#[test]
fn parses_reasoning_content_tool_call_fragments_and_cache_usage() {
    let mut state = ChatAccumulator::new(None);
    let frames = [
        r#"{"choices":[{"delta":{"role":"assistant","reasoning_content":"thin"}}]}"#,
        r#"{"choices":[{"delta":{"reasoning":"king","content":"Hi"},"finish_reason":null}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"look","arguments":"{\"x\":"}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"1}"}}]},"finish_reason":"tool_calls"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14,"prompt_cache_hit_tokens":6,"completion_tokens_details":{"reasoning_tokens":3}}}"#,
    ];
    let deltas = std::sync::Mutex::new((String::new(), String::new()));
    for frame in frames {
        state
            .event(frame.as_bytes(), &|r: &str, t: &str| {
                let mut observed = deltas.lock().expect("deltas");
                observed.0.push_str(r);
                observed.1.push_str(t);
            })
            .expect("frame");
    }
    state.done = true;
    let output = state.finish(false).expect("finish");
    let observed = deltas.lock().expect("deltas");
    assert_eq!(output.reasoning, "thinking");
    assert_eq!(output.content, "Hi");
    assert_eq!(observed.0, "thinking");
    assert_eq!(observed.1, "Hi");
    assert_eq!(output.tool_calls[0].id, "call_1");
    assert_eq!(output.tool_calls[0].arguments, "{\"x\":1}");
    assert_eq!(output.reported_usage.cached_tokens, Some(6));
    assert_eq!(output.reported_usage.reasoning_tokens, Some(3));
}

fn text_strategy() -> impl Strategy<Value = String> {
    "[A-Za-z0-9 .,_-]{0,24}"
}

fn call_id_strategy() -> impl Strategy<Value = String> {
    "[a-z]{1,8}".prop_map(|suffix| format!("call_{suffix}"))
}

proptest! {
    #[test]
    fn reasoning_and_tool_calls_stay_in_one_assistant_message(
        user in text_strategy(),
        reasoning in text_strategy(),
        tool_name in "[a-z_]{1,16}",
        arguments in "[A-Za-z0-9{}\":, _-]{0,40}",
        call_id in call_id_strategy(),
        output in text_strategy(),
    ) {
        let config = GlobalConfig::default();
        let input = vec![
            json!({"role":"user","content":user.clone()}),
            json!({"type":"reasoning","summary":[{"type":"summary_text","text":reasoning.clone()}]}),
            json!({"type":"function_call","call_id":call_id.clone(),"name":tool_name.clone(),"arguments":arguments.clone()}),
            json!({"type":"function_call_output","call_id":call_id.clone(),"output":output.clone()}),
        ];
        let body = build_request(&request(&config, &input), &target("deepseek-chat"), &provider())
            .expect("body");
        let messages = body["messages"].as_array().expect("messages");
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .expect("assistant");
        prop_assert_eq!(&assistant["reasoning_content"], &Value::String(reasoning));
        prop_assert_eq!(&assistant["tool_calls"][0]["id"], &Value::String(call_id));
        prop_assert_eq!(&assistant["tool_calls"][0]["function"]["name"], &Value::String(tool_name));
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .expect("tool");
        prop_assert_eq!(&tool["content"], &Value::String(output));
    }

    #[test]
    fn every_tool_call_has_exactly_one_matching_tool_output(
        n in 1usize..4,
    ) {
        let config = GlobalConfig::default();
        let mut input = vec![json!({"role":"user","content":"go"})];
        for index in 0..n {
            let call_id = format!("call_{index}");
            input.push(json!({"type":"function_call","call_id":call_id,"name":"read","arguments":"{}"}));
        }
        for index in 0..n {
            input.push(json!({"type":"function_call_output","call_id":format!("call_{index}"),"output":"done"}));
        }
        let body = build_request(&request(&config, &input), &target("deepseek-chat"), &provider())
            .expect("body");
        let messages = body["messages"].as_array().expect("messages");
        let calls: Vec<&str> = messages
            .iter()
            .filter(|message| message["role"] == "assistant")
            .flat_map(|message| message["tool_calls"].as_array().into_iter().flatten())
            .filter_map(|call| call["id"].as_str())
            .collect();
        let outputs: Vec<&str> = messages
            .iter()
            .filter(|message| message["role"] == "tool")
            .filter_map(|message| message["tool_call_id"].as_str())
            .collect();
        prop_assert_eq!(calls.len(), n);
        prop_assert_eq!(outputs.len(), n);
        for call in calls {
            prop_assert!(outputs.contains(&call));
        }
    }
}

#[tokio::test]
async fn stream_turn_posts_chat_request_and_relays_reasoning_text_tools_and_usage() {
    use kernel::ModelClient;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::watch;

    async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
        fn content_length(head: &[u8]) -> usize {
            for line in head.split(|byte| *byte == b'\n') {
                let line = String::from_utf8_lossy(line);
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        return value.trim().parse().unwrap_or(0);
                    }
                }
            }
            0
        }
        let mut raw = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            let read = socket.read(&mut buffer).await.expect("read request");
            if read == 0 {
                break;
            }
            raw.extend_from_slice(&buffer[..read]);
            if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                let head_end = end + 4;
                if raw.len() >= head_end + content_length(&raw[..head_end]) {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&raw).into_owned()
    }

    let frames = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"lookup\",\"arguments\":\"{\\\"city\\\":\\\"Paris\\\"}\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":4,\"total_tokens\":13,\"prompt_cache_hit_tokens\":3}}\n\n",
        "data: [DONE]\n\n",
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let request = read_request(&mut socket).await;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            frames.len()
        );
        socket.write_all(head.as_bytes()).await.expect("head");
        socket.write_all(frames.as_bytes()).await.expect("frames");
        request
    });

    let mut provider = provider();
    provider.base_url = format!("http://{address}/v1");
    provider.api_key = "sk-live-provider".into();
    let mut config = GlobalConfig::default();
    config.providers = vec![provider];
    let input = vec![
        json!({"role":"user","content":"weather?"}),
        json!({"type":"function_call_output","call_id":"call_prev","output":"old"}),
    ];
    let mut req = request(&config, &input);
    req.model = "deepseek/deepseek-chat";
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_observer = Arc::clone(&accepted);
    let accept = move || {
        accepted_observer.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    req.on_accepted = Some(&accept);
    let deltas = Arc::new(Mutex::new((String::new(), String::new())));
    let deltas_observer = Arc::clone(&deltas);
    let client = HttpModelClient::for_loopback(address).expect("loopback client");
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let output = client
        .stream_turn(req, &mut cancel_rx, &move |reasoning, text| {
            let mut observed = deltas_observer.lock().expect("deltas");
            observed.0.push_str(reasoning);
            observed.1.push_str(text);
        })
        .await
        .expect("chat stream");

    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert_eq!(
        *deltas.lock().expect("deltas"),
        ("think".to_string(), "Hello".to_string())
    );
    assert_eq!(output.reasoning, "think");
    assert_eq!(output.content, "Hello");
    assert_eq!(output.tool_calls[0].id, "call_1");
    assert_eq!(output.tool_calls[0].name, "lookup");
    assert_eq!(output.tool_calls[0].arguments, "{\"city\":\"Paris\"}");
    assert_eq!(output.reported_usage.cached_tokens, Some(3));
    assert_eq!(output.reported_usage.total_tokens, Some(13));
    assert!(!output.cancelled);

    let request = server.await.expect("server");
    assert!(
        request.starts_with("POST /v1/chat/completions HTTP/1.1"),
        "{request}"
    );
    assert!(request.contains("\"model\":\"deepseek-chat\""), "{request}");
    assert!(request.contains("\"stream\":true"), "{request}");
    assert!(
        request.contains("\"stream_options\":{\"include_usage\":true}"),
        "{request}"
    );
    assert!(
        request.contains("\"tool_call_id\":\"call_prev\""),
        "{request}"
    );
}

#[test]
fn noexp_gateway_key_is_never_borrowed_for_a_deepseek_origin() {
    let mut config = GlobalConfig::default();
    config.api_key = "sk-noexp-must-not-leak".into();
    let mut provider = provider();
    provider.api_key.clear();
    provider.has_api_key = false;
    assert_eq!(provider_api_key(&config, &provider), "");
}

#[test]
fn provider_key_is_scrubbed_from_stream_errors() {
    let error = StreamAttemptError {
        error: AppError::Gateway("upstream said sk-provider-secret is invalid".into()),
        retryable: false,
        upstream_response_class: Some(ErrorClass::UserFixable),
        retry_after: None,
        partial_content: "echo sk-provider-secret".into(),
        partial_reasoning: String::new(),
    };
    let scrubbed = scrub_stream_error(error, "sk-provider-secret");
    assert!(!scrubbed.error.detail().contains("sk-provider-secret"));
    assert!(!scrubbed.partial_content.contains("sk-provider-secret"));
    assert!(scrubbed.error.detail().contains("[REDACTED]"));
}

#[test]
fn non_deepseek_provider_omits_empty_reasoning_content_on_tool_calls() {
    let config = GlobalConfig::default();
    let input = vec![
        json!({"role":"user","content":"write file"}),
        json!({"type":"function_call","call_id":"call_1","name":"write","arguments":"{\"path\":\"a.css\",\"content\":\"body { color: red; }\"}"}),
        json!({"type":"function_call_output","call_id":"call_1","output":"ok"}),
    ];
    let custom = ModelProviderConfig {
        id: "openai_compat".into(),
        name: "Custom OpenAI".into(),
        base_url: "https://api.example.com/v1".into(),
        api_kind: ProviderApiKind::OpenAiCompletions,
        enabled: true,
        api_key: "DUMMY_KEY".into(),
        has_api_key: true,
    };
    let custom_target = ResolvedModelTarget {
        provider_id: "openai_compat".into(),
        upstream_model_id: "gpt-4o-mini".into(),
    };
    let body = build_request(&request(&config, &input), &custom_target, &custom).expect("body");
    let assistant = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| m["role"] == "assistant")
        .expect("assistant");
    assert!(
        assistant.get("reasoning_content").is_none(),
        "strict OpenAI-compatible providers must not receive empty reasoning_content: {assistant}"
    );

    let ds_body = build_request(
        &request(&config, &input),
        &target("deepseek-chat"),
        &provider(),
    )
    .expect("ds");
    let ds_assistant = ds_body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| m["role"] == "assistant")
        .expect("ds assistant");
    assert_eq!(
        ds_assistant["reasoning_content"],
        Value::String(String::new())
    );
}

proptest! {
    #[test]
    fn streaming_tool_call_arguments_preserve_standalone_open_brace_and_nested_json(
        code_body in "[a-zA-Z0-9 :;\\n]{0,20}",
        nested_val in "[a-zA-Z0-9_-]{1,12}",
        split_at in 1usize..24,
    ) {
        let content = format!("body {{\n  {code_body}\n}}");
        let expected = json!({
            "path": "index.html",
            "content": content,
            "nested": { "k": nested_val }
        })
        .to_string();
        let mut parser = ChatAccumulator::new(None);
        let on_delta = |_: &str, _: &str| {};
        // First chunk starts with "{", then feed a standalone "{" chunk and remaining slices.
        let brace_pos = expected[1..].find('{').map(|i| i + 1).unwrap_or(1);
        let chunks = [
            &expected[..brace_pos],
            &expected[brace_pos..brace_pos + 1],
            &expected[brace_pos + 1..expected.len().min(brace_pos + 1 + split_at)],
            &expected[expected.len().min(brace_pos + 1 + split_at)..],
        ];
        for (i, chunk) in chunks.iter().enumerate() {
            if chunk.is_empty() {
                continue;
            }
            let payload = if i == 0 {
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_brace","function":{"name":"write","arguments":chunk}}]}}]})
            } else {
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":chunk}}]}}]})
            };
            parser.event(payload.to_string().as_bytes(), &on_delta).expect("apply chunk");
        }
        parser.done = true;
        let output = parser.finish(false).expect("finish");
        prop_assert_eq!(output.tool_calls.len(), 1);
        prop_assert_eq!(&output.tool_calls[0].arguments, &expected);
    }
}
