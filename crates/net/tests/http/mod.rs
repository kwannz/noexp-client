use std::collections::HashMap;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

#[path = "../../../../tests/support/responses.rs"]
pub(super) mod gateway;

pub(super) struct RawHttpRequest {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) headers: HashMap<String, String>,
    pub(super) body: String,
}

pub(super) async fn read_http_request(stream: &mut TcpStream) -> Option<RawHttpRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    while buf.len() < header_end + content_length {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body =
        String::from_utf8_lossy(&buf[header_end..buf.len().min(header_end + content_length)])
            .to_string();

    Some(RawHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

pub(super) async fn spawn_mock_http_server<F, Fut>(
    serve_directory: bool,
    handler: F,
) -> (u16, oneshot::Sender<()>)
where
    F: Fn(RawHttpRequest, TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let port = listener.local_addr().expect("local addr").port();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let h = Arc::clone(&handler);
                    tokio::spawn(async move {
                        if let Some(req) = read_http_request(&mut stream).await {
                            if serve_directory && req.method == "GET" && req.path == "/v1/models" {
                                write_response(&mut stream, "200 OK", "application/json", &gateway::directory(&[kernel::DEFAULT_MODEL_ID])).await;
                            } else {
                                h(req, stream).await;
                            }
                        }
                    });
                }
            }
        }
    });

    (port, shutdown_tx)
}

pub(super) async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

pub(super) async fn serve_initial_directory(listener: &TcpListener) {
    let (mut socket, _) = listener.accept().await.expect("directory connection");
    let req = read_http_request(&mut socket)
        .await
        .expect("directory request");
    assert_eq!(
        (req.method.as_str(), req.path.as_str()),
        ("GET", "/v1/models")
    );
    write_response(
        &mut socket,
        "200 OK",
        "application/json",
        &gateway::directory(&[kernel::DEFAULT_MODEL_ID]),
    )
    .await;
}
