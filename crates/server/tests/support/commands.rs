//! Exercise the server's authenticated command API over real loopback HTTP.
use app::Command;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
    session_cookie: Option<String>,
}

pub async fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> HttpResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect HTTP shell");
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if !body.is_empty() {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    // Headers and body go out in one write, as a browser sends a small request. The shell checks
    // the session from the headers and refuses before it reads the body; a body that reached the
    // socket after the refusal closed it would reset the connection and discard the 401.
    request.push_str(body);
    stream
        .write_all(request.as_bytes())
        .await
        .expect("send request");

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.expect("read status line");
    let status = line
        .split_ascii_whitespace()
        .nth(1)
        .expect("HTTP status")
        .parse()
        .expect("numeric HTTP status");
    let mut chunked = false;
    let mut session_cookie = None;
    loop {
        line.clear();
        assert_ne!(
            reader.read_line(&mut line).await.expect("read header"),
            0,
            "truncated headers"
        );
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.trim_end().split_once(':').expect("HTTP header");
        if name.eq_ignore_ascii_case("set-cookie") {
            let cookie = value.trim().split(';').next().expect("cookie pair");
            if cookie.starts_with(&format!("noexp_session_{port}=")) {
                session_cookie = Some(cookie.to_owned());
            }
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.trim().eq_ignore_ascii_case("chunked");
        }
    }
    let mut bytes = Vec::new();
    if chunked {
        loop {
            line.clear();
            reader.read_line(&mut line).await.expect("read chunk size");
            let hex = line.trim_end().split(';').next().expect("chunk size");
            let size = usize::from_str_radix(hex, 16).expect("valid chunk size");
            if size == 0 {
                break;
            }
            let start = bytes.len();
            bytes.resize(start + size, 0);
            reader
                .read_exact(&mut bytes[start..])
                .await
                .expect("complete chunk");
            let mut delimiter = [0; 2];
            reader
                .read_exact(&mut delimiter)
                .await
                .expect("chunk delimiter");
            assert_eq!(delimiter, *b"\r\n");
        }
    } else {
        reader
            .read_to_end(&mut bytes)
            .await
            .expect("read response body");
    }
    HttpResponse {
        status,
        body: String::from_utf8(bytes).expect("UTF-8 response"),
        session_cookie,
    }
}

pub async fn post_cmd(port: u16, headers: &[(&str, &str)], cmd: &Command) -> HttpResponse {
    let body = serde_json::to_string(cmd).expect("serialize command");
    request(port, "POST", "/api/command", headers, &body).await
}

/// Opens a session the way the Web shell does: the server issues one without a code (ADR-011).
pub async fn open_session(port: u16) -> (String, String, String) {
    let origin = format!("http://127.0.0.1:{port}");
    let response = request(port, "GET", "/api/auth/session", &[("Origin", &origin)], "").await;
    assert_eq!(response.status, 200, "issue a session");
    let session: Value = serde_json::from_str(&response.body).expect("session JSON");
    let csrf = session["csrfToken"]
        .as_str()
        .expect("CSRF token")
        .to_owned();
    (
        origin,
        response.session_cookie.expect("session cookie"),
        csrf,
    )
}

/// Prepare a long-running local child whose readiness can be observed on all three platforms.
#[allow(dead_code)]
pub fn prepare_waiting_child(dir: &std::path::Path) {
    std::fs::write(
        dir.join("wait-child.cjs"),
        "require('node:fs').writeFileSync('child-started', 'ready');setTimeout(() => {}, 30000);\n",
    )
    .expect("write temporary Node program");
}

#[allow(dead_code)]
pub async fn wait_for_child(dir: &std::path::Path) {
    let signal = dir.join("child-started");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !signal.try_exists().expect("read child signal") {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("real child announces readiness");
}
