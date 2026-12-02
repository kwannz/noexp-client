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
