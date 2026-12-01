//! A loopback gateway for Rust integration tests. The client sends its actual HTTP request.
use std::sync::{Arc, Mutex};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

pub struct Request {
    pub body: Value,
    pub has_bearer: bool,
}

pub async fn accept(listener: &TcpListener) -> (TcpStream, Request) {
    let mut reader = loop {
        let (socket, _) = listener.accept().await.expect("accept gateway connection");
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("HTTP request line");
        if line.trim_end() == "GET /v1/models HTTP/1.1" {
            while line != "\r\n" {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.expect("directory headers"), 0);
            }
            let data = r#"{"data":[{"id":"gpt-6.1-terra"}]}"#;
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len());
            reader.get_mut().write_all(reply.as_bytes()).await.expect("directory response");
            continue;
        }
        assert_eq!(line.trim_end(), "POST /v1/responses HTTP/1.1");
        break reader;
    };
    let mut line = String::new();
    let mut length = None;
    let mut has_bearer = false;
    loop {
        line.clear();
        reader.read_line(&mut line).await.expect("HTTP header");
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.trim_end().split_once(':').expect("HTTP header fields");
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().expect("body length"));
        }
        if name.eq_ignore_ascii_case("authorization") {
            has_bearer = value.trim_start().starts_with("Bearer ");
        }
    }
    let mut bytes = vec![0; length.expect("JSON content length")];
    reader.read_exact(&mut bytes).await.expect("complete HTTP body");
    let request = Request {
        body: serde_json::from_slice(&bytes).expect("Responses JSON"),
        has_bearer,
    };
    (reader.into_inner(), request)
}

pub async fn reply(mut socket: TcpStream, status: &str, mime: &str, body: &str) {
    let headers = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    socket.write_all(headers.as_bytes()).await.expect("HTTP response headers");
    socket.write_all(body.as_bytes()).await.expect("HTTP response body");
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
    if let Some(usage) = usage { response["usage"] = usage; }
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
    let captured = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&captured);
    let gateway = tokio::spawn(async move {
        for body in replies {
            let (socket, request) = accept(&listener).await;
            requests.lock().expect("capture request").push(request.body);
            reply(socket, "200 OK", "text/event-stream", &body).await;
        }
    });
    (captured, gateway)
}

/// Independently answer concurrent turns, retaining each connection until its handler completes.
pub fn routed<F, Fut>(listener: TcpListener, count: usize, respond: F) -> tokio::task::JoinHandle<()>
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
