//! CTX-OVF-01: the gateway client names a context overflow wherever the gateway reports one,
//! over real HTTP, and notices a silent one from the reported usage.

use super::*;
use kernel::{ErrorClass, GatewayTransport, CONTEXT_OVERFLOW_CODE};

use crate::protocol::is_context_overflow_message;

/// pi's documented provider messages are overflows; throttling and other failures are not.
#[test]
fn the_pattern_table_names_overflows_and_leaves_throttling_alone() {
    for message in [
        "prompt is too long: 213462 tokens > 200000 maximum",
        r#"413 {"error":{"type":"request_too_large","message":"Request exceeds the maximum size"}}"#,
        "Your input exceeds the context window of this model",
        "Requested token count exceeds the model's maximum context length of 131072 tokens",
        "Input length (265330) exceeds model's maximum context length (262144).",
        "litellm.ContextWindowExceededError: Context Window exceeded for given call.",
        "The input token count (1196265) exceeds the maximum number of tokens allowed (1048575)",
        "This model's maximum prompt length is 131072 but the request contains 537812 tokens",
        "Please reduce the length of the messages or completion",
        "This endpoint's maximum context length is 128000 tokens. However, you requested about 200000 tokens",
        "Input length 300000 exceeds the maximum allowed input length of 262144 tokens.",
        "The input (300000 tokens) is longer than the model's context length (262144 tokens).",
        "the request exceeds the available context size, try increasing it",
        "prompt token count of 200000 exceeds the limit of 128000",
        "Prompt has 300,000 tokens, but the configured context size is 262,144 tokens",
        "Range of input length should be [1, 98304]",
        "context_length_exceeded",
    ] {
        assert!(is_context_overflow_message(message), "{message}");
    }
    for message in [
        "Throttling error: Too many tokens, please wait before trying again.",
        "Rate limit reached: too many tokens per minute",
        "Too many requests: token limit exceeded for this minute",
        "invalid credentials",
        "field my_request_too_large_flag is unknown",
        "Gateway returned HTTP 503",
    ] {
        assert!(!is_context_overflow_message(message), "{message}");
    }
}

#[tokio::test]
async fn overflows_are_named_from_status_body_event_and_reported_usage() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let overflow_text = "Your input exceeds the context window of this model. Please adjust your input and try again.";
    let failed = format!(
        "data: {}\n\n",
        json!({"type":"response.failed","response":{"id":"r","status":"failed",
            "error":{"code":"context_length_exceeded","message":"Input too large"}}})
    );
    let completed = |input: u32| {
        format!(
            "data: {}\n\n",
            json!({"type":"response.completed","response":{"id":"r","status":"completed",
                "output":gateway::message("ok"),
                "usage":{"input_tokens":input,"output_tokens":5,"total_tokens":input + 5}}})
        )
    };
    let replies: Vec<(&'static str, &'static str, String)> = vec![
        (
            "400 Bad Request",
            "application/json",
            json!({"error":{"type":"invalid_request_error","code":null,"message":overflow_text}})
                .to_string(),
        ),
        ("413 Payload Too Large", "text/plain", String::new()),
        ("200 OK", "text/event-stream", failed),
        (
            "400 Bad Request",
            "application/json",
            json!({"error":{"type":"invalid_request_error","message":"Unknown parameter: 'foo'."}})
                .to_string(),
        ),
        ("200 OK", "text/event-stream", completed(1_100_000)),
        ("200 OK", "text/event-stream", completed(1_000)),
    ];
    let replies = Arc::new(replies);
    let cursor = Arc::new(AtomicUsize::new(0));
    let (port, stop) = spawn_mock_http_server(true, {
        let replies = Arc::clone(&replies);
        move |_req, mut socket| {
            let index = cursor.fetch_add(1, Ordering::SeqCst);
            let replies = Arc::clone(&replies);
            async move {
                let (status, mime, body) = &replies[index];
                write_response(&mut socket, status, mime, body).await;
            }
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("local model endpoint");
    let cfg = GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        ..Default::default()
    };
    let (_source, mut cancel) = watch::channel(false);

    let mut failures = Vec::new();
    for _ in 0..4 {
        failures.push(
            client
                .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
                .await
                .expect_err("gateway failure"),
        );
    }
    let [status_body, too_large, event, other]: [kernel::StreamAttemptError; 4] =
        failures.try_into().expect("four failures");
    assert_eq!(status_body.error.code(), CONTEXT_OVERFLOW_CODE);
    assert_eq!(
        status_body.upstream_response_class,
        Some(ErrorClass::UserFixable)
    );
    assert!(!status_body.retryable);
    let detail = status_body.error.to_string();
    assert!(
        detail.contains("HTTP 400") && detail.contains("exceeds the context window"),
        "{detail}"
    );

    assert_eq!(too_large.error.code(), CONTEXT_OVERFLOW_CODE);
    assert!(too_large.error.to_string().contains("HTTP 413"));

    assert_eq!(event.error.code(), CONTEXT_OVERFLOW_CODE);
    assert!(event.error.to_string().contains("Input too large"));

    assert_ne!(other.error.code(), CONTEXT_OVERFLOW_CODE);
    assert!(
        other
            .error
            .to_string()
            .contains("Unknown parameter: 'foo'."),
        "the gateway's reason is shown: {}",
        other.error
    );

    // The model's published window is 1,050,000 tokens.
    let silent = client
        .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
        .await
        .expect("answered");
    assert!(silent.context_overflow);
    let within = client
        .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
        .await
        .expect("answered");
    assert!(!within.context_overflow);
    stop.send(()).expect("stop server");
}
