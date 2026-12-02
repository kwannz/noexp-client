//! A loopback gateway for Rust integration tests. The client sends its actual HTTP request.
//! Each test binary uses a different subset of this shared fixture.
#![allow(dead_code)]
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

pub struct Request {
    /// The HTTP request line, e.g. `POST /v1/responses HTTP/1.1`.
    pub line: String,
    /// The JSON body, or `Value::Null` for a request without one.
    pub body: Value,
    pub has_bearer: bool,
    /// The `Authorization` header value, when the request carried one.
    pub authorization: Option<String>,
    /// Every header as sent, names lowercased, in order.
    pub headers: Vec<(String, String)>,
    /// The body as text (a form body, for instance); `body` holds it parsed when it is JSON.
    pub raw_body: String,
}

/// One queued HTTP answer.
pub struct Reply {
    pub status: &'static str,
    pub mime: &'static str,
    pub body: String,
}

/// A model directory (`GET /v1/models`) body listing `ids`, each entry in the exact shape the
/// NOEXP gateway sends: `id`, `object`, `created`, `owned_by`, `type`, `display_name` and nothing
/// else. The real directory carries no context window, limits or prices.
pub fn directory(ids: &[&str]) -> String {
    let data: Vec<Value> = ids
        .iter()
        .map(|id| {
            json!({
                "id": id, "object": "model", "created": 1_767_225_600, "owned_by": "noexp",
                "type": "model", "display_name": id,
            })
        })
        .collect();
    json!({ "object": "list", "data": data }).to_string()
}

fn default_directory() -> String {
    directory(&["gpt-6.1-terra"])
}

/// Read one complete HTTP request from the next connection.
pub async fn read(listener: &TcpListener) -> (TcpStream, Request) {
    let (socket, _) = listener.accept().await.expect("accept gateway connection");
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .await
        .expect("HTTP request line");
    let request_line = line.trim_end().to_owned();
    let mut length = None;
    let mut has_bearer = false;
    let mut authorization = None;
    let mut headers = Vec::new();
    loop {
        line.clear();
        assert_ne!(
            reader.read_line(&mut line).await.expect("HTTP header"),
            0,
            "truncated HTTP headers"
        );
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.trim_end().split_once(':').expect("HTTP header fields");
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().expect("body length"));
        }
        if name.eq_ignore_ascii_case("authorization") {
            has_bearer = value.trim_start().starts_with("Bearer ");
            authorization = Some(value.trim().to_owned());
        }
    }
    let raw_body = match length {
        Some(length) => {
            let mut bytes = vec![0; length];
            reader
                .read_exact(&mut bytes)
                .await
                .expect("complete HTTP body");
            String::from_utf8(bytes).expect("UTF-8 request body")
        }
        None => String::new(),
    };
    let is_form = headers.iter().any(|(name, value)| {
        name == "content-type" && value.starts_with("application/x-www-form-urlencoded")
    });
    let body = if raw_body.is_empty() || is_form {
        Value::Null
    } else {
        serde_json::from_str(&raw_body).expect("JSON request body")
    };
    (
        reader.into_inner(),
        Request {
            line: request_line,
            body,
            has_bearer,
            authorization,
            headers,
            raw_body,
        },
    )
}

/// Accept the next Responses request, answering model directory reads with the default model.
pub async fn accept(listener: &TcpListener) -> (TcpStream, Request) {
    accept_with(listener, &default_directory()).await
}

/// Accept the next Responses request, answering model directory reads with `directory`.
pub async fn accept_with(listener: &TcpListener, directory: &str) -> (TcpStream, Request) {
    loop {
        let (socket, request) = read(listener).await;
        if request.line == "GET /v1/models HTTP/1.1" {
            reply(socket, "200 OK", "application/json", directory).await;
            continue;
        }
        assert_eq!(request.line, "POST /v1/responses HTTP/1.1");
        assert!(
            request.body.is_object(),
            "Responses request carries a JSON body"
        );
        return (socket, request);
    }
}

/// Answer every request, whatever its path, with the next queued reply, and capture it.
pub fn queued(
    listener: TcpListener,
    replies: Vec<Reply>,
) -> (Arc<Mutex<Vec<Request>>>, tokio::task::JoinHandle<()>) {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&captured);
    let gateway = tokio::spawn(async move {
        for queued in replies {
            let (socket, request) = read(&listener).await;
            requests.lock().expect("capture request").push(request);
            reply(socket, queued.status, queued.mime, &queued.body).await;
        }
    });
    (captured, gateway)
}

pub async fn reply(mut socket: TcpStream, status: &str, mime: &str, body: &str) {
    let headers = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    socket
        .write_all(headers.as_bytes())
        .await
        .expect("HTTP response headers");
    socket
        .write_all(body.as_bytes())
        .await
        .expect("HTTP response body");
}

pub async fn serve(listener: &TcpListener, status: &str, mime: &str, body: &str) -> Request {
    let (socket, request) = accept(listener).await;
    reply(socket, status, mime, body).await;
    request
}

pub fn completed(id: &str, output: Value) -> String {
    let event = json!({
        "type": "response.completed",
        "response": {"id": id, "status": "completed", "output": output},
    });
    format!("data: {event}\n\n")
}

fn message_item(text: &str) -> Value {
    json!({"type":"message","id":"msg_assistant","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":text,"annotations":[]}]})
}

pub fn message(text: &str) -> Value {
    json!([message_item(text)])
}

/// Emit actual reasoning and text deltas, then reconcile them with the same ordered output items.
pub fn streamed(id: &str, reasoning: &str, chunks: &[&str], usage: Option<Value>) -> String {
    let mut frames = String::new();
    let mut items = Vec::new();
    if !reasoning.is_empty() {
        let delta = json!({"type":"response.reasoning_summary_text.delta","item_id":"rs","output_index":0,"summary_index":0,"delta":reasoning});
        frames.push_str(&format!("data: {delta}\n\n"));
        items.push(json!({"type":"reasoning","id":"rs","summary":[{"type":"summary_text","text":reasoning}]}));
    }
    for chunk in chunks {
        let delta = json!({"type":"response.output_text.delta","item_id":"msg_assistant","output_index":items.len(),"content_index":0,"delta":chunk});
        frames.push_str(&format!("data: {delta}\n\n"));
    }
    items.push(message_item(&chunks.concat()));
    let mut response = json!({"id":id,"status":"completed","output":items});
    if let Some(usage) = usage {
        response["usage"] = usage;
    }
    let event = json!({"type":"response.completed","response":response});
    frames.push_str(&format!("data: {event}\n\n"));
    frames
}

pub fn tool_call(call_id: &str, name: &str, arguments: &str) -> String {
    let item = json!({"type":"function_call","status":"completed","id":format!("fc_{call_id}"),
        "call_id":call_id,"name":name,"arguments":arguments});
    completed(&format!("resp_{call_id}"), json!([item]))
}

pub fn scripted(
    listener: TcpListener,
    replies: Vec<String>,
) -> (Arc<Mutex<Vec<Value>>>, tokio::task::JoinHandle<()>) {
    scripted_with(listener, default_directory(), replies)
}

/// Like [`scripted`], with model directory reads answered by `directory`.
pub fn scripted_with(
    listener: TcpListener,
    directory: String,
    replies: Vec<String>,
) -> (Arc<Mutex<Vec<Value>>>, tokio::task::JoinHandle<()>) {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&captured);
    let gateway = tokio::spawn(async move {
        for body in replies {
            let (socket, request) = accept_with(&listener, &directory).await;
            requests.lock().expect("capture request").push(request.body);
            reply(socket, "200 OK", "text/event-stream", &body).await;
        }
    });
    (captured, gateway)
}

/// Independently answer concurrent turns, retaining each connection until its handler completes.
pub fn routed<F, Fut>(
    listener: TcpListener,
    count: usize,
    respond: F,
) -> tokio::task::JoinHandle<()>
where
    F: Fn(Value, usize) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = String> + Send + 'static,
{
    tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        for index in 0..count {
            let (socket, request) = accept(&listener).await;
            let response = respond(request.body, index);
            connections.spawn(async move {
                reply(socket, "200 OK", "text/event-stream", &response.await).await;
            });
        }
        while let Some(result) = connections.join_next().await {
            result.expect("serve concurrent Responses turn");
        }
    })
}
