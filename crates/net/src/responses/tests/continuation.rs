// OUT-CONT-01: a reply cut off by the gateway's output limit continues automatically and
// is delivered as one reply; other incomplete reasons still fail.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::http::{gateway, spawn_mock_http_server, write_response};
use super::request;
use crate::HttpModelClient;
use kernel::{GlobalConfig, ModelClient, ModelStreamRequest};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

fn message(id: &str, text: &str) -> Value {
    json!({"id":id,"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":text,"annotations":[]}]})
}

async fn reply(
    socket: &mut tokio::net::TcpStream,
    id: &str,
    text: &str,
    status: &str,
    reason: Option<&str>,
    usage: [u32; 3],
) {
    let mut done = json!({"id":format!("resp_{id}"),"status":status,"output":[message(id, text)],
        "usage":{"input_tokens":usage[0],"output_tokens":usage[1],"total_tokens":usage[2]}});
    if let Some(reason) = reason {
        done["incomplete_details"] = json!({"reason": reason});
    }
    let terminal = if status == "completed" {
        "response.completed"
    } else {
        "response.incomplete"
    };
    let events = [
        json!({"type":"response.created","response":{"id":format!("resp_{id}"),"status":"in_progress"}}),
        json!({"type":"response.output_text.delta","item_id":id,"output_index":0,"content_index":0,"delta":text}),
        json!({"type":terminal,"response":done}),
    ];
    let wire: String = events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wire.len());
    socket.write_all(head.as_bytes()).await.expect("head");
    socket.write_all(wire.as_bytes()).await.expect("events");
}

fn http_config() -> GlobalConfig {
    GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    }
}

#[tokio::test]
async fn output_limit_continues_into_one_reply_with_summed_usage_and_a_visible_notice() {
    let received = Arc::new(Mutex::new(Vec::<Value>::new()));
    let store = Arc::clone(&received);
    let (port, shutdown) = spawn_mock_http_server(false, move |req, mut socket| {
        let store = Arc::clone(&store);
        async move {
            if req.method == "GET" && req.path == "/v1/models" {
                let directory = gateway::directory(&[kernel::DEFAULT_MODEL_ID, "gpt-6-luna"]);
                write_response(&mut socket, "200 OK", "application/json", &directory).await;
                return;
            }
            let body: Value = serde_json::from_str(&req.body).expect("request JSON");
            let round = {
                let mut seen = store.lock().expect("capture");
                seen.push(body);
                seen.len()
            };
            if round == 1 {
                reply(
                    &mut socket,
                    "m1",
                    "<html><body>Part",
                    "incomplete",
                    Some("max_output_tokens"),
                    [10, 5, 15],
                )
                .await;
            } else {
                reply(
                    &mut socket,
                    "m2",
                    " one</body></html>",
                    "completed",
                    None,
                    [20, 6, 26],
                )
                .await;
            }
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = http_config();
    let input = [json!({"role":"user","content":[{"type":"input_text","text":"Build a game"}]})];
    let notices = Mutex::new(Vec::new());
    let on_notice = |code: &'static str, text: &'static str| {
        notices.lock().expect("notices").push((code, text))
    };
    let shown = Mutex::new(String::new());
    let (_tx, mut rx) = watch::channel(false);
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        client.stream_turn(
            // A non-default directory model: the continuation must name the run's model, not Terra.
            ModelStreamRequest {
                on_notice: Some(&on_notice),
                model: "gpt-6-luna",
                ..request(&cfg, &input, &[])
            },
            &mut rx,
            &|_, text| shown.lock().expect("shown").push_str(text),
        ),
    )
    .await
    .expect("concludes")
    .expect("continued reply");

    assert_eq!(result.content, "<html><body>Part one</body></html>");
    assert_eq!(
        shown.into_inner().expect("shown"),
        "<html><body>Part one</body></html>"
    );
    assert_eq!(
        (
            result.reported_usage.prompt_tokens,
            result.reported_usage.completion_tokens,
            result.reported_usage.total_tokens
        ),
        (Some(30), Some(11), Some(41))
    );
    assert_eq!(
        result
            .request_usages
            .iter()
            .map(|usage| usage.total_tokens)
            .collect::<Vec<_>>(),
        [Some(15), Some(26)],
        "each request keeps its own usage; the last one measures the context (CTX-ACCT-01)"
    );
    assert_eq!(
        notices
            .into_inner()
            .expect("notices")
            .iter()
            .filter(|(code, _)| *code == "NET-017")
            .count(),
        1
    );

    let captured = received.lock().expect("requests");
    assert_eq!(captured.len(), 2, "exactly one continuation request");
    assert_eq!(captured[0]["model"], "gpt-6-luna");
    assert_eq!(
        captured[1]["model"], "gpt-6-luna",
        "the continuation carries the run's model"
    );
    let second = captured[1]["input"].as_array().expect("continuation input");
    assert_eq!(
        second[0], input[0],
        "the original input is sent again unchanged"
    );
    assert_eq!(
        second[1]["content"][0]["text"], "<html><body>Part",
        "the cut-off output is replayed"
    );
    assert_eq!(second.last().expect("continue")["role"], "user");
    shutdown.send(()).expect("stop peer");
}

#[tokio::test]
async fn output_limit_stops_after_three_continuations_and_keeps_all_text() {
    let count = Arc::new(Mutex::new(0usize));
    let seen = Arc::clone(&count);
    let (port, shutdown) = spawn_mock_http_server(true, move |_req, mut socket| {
        let seen = Arc::clone(&seen);
        async move {
            let n = {
                let mut n = seen.lock().expect("count");
                *n += 1;
                *n
            };
            reply(
                &mut socket,
                &format!("m{n}"),
                &format!("[{n}]"),
                "incomplete",
                Some("max_output_tokens"),
                [1, 1, 2],
            )
            .await;
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = http_config();
    let input = [json!({"role":"user","content":[{"type":"input_text","text":"Endless"}]})];
    let (_tx, mut rx) = watch::channel(false);
    let error = tokio::time::timeout(
        Duration::from_secs(5),
        client.stream_turn(request(&cfg, &input, &[]), &mut rx, &|_, _| {}),
    )
    .await
    .expect("concludes")
    .expect_err("still incomplete is reported");
    assert_eq!(
        *count.lock().expect("count"),
        4,
        "one request plus three continuations"
    );
    assert_eq!(error.partial_content, "[1][2][3][4]");
    assert_eq!(error.error.code(), "NET-017");
    shutdown.send(()).expect("stop peer");
}

#[tokio::test]
async fn other_incomplete_reasons_fail_without_continuing() {
    let count = Arc::new(Mutex::new(0usize));
    let seen = Arc::clone(&count);
    let (port, shutdown) = spawn_mock_http_server(true, move |_req, mut socket| {
        let seen = Arc::clone(&seen);
        async move {
            *seen.lock().expect("count") += 1;
            reply(
                &mut socket,
                "m1",
                "partial",
                "incomplete",
                Some("content_filter"),
                [1, 1, 2],
            )
            .await;
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = http_config();
    let input = [json!({"role":"user","content":[{"type":"input_text","text":"Filtered"}]})];
    let (_tx, mut rx) = watch::channel(false);
    let error = tokio::time::timeout(
        Duration::from_secs(5),
        client.stream_turn(request(&cfg, &input, &[]), &mut rx, &|_, _| {}),
    )
    .await
    .expect("concludes")
    .expect_err("filtered reply fails");
    assert_eq!(*count.lock().expect("count"), 1);
    assert_eq!(error.partial_content, "partial");
    assert!(error.error.to_string().contains("content_filter"));
    shutdown.send(()).expect("stop peer");
}

#[tokio::test]
async fn a_continuation_stays_on_the_requested_member_model() {
    let received = Arc::new(Mutex::new(Vec::<Value>::new()));
    let store = Arc::clone(&received);
    let (port, shutdown) = spawn_mock_http_server(false, move |req, mut socket| {
        let store = Arc::clone(&store);
        async move {
            if req.path == "/v1/models" {
                let directory = r#"{"data":[{"id":"gpt-6.1-terra"},{"id":"gpt-6-luna"}]}"#;
                return super::http::write_response(
                    &mut socket,
                    "200 OK",
                    "application/json",
                    directory,
                )
                .await;
            }
            let body: Value = serde_json::from_str(&req.body).expect("request JSON");
            let round = {
                let mut seen = store.lock().expect("capture");
                seen.push(body);
                seen.len()
            };
            if round == 1 {
                reply(
                    &mut socket,
                    "m1",
                    "Part",
                    "incomplete",
                    Some("max_output_tokens"),
                    [10, 5, 15],
                )
                .await;
            } else {
                reply(&mut socket, "m2", " two", "completed", None, [20, 6, 26]).await;
            }
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = http_config();
    let input = [json!({"role":"user","content":[{"type":"input_text","text":"Explain"}]})];
    let (_tx, mut rx) = watch::channel(false);
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        client.stream_turn(
            ModelStreamRequest {
                model: "gpt-6-luna",
                ..request(&cfg, &input, &[])
            },
            &mut rx,
            &|_, _| {},
        ),
    )
    .await
    .expect("concludes")
    .expect("continued reply");
    assert_eq!(result.content, "Part two");
    let models: Vec<String> = received
        .lock()
        .expect("capture")
        .iter()
        .map(|body| body["model"].as_str().expect("model").to_owned())
        .collect();
    assert_eq!(
        models,
        ["gpt-6-luna", "gpt-6-luna"],
        "the continuation keeps the member's model"
    );
    shutdown.send(()).expect("stop");
}

#[tokio::test]
async fn websocket_previous_response_id_is_not_reused_across_a_model_switch() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let schedule = [
        kernel::DEFAULT_MODEL_ID,
        "gpt-6-luna",
        "gpt-6-luna",
        kernel::DEFAULT_MODEL_ID,
        kernel::DEFAULT_MODEL_ID,
    ];
    let steps = schedule.len();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let address = listener.local_addr().expect("address");
    let client = HttpModelClient::for_loopback(address).expect("loopback");
    let server = tokio::spawn(async move {
        let (mut dir_sock, _) = listener.accept().await.expect("directory");
        let dir_req = super::http::read_http_request(&mut dir_sock)
            .await
            .expect("directory req");
        assert_eq!(dir_req.path, "/v1/models");
        let directory = gateway::directory(&[kernel::DEFAULT_MODEL_ID, "gpt-6-luna"]);
        write_response(&mut dir_sock, "200 OK", "application/json", &directory).await;

        let (tcp, _) = listener.accept().await.expect("ws upgrade");
        let mut socket = tokio_tungstenite::accept_async(tcp)
            .await
            .expect("accept ws");
        let mut creates = Vec::new();
        for idx in 0..steps {
            let raw = socket
                .next()
                .await
                .expect("frame")
                .expect("text")
                .into_text()
                .expect("utf8");
            creates.push(serde_json::from_str::<Value>(&raw).expect("create json"));
            let id = format!("resp_{idx}");
            let event = json!({
                "type": "response.completed",
                "response": {
                    "id": id,
                    "status": "completed",
                    "output": [message(&format!("m_{idx}"), &format!("ans_{idx}"))],
                    "usage": {"input_tokens": 10, "output_tokens": 2, "total_tokens": 12}
                }
            });
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .expect("send completed");
        }
        creates
    });

    let cfg = GlobalConfig::default();
    let (_tx, mut cancel) = watch::channel(false);
    let mut history = Vec::new();
    let mut expected_full_lens = Vec::new();
    for (idx, model) in schedule.iter().copied().enumerate() {
        history.push(json!({"role": "user", "content": format!("turn-{idx}")}));
        expected_full_lens.push(history.len());
        let output = client
            .stream_turn(
                ModelStreamRequest {
                    model,
                    ..request(&cfg, &history, &[])
                },
                &mut cancel,
                &|_, _| {},
            )
            .await
            .expect("ws turn");
        assert_eq!(output.content, format!("ans_{idx}"));
        history.extend(output.responses_output);
    }

    let creates = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("server done")
        .expect("join server");
    assert_eq!(creates.len(), steps);
    for idx in 0..steps {
        assert_eq!(creates[idx]["model"], schedule[idx]);
        let same_model_as_prev = idx > 0 && schedule[idx] == schedule[idx - 1];
        if same_model_as_prev {
            assert_eq!(
                creates[idx]["previous_response_id"],
                format!("resp_{}", idx - 1),
                "step {idx}: matching model must chain previous_response_id"
            );
            assert_eq!(
                creates[idx]["input"].as_array().map(Vec::len),
                Some(1),
                "step {idx}: matching model sends only the appended delta"
            );
        } else {
            assert!(
                creates[idx].get("previous_response_id").is_none(),
                "step {idx}: switching model ({} -> {}) must NOT reuse previous_response_id",
                if idx == 0 {
                    "<initial>"
                } else {
                    schedule[idx - 1]
                },
                schedule[idx]
            );
            assert_eq!(
                creates[idx]["input"].as_array().map(Vec::len),
                Some(expected_full_lens[idx]),
                "step {idx}: switching model must resend the full input prefix"
            );
        }
    }
}

#[tokio::test]
async fn continuation_accumulates_silent_context_overflow_across_all_attempts() {
    use std::collections::VecDeque;

    let mut sequences: Vec<Vec<bool>> = Vec::new();
    for len in 2..=3 {
        for mask in 0..(1usize << len) {
            let seq: Vec<bool> = (0..len).map(|bit| ((mask >> bit) & 1) == 1).collect();
            sequences.push(seq);
        }
    }

    let queue: Arc<Mutex<VecDeque<(bool, bool)>>> = Arc::new(Mutex::new(VecDeque::new()));
    for seq in &sequences {
        for (idx, &overflows) in seq.iter().enumerate() {
            let is_last = idx + 1 == seq.len();
            queue.lock().expect("queue").push_back((overflows, is_last));
        }
    }

    let queue_srv = Arc::clone(&queue);
    let (port, shutdown) = spawn_mock_http_server(true, move |_req, mut socket| {
        let queue_srv = Arc::clone(&queue_srv);
        async move {
            let (overflows, is_last) = queue_srv
                .lock()
                .expect("queue")
                .pop_front()
                .expect("scheduled attempt");
            let input_tokens = if overflows { 1_100_000 } else { 100_000 };
            if is_last {
                reply(
                    &mut socket,
                    "done",
                    " tail",
                    "completed",
                    None,
                    [input_tokens, 5, input_tokens + 5],
                )
                .await;
            } else {
                reply(
                    &mut socket,
                    "part",
                    "head",
                    "incomplete",
                    Some("max_output_tokens"),
                    [input_tokens, 5, input_tokens + 5],
                )
                .await;
            }
        }
    })
    .await;

    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    let cfg = http_config();
    let input = [json!({"role": "user", "content": [{"type": "input_text", "text": "Continue"}]})];
    let (_tx, mut rx) = watch::channel(false);

    for seq in &sequences {
        let output = client
            .stream_turn(request(&cfg, &input, &[]), &mut rx, &|_, _| {})
            .await
            .expect("continued output");
        let expected_overflow = seq.iter().copied().any(std::convert::identity);
        assert_eq!(
            output.context_overflow, expected_overflow,
            "silent overflow sequence {seq:?} must accumulate via |= across continuations"
        );
    }
    shutdown.send(()).expect("stop");
}

#[path = "pe10_continuation.rs"]
mod pe10;
