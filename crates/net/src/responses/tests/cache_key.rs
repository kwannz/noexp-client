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

#[tokio::test]
async fn websocket_validates_prompt_cache_key_and_isolates_auxiliary_lane_from_conversation_turns()
{
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let address = listener.local_addr().expect("address");
    let origin = format!("http://{address}/v1");
    let client = HttpModelClient::for_loopback(address).expect("explicit loopback");

    let recorded: Arc<Mutex<Vec<(usize, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_srv = Arc::clone(&recorded);
    let seq = Arc::new(AtomicUsize::new(0));
    let conn_counter = Arc::new(AtomicUsize::new(0));
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        http::serve_initial_directory(&listener).await;
        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                accepted = listener.accept() => {
                    let Ok((tcp, _)) = accepted else { break; };
                    let conn_id = conn_counter.fetch_add(1, Ordering::SeqCst);
                    let recorded_conn = Arc::clone(&recorded_srv);
                    let seq_conn = Arc::clone(&seq);
                    tokio::spawn(async move {
                        let Ok(mut socket) = tokio_tungstenite::accept_async(tcp).await else {
                            return;
                        };
                        while let Some(Ok(Message::Text(raw))) = socket.next().await {
                            let create: Value = serde_json::from_str(&raw).expect("create json");
                            let idx = seq_conn.fetch_add(1, Ordering::SeqCst) + 1;
                            recorded_conn.lock().expect("record").push((conn_id, create));
                            let event = json!({
                                "type": "response.completed",
                                "response": {
                                    "id": format!("resp_{idx}"),
                                    "status": "completed",
                                    "output": [{"type": "message", "content": [{"type": "output_text", "text": format!("ok_{idx}")}]}],
                                    "usage": {"input_tokens": 8, "output_tokens": 1, "total_tokens": 9}
                                }
                            });
                            if socket.send(Message::Text(event.to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        }
    });

    let cfg = GlobalConfig::default();
    let (_source, mut cancel) = watch::channel(false);

    // 1. Keyed main conversation turn 1 (`conv-alpha`), interleaved with an auxiliary request
    //    sharing the exact same cancellation channel, followed by `conv-alpha` turn 2.
    let mut alpha_history = vec![json!({"role": "user", "content": "alpha-1"})];
    let out1 = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-alpha"),
                ..request(&cfg, &alpha_history, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("alpha turn 1");
    alpha_history.extend(out1.responses_output);

    let mut aux_cancel = cancel.clone();
    let aux_out = client
        .stream_turn(
            ModelStreamRequest::auxiliary(&cfg, "Summarize conversation", "alpha-1"),
            &mut aux_cancel,
            &|_, _| {},
        )
        .await
        .expect("auxiliary turn");
    assert_eq!(aux_out.content, "ok_2");

    alpha_history.push(json!({"role": "user", "content": "alpha-2"}));
    let out2 = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-alpha"),
                ..request(&cfg, &alpha_history, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("alpha turn 2");
    alpha_history.extend(out2.responses_output);

    // 2. Switching `prompt_cache_key` to `conv-beta` on the same channel must NOT reuse `conv-alpha`'s previous_response_id.
    alpha_history.push(json!({"role": "user", "content": "beta-1"}));
    let out3 = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-beta"),
                ..request(&cfg, &alpha_history, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("beta turn 1");
    alpha_history.extend(out3.responses_output);

    // 3. If `prompt_cache_key` becomes rejected for this account out-of-band (so `body.prompt_cache_key`
    //    flips from `Some("conv-beta")` to `None` on the same `conv-beta` lane), `Previous` must NOT be reused!
    client.reject_cache_key(&origin, &cfg.api_key);
    alpha_history.push(json!({"role": "user", "content": "beta-2-after-reject"}));
    let _out4 = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-beta"),
                ..request(&cfg, &alpha_history, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("beta turn 2 after reject");

    // 4. Unkeyed turn (`prompt_cache_key: None`) interleaved with `auxiliary` on a shared channel
    //    must ALSO preserve the unkeyed turn's continuation state!
    let (_sub_source, mut sub_cancel) = watch::channel(false);
    let mut sub_history = vec![json!({"role": "user", "content": "sub-1"})];
    let sub1 = client
        .stream_turn(
            request(&cfg, &sub_history, &[]),
            &mut sub_cancel,
            &|_, _| {},
        )
        .await
        .expect("sub turn 1");
    sub_history.extend(sub1.responses_output);

    let mut sub_aux_cancel = sub_cancel.clone();
    client
        .stream_turn(
            ModelStreamRequest::auxiliary(&cfg, "Title", "sub-1"),
            &mut sub_aux_cancel,
            &|_, _| {},
        )
        .await
        .expect("sub aux");

    sub_history.push(json!({"role": "user", "content": "sub-2"}));
    client
        .stream_turn(
            request(&cfg, &sub_history, &[]),
            &mut sub_cancel,
            &|_, _| {},
        )
        .await
        .expect("sub turn 2");

    let _ = stop_tx.send(());
    let seen = recorded.lock().expect("recorded").clone();
    assert_eq!(seen.len(), 8);

    // Request 0 (`conv-alpha` #1) and Request 2 (`conv-alpha` #2) share one lane and chain `resp_1`,
    // whereas Request 1 (`auxiliary`) uses an isolated connection and never clobbers `resp_1`.
    assert_ne!(
        seen[0].0, seen[1].0,
        "auxiliary request must use an isolated WebSocket lane"
    );
    assert_eq!(seen[0].0, seen[2].0, "main conversation keeps its own lane");
    assert!(seen[1].1.get("previous_response_id").is_none());
    assert_eq!(
        seen[2].1["previous_response_id"], "resp_1",
        "main conversation turn 2 must still chain from turn 1 after auxiliary call"
    );

    // Request 3 (`conv-beta` #1) must NOT reuse `conv-alpha`'s `resp_3`.
    assert!(
        seen[3].1.get("previous_response_id").is_none(),
        "switching prompt_cache_key must not reuse previous_response_id"
    );

    // Request 4 (`conv-beta` #2 after cache key rejection) has wire `prompt_cache_key == None` vs
    // `Previous` having `Some("conv-beta")`, so it must NOT reuse `resp_4`!
    assert!(seen[4].1.get("prompt_cache_key").is_none());
    assert!(
        seen[4].1.get("previous_response_id").is_none(),
        "Previous must validate wire prompt_cache_key matches before reusing previous_response_id"
    );

    // Request 5 (`sub` #1), Request 6 (`sub` aux), Request 7 (`sub` #2): unkeyed turn is also isolated from auxiliary!
    assert_ne!(seen[5].0, seen[6].0);
    assert_eq!(seen[5].0, seen[7].0);
    assert_eq!(seen[7].1["previous_response_id"], "resp_6");
}

#[tokio::test]
async fn free_text_mentioning_prompt_cache_key_never_triggers_false_positive_rejection() {
    let mut non_cache_failures: Vec<(&'static str, &'static str, String)> = vec![
        (
            "400 Bad Request",
            "text/plain",
            "Bad request echoing field prompt_cache_key in raw body".into(),
        ),
        (
            "400 Bad Request",
            "application/json",
            json!({
                "error": {
                    "type": "invalid_request_error",
                    "message": "Invalid input: user text mentioned prompt_cache_key in paragraph 2"
                }
            })
            .to_string(),
        ),
        (
            "400 Bad Request",
            "application/json",
            json!({
                "error": {
                    "type": "invalid_request_error",
                    "param": "input[0].content",
                    "message": "Unsupported parameter: 'prompt_cache_key' quoted inside content"
                }
            })
            .to_string(),
        ),
        (
            "400 Bad Request",
            "application/json",
            json!({
                "error": {
                    "type": "invalid_request_error",
                    "param": "prompt_cache_key_extra",
                    "message": "Unknown parameter: 'prompt_cache_key_extra'"
                }
            })
            .to_string(),
        ),
        (
            "401 Unauthorized",
            "application/json",
            json!({
                "error": {
                    "type": "authentication_error",
                    "param": "prompt_cache_key",
                    "message": "Invalid API key on request with prompt_cache_key"
                }
            })
            .to_string(),
        ),
        (
            "200 OK",
            "text/event-stream",
            format!(
                "data: {}\n\n",
                json!({
                    "type": "error",
                    "status": 400,
                    "error": {
                        "type": "invalid_request_error",
                        "param": "tools[0].description",
                        "message": "Tool description mentioning prompt_cache_key is malformed"
                    }
                })
            ),
        ),
    ];

    // Deterministic randomized property sweep over 32 error payloads embedding `prompt_cache_key`
    // in free-text messages while naming unrelated or absent `param` values.
    let mut rng_state: u64 = 0x9e37_79b9_7f4a_7c15;
    let params = [
        None,
        Some("input"),
        Some("tools"),
        Some("model"),
        Some("instructions"),
    ];
    for i in 0..32usize {
        rng_state ^= rng_state << 13;
        rng_state ^= rng_state >> 7;
        rng_state ^= rng_state << 17;
        let param = params[(rng_state as usize) % params.len()];
        let prefix = format!("fuzz-{i}-{:x}", rng_state & 0xffff);
        let msg = format!("{prefix} prompt_cache_key rejected text in user payload");
        let err_obj = match param {
            Some(p) => json!({"type": "invalid_request_error", "param": p, "message": msg}),
            None => json!({"type": "invalid_request_error", "param": Value::Null, "message": msg}),
        };
        non_cache_failures.push((
            "400 Bad Request",
            "application/json",
            json!({"error": err_obj}).to_string(),
        ));
    }

    let total_false_positives = non_cache_failures.len();
    // Append one valid reply to confirm `prompt_cache_key` is still sent, then one Pydantic `loc`
    // structured parameter rejection + its automatic retry to verify structured rejection works!
    let mut replies = non_cache_failures;
    let ok_sse = format!(
        "data: {}\n\n",
        json!({
            "type": "response.completed",
            "response": {
                "id": "r_ok",
                "status": "completed",
                "output": gateway::message("ok"),
                "usage": {"input_tokens": 10, "output_tokens": 2, "total_tokens": 12}
            }
        })
    );
    replies.push(("200 OK", "text/event-stream", ok_sse.clone()));
    replies.push((
        "422 Unprocessable Entity",
        "application/json",
        json!({
            "detail": [{
                "type": "extra_forbidden",
                "loc": ["body", "prompt_cache_key"],
                "msg": "Extra inputs are not permitted"
            }]
        })
        .to_string(),
    ));
    replies.push(("200 OK", "text/event-stream", ok_sse));

    let replies = Arc::new(replies);
    let cursor = Arc::new(AtomicUsize::new(0));
    let seen_keys = Arc::new(Mutex::new(Vec::<bool>::new()));
    let (port, stop) = spawn_mock_http_server(true, {
        let replies = Arc::clone(&replies);
        let cursor = Arc::clone(&cursor);
        let seen_keys = Arc::clone(&seen_keys);
        move |req, mut socket| {
            let idx = cursor.fetch_add(1, Ordering::SeqCst);
            let body: Value = serde_json::from_str(&req.body).expect("request JSON");
            seen_keys
                .lock()
                .expect("keys")
                .push(body.get("prompt_cache_key").is_some());
            let (status, mime, payload) = replies[idx].clone();
            async move {
                write_response(&mut socket, status, mime, &payload).await;
            }
        }
    })
    .await;

    let origin = format!("http://127.0.0.1:{port}/v1");
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("local model endpoint");
    let cfg = GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        api_key: "key-structured".into(),
        ..Default::default()
    };
    let (_source, mut cancel) = watch::channel(false);

    for i in 0..total_false_positives {
        let before = cursor.load(Ordering::SeqCst);
        let res = client
            .stream_turn(
                ModelStreamRequest {
                    prompt_cache_key: Some("conv-structured"),
                    ..request(&cfg, &[], &[])
                },
                &mut cancel,
                &|_, _| {},
            )
            .await;
        assert!(
            res.is_err(),
            "case {i} must return an error without retrying"
        );
        assert_eq!(
            cursor.load(Ordering::SeqCst) - before,
            1,
            "case {i} must NOT trigger a NET-024 retry"
        );
        assert!(
            !client.cache_key_rejected(&origin, &cfg.api_key),
            "case {i} must NOT mark prompt_cache_key rejected for the account"
        );
    }

    let still_sent = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-structured"),
                ..request(&cfg, &[], &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("subsequent valid turn");
    assert_eq!(still_sent.prompt_cache_key, PromptCacheKey::Sent);

    let structured_refused = client
        .stream_turn(
            ModelStreamRequest {
                prompt_cache_key: Some("conv-structured"),
                ..request(&cfg, &[], &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("structured parameter refusal retries without prompt_cache_key");
    assert_eq!(
        structured_refused.prompt_cache_key,
        PromptCacheKey::Rejected
    );
    assert!(client.cache_key_rejected(&origin, &cfg.api_key));

    let _ = stop.send(());
    let keys = seen_keys.lock().expect("keys").clone();
    assert_eq!(keys.len(), total_false_positives + 3);
    assert!(keys[..=total_false_positives + 1].iter().all(|&sent| sent));
    assert!(!keys[total_false_positives + 2]);
}
