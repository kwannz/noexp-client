//! CTX-CACHE-01: a conversation's requests carry `prompt_cache_key` (pi `prompt_cache_key =
//! sessionId`, cut to 64 characters). A gateway that refuses the field gets the request again
//! without it, and no later request sends it; over real HTTP.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use kernel::{GatewayTransport, PromptCacheKey};

const REFUSED: &str = "Unsupported parameter: 'prompt_cache_key'.";

#[tokio::test]
async fn the_cache_key_is_sent_cut_to_64_characters_and_dropped_once_the_gateway_refuses_it() {
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let (port, stop) = spawn_mock_http_server(true, {
        let bodies = Arc::clone(&bodies);
        move |req, mut socket| {
            let index = count.fetch_add(1, Ordering::SeqCst);
            let bodies = Arc::clone(&bodies);
            async move {
                let body: Value = serde_json::from_str(&req.body).expect("request JSON");
                bodies.lock().expect("capture").push(body);
                // The second request is refused for its key, as a gateway without support would.
                if index == 1 {
                    let error = json!({"error":{"type":"invalid_request_error",
                        "param":"prompt_cache_key","message":REFUSED}});
                    write_response(&mut socket, "400 Bad Request", "application/json", &error.to_string()).await;
                    return;
                }
                let event = json!({"type":"response.completed","response":{"id":"r","status":"completed",
                    "output":gateway::message("ok"),
                    "usage":{"input_tokens":900,"output_tokens":5,"total_tokens":905,
                        "input_tokens_details":{"cached_tokens":768}}}});
                write_response(&mut socket, "200 OK", "text/event-stream", &format!("data: {event}\n\n")).await;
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
    let key = "c".repeat(70);
    let notices = Mutex::new(Vec::new());
    let on_notice = |code: &'static str, text: &'static str| {
        notices.lock().expect("notices").push((code, text));
    };
    let keyed = || ModelStreamRequest {
        prompt_cache_key: Some(&key),
        on_notice: Some(&on_notice),
        ..request(&cfg, &[], &[])
    };
    let (_source, mut cancel) = watch::channel(false);

    let first = client
        .stream_turn(keyed(), &mut cancel, &|_, _| {})
        .await
        .expect("first request");
    assert_eq!(first.prompt_cache_key, PromptCacheKey::Sent);
    assert_eq!(first.reported_usage.cached_tokens, Some(768));

    let refused = client
        .stream_turn(keyed(), &mut cancel, &|_, _| {})
        .await
        .expect("the request is sent again without the key");
    assert_eq!(refused.content, "ok");
    assert_eq!(refused.prompt_cache_key, PromptCacheKey::Rejected);

    let later = client
        .stream_turn(keyed(), &mut cancel, &|_, _| {})
        .await
        .expect("later request");
    assert_eq!(later.prompt_cache_key, PromptCacheKey::Rejected);

    let unkeyed = client
        .stream_turn(request(&cfg, &[], &[]), &mut cancel, &|_, _| {})
        .await
        .expect("request without a key");
    assert_eq!(unkeyed.prompt_cache_key, PromptCacheKey::NotSent);
    let _ = stop.send(());

    let bodies = bodies.lock().expect("bodies").clone();
    let keys: Vec<Option<&str>> = bodies
        .iter()
        .map(|body| {
            body.get("prompt_cache_key")
                .map(|key| key.as_str().expect("string key"))
        })
        .collect();
    let cut = "c".repeat(64);
    assert_eq!(
        keys,
        vec![Some(cut.as_str()), Some(cut.as_str()), None, None, None],
        "sent cut to 64 characters, refused once, then never sent again"
    );
    assert_eq!(
        notices.into_inner().expect("notices"),
        vec![(
            "NET-024",
            "The gateway does not support a prompt cache key. Requests are sent without it."
        )],
        "one notice, when the gateway first refuses the key"
    );
}

/// A 400 that does not name the key is the request's own fault: reported as is, not retried.
#[tokio::test]
async fn another_invalid_request_with_a_key_is_reported_without_a_retry() {
    let count = Arc::new(AtomicUsize::new(0));
    let (port, stop) = spawn_mock_http_server(true, {
        let count = Arc::clone(&count);
        move |_req, mut socket| {
            count.fetch_add(1, Ordering::SeqCst);
            async move {
                let error = json!({"error":{"type":"invalid_request_error","message":"Unknown parameter: 'foo'."}});
                write_response(&mut socket, "400 Bad Request", "application/json", &error.to_string()).await;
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
    let failure = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conversation"),
                ..request(&cfg, &[], &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect_err("invalid request");
    let _ = stop.send(());
    assert!(
        failure.error.to_string().contains("Unknown parameter"),
        "{}",
        failure.error
    );
    assert_eq!(count.load(Ordering::SeqCst), 1, "no retry");
    assert!(!client.cache_key_rejected(), "the key is still sent");
}
