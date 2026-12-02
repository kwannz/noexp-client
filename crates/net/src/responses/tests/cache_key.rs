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
    assert!(
        !client.cache_key_rejected(&format!("http://127.0.0.1:{port}/v1"), &cfg.api_key),
        "the key is still sent"
    );
}

/// The refusal belongs to the gateway account that sent it: after the user saves another API
/// key, requests carry the key again, and are recorded as sent, not as refused. The refusal
/// names the key only in `error.param`, as proxies that pass upstream errors through do.
#[tokio::test]
async fn a_refusal_under_one_api_key_does_not_stop_the_key_under_another() {
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let (port, stop) = spawn_mock_http_server(true, {
        let bodies = Arc::clone(&bodies);
        move |req, mut socket| {
            let bodies = Arc::clone(&bodies);
            async move {
                let body: Value = serde_json::from_str(&req.body).expect("request JSON");
                bodies.lock().expect("capture").push(body.clone());
                let refused_account = req
                    .headers
                    .get("authorization")
                    .is_some_and(|auth| auth == "Bearer key-a");
                if refused_account && body.get("prompt_cache_key").is_some() {
                    let error = json!({"error":{"type":"invalid_request_error",
                        "param":"prompt_cache_key","message":"Unrecognized request argument supplied"}});
                    write_response(&mut socket, "400 Bad Request", "application/json", &error.to_string()).await;
                    return;
                }
                let event = json!({"type":"response.completed","response":{"id":"r","status":"completed",
                    "output":gateway::message("ok"),
                    "usage":{"input_tokens":9,"output_tokens":1,"total_tokens":10}}});
                write_response(&mut socket, "200 OK", "text/event-stream", &format!("data: {event}\n\n")).await;
            }
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("local model endpoint");
    let account_a = GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        api_key: "key-a".into(),
        ..Default::default()
    };
    let account_b = GlobalConfig {
        api_key: "key-b".into(),
        ..account_a.clone()
    };
    let (_source, mut cancel) = watch::channel(false);
    let keyed = |config| ModelStreamRequest {
        prompt_cache_key: Some("conversation"),
        ..request(config, &[], &[])
    };

    let refused = client
        .stream_turn(keyed(&account_a), &mut cancel, &|_, _| {})
        .await
        .expect("resent without the key");
    assert_eq!(refused.prompt_cache_key, PromptCacheKey::Rejected);
    let other = client
        .stream_turn(keyed(&account_b), &mut cancel, &|_, _| {})
        .await
        .expect("request under the other key");
    assert_eq!(other.prompt_cache_key, PromptCacheKey::Sent);
    let again = client
        .stream_turn(keyed(&account_a), &mut cancel, &|_, _| {})
        .await
        .expect("request under the refused key");
    assert_eq!(again.prompt_cache_key, PromptCacheKey::Rejected);
    let _ = stop.send(());

    let keys: Vec<bool> = bodies
        .lock()
        .expect("bodies")
        .iter()
        .map(|body| body.get("prompt_cache_key").is_some())
        .collect();
    assert_eq!(keys, vec![true, false, true, false]);
}

/// The default transport: over the Responses WebSocket the refusal arrives as an in-band
/// `error` event that names the key only in `error.param`. The request is sent again over a
/// fresh connection with its full input, no `previous_response_id` and no key, and the next
/// request chains from that reply without the key.
#[tokio::test]
async fn a_websocket_refusal_named_by_param_resends_the_full_input_without_the_key() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let address = listener.local_addr().expect("address");
    let client = HttpModelClient::for_loopback(address).expect("explicit loopback");
    let server = tokio::spawn(async move {
        http::serve_initial_directory(&listener).await;
        let mut requests = Vec::new();
        // First connection: one reply, then the refusal; second: the resend and the next turn.
        for (connection, steps) in [(0, 2), (1, 2)] {
            let (tcp, _) = listener.accept().await.expect("upgrade connection");
            let mut socket = tokio_tungstenite::accept_async(tcp)
                .await
                .expect("real WebSocket upgrade");
            for step in 0..steps {
                let frame = socket
                    .next()
                    .await
                    .expect("create")
                    .expect("text frame")
                    .into_text()
                    .expect("json");
                requests.push(serde_json::from_str::<Value>(&frame).expect("create request"));
                let event = if (connection, step) == (0, 1) {
                    json!({"type":"error","status":400,"error":{"type":"invalid_request_error",
                        "param":"prompt_cache_key","message":"Unrecognized request argument supplied"}})
                } else {
                    let id = format!("resp_{}", requests.len());
                    json!({"type":"response.completed","response":{"id":id,"status":"completed",
                        "output":[{"type":"message","content":[{"type":"output_text","text":"ok"}]}],
                        "usage":{"input_tokens":9,"output_tokens":1,"total_tokens":10}}})
                };
                socket
                    .send(Message::Text(event.to_string().into()))
                    .await
                    .expect("send event");
            }
        }
        requests
    });
    let cfg = GlobalConfig::default();
    assert_eq!(cfg.gateway_transport, GatewayTransport::Websocket);
    let notices = Mutex::new(Vec::new());
    let on_notice = |code: &'static str, _text: &'static str| {
        notices.lock().expect("notices").push(code);
    };
    let (_source, mut cancel) = watch::channel(false);
    let mut history = vec![json!({"role":"user","content":"first"})];
    let mut statuses = Vec::new();
    for turn in 0..3 {
        let output = client
            .stream_turn(
                ModelStreamRequest {
                    prompt_cache_key: Some("conversation"),
                    on_notice: Some(&on_notice),
                    ..request(&cfg, &history, &[])
                },
                &mut cancel,
                &|_, _| {},
            )
            .await
            .unwrap_or_else(|error| panic!("turn {turn}: {}", error.error));
        assert_eq!(output.content, "ok");
        statuses.push(output.prompt_cache_key);
        history.extend(output.responses_output);
        history.push(json!({"role":"user","content":format!("turn {turn}")}));
    }
    let requests = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("four creates over two connections")
        .expect("server");
    assert_eq!(
        statuses,
        vec![
            PromptCacheKey::Sent,
            PromptCacheKey::Rejected,
            PromptCacheKey::Rejected
        ]
    );
    assert_eq!(*notices.lock().expect("notices"), ["NET-024"]);
    let keys: Vec<bool> = requests
        .iter()
        .map(|create| create.get("prompt_cache_key").is_some())
        .collect();
    assert_eq!(keys, vec![true, true, false, false]);
    assert_eq!(requests[1]["previous_response_id"], "resp_1");
    assert!(
        requests[2].get("previous_response_id").is_none(),
        "the resend opens a new connection and carries the full input"
    );
    assert_eq!(requests[2]["input"].as_array().map(Vec::len), Some(3));
    assert_eq!(requests[3]["previous_response_id"], "resp_3");
}
