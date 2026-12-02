//! The single-use loopback listener that receives the browser's return from the gateway's
//! authorize page (contract §3.2: `http://127.0.0.1:<port>/callback`). It is bound per sign-in
//! on `127.0.0.1:0`, never on the Web shell's routing port, and is dropped (closing the port)
//! when the first matching request is answered, or when the caller stops waiting.
//!
//! Hardening: at most 32 connections per sign-in, served one at a time; each must send its
//! headers within 5 seconds and in at most 8 KiB; bodies are never read. Only a `GET /callback`
//! with exactly one `Host: 127.0.0.1:<port>` (no DNS rebinding), no repeated query keys, the
//! sign-in's `state` (compared in constant time) and exactly one of `code` / `error` matches;
//! anything else is answered 400 or 404 and the sign-in keeps waiting.
use std::time::Duration;

use kernel::{constant_time_eq, AppError, AppResult, ErrorClass, Secret};
use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The gateway's authorization codes live five minutes (contract §3.4).
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);
const MAX_CONNECTIONS: usize = 32;
const HEADER_LIMIT: usize = 8 * 1024;
const HEADER_DEADLINE: Duration = Duration::from_secs(5);

/// How long a sign-in waits for the browser. Test-gateway builds may shorten it with
/// `NOEXP_TEST_SIGN_IN_WAIT_MS` (like `NOEXP_TEST_GATEWAY_FIRST_BYTE_MS`); the waiting code is
/// the same.
pub fn sign_in_wait() -> AppResult<Duration> {
    #[cfg(any(test, feature = "test-gateway"))]
    if let Some(value) = std::env::var_os("NOEXP_TEST_SIGN_IN_WAIT_MS") {
        let millis = value
            .to_str()
            .and_then(|text| text.parse::<u64>().ok())
            .ok_or_else(|| {
                AppError::InvalidInput("Invalid NOEXP_TEST_SIGN_IN_WAIT_MS milliseconds".into())
            })?;
        return Ok(Duration::from_millis(millis));
    }
    Ok(SIGN_IN_WAIT)
}

/// The page texts, in the user's language, supplied by the UI when the sign-in starts. They are
/// HTML-escaped here; the page has no script and no other resource.
#[derive(Debug, Clone)]
pub struct CallbackPage {
    pub title_ok: String,
    pub body_ok: String,
    pub title_fail: String,
    pub body_fail: String,
    pub title_declined: String,
    pub body_declined: String,
}

/// How the browser came back.
pub enum CallbackOutcome {
    /// The user approved; the authorization code to exchange.
    Code(Secret),
    /// The user declined (`error=access_denied`).
    Declined,
    /// The authorize page returned another OAuth error.
    Failed,
    /// Every allowed connection was used without a matching request.
    Exhausted,
}

pub struct CallbackListener {
    listener: TcpListener,
    port: u16,
}

enum Verdict {
    NotFound,
    BadRequest,
    Matched(CallbackOutcome),
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{t}</title><style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem;line-height:1.5}}</style></head><body><h1>{t}</h1><p>{b}</p></body></html>",
        t = escape(title),
        b = escape(body)
    )
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    // The browser may already have gone; the sign-in outcome does not depend on this write.
    if stream.write_all(head.as_bytes()).await.is_ok() {
        let _sent = stream.write_all(body.as_bytes()).await;
    }
    let _closed = stream.shutdown().await;
}

/// The request head, or `None` when it is too large, too slow or not HTTP text.
async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let read = async {
        let mut chunk = [0_u8; 1024];
        loop {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                if end + 4 > HEADER_LIMIT {
                    return None;
                }
                buf.truncate(end);
                return String::from_utf8(buf).ok();
            }
            if buf.len() > HEADER_LIMIT {
                return None;
            }
        }
    };
    tokio::time::timeout(HEADER_DEADLINE, read)
        .await
        .ok()
        .flatten()
}

impl CallbackListener {
    /// Binds `127.0.0.1:0`; failing to is `ACC-008`.
    pub async fn bind() -> AppResult<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|err| {
            tracing::warn!(code = "ACC-008", error = %err, "Cannot open the sign-in callback port");
            AppError::coded(
                "ACC-008",
                ErrorClass::Transient,
                "noexp could not open a local port to receive the sign-in",
            )
        })?;
        let port = listener
            .local_addr()
            .map_err(|err| AppError::Internal(format!("Callback port unknown: {err}")))?
            .port();
        Ok(Self { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// Serves requests until the first one matching `state`, answers it with the matching page
    /// and returns how the browser came back. The port closes when this returns or is dropped.
    pub async fn wait(self, state: &str, copy: &CallbackPage) -> CallbackOutcome {
        let host = format!("127.0.0.1:{}", self.port);
        for _ in 0..MAX_CONNECTIONS {
            let Ok((mut stream, _)) = self.listener.accept().await else {
                continue;
            };
            let verdict = match read_head(&mut stream).await {
                Some(head) => judge(&head, &host, state),
                None => Verdict::BadRequest,
            };
            match verdict {
                Verdict::NotFound => respond(&mut stream, "404 Not Found", "").await,
                Verdict::BadRequest => {
                    let body = page(&copy.title_fail, &copy.body_fail);
                    respond(&mut stream, "400 Bad Request", &body).await;
                }
                Verdict::Matched(outcome) => {
                    let (title, body) = match &outcome {
                        CallbackOutcome::Code(_) => (&copy.title_ok, &copy.body_ok),
                        CallbackOutcome::Declined => (&copy.title_declined, &copy.body_declined),
                        CallbackOutcome::Failed | CallbackOutcome::Exhausted => {
                            (&copy.title_fail, &copy.body_fail)
                        }
                    };
                    respond(&mut stream, "200 OK", &page(title, body)).await;
                    return outcome;
                }
            }
        }
        CallbackOutcome::Exhausted
    }
}

/// Decides one request without consuming the sign-in unless it matches.
fn judge(head: &str, host: &str, state: &str) -> Verdict {
    let mut lines = head.split("\r\n");
    let Some(request_line) = lines.next() else {
        return Verdict::BadRequest;
    };
    let mut request = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (
        request.next(),
        request.next(),
        request.next(),
        request.next(),
    ) else {
        return Verdict::BadRequest;
    };
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    if path != "/callback" {
        return Verdict::NotFound;
    }
    if method != "GET" || !matches!(version, "HTTP/1.0" | "HTTP/1.1") || target.contains('#') {
        return Verdict::BadRequest;
    }
    let mut hosts = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Verdict::BadRequest;
        };
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            || value.bytes().any(|b| b.is_ascii_control() && b != b'\t')
        {
            return Verdict::BadRequest;
        }
        if name.eq_ignore_ascii_case("host") {
            hosts.push(value.trim());
        }
    }
    if hosts != [host] {
        return Verdict::BadRequest;
    }
    let Ok(url) = Url::parse(&format!("http://{host}{target}")) else {
        return Verdict::BadRequest;
    };
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let mut keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|w| w[0] == w[1]) {
        return Verdict::BadRequest;
    }
    let get = |name: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    match get("state") {
        Some(given) if constant_time_eq(given.as_bytes(), state.as_bytes()) => {}
        _ => return Verdict::BadRequest,
    }
    match (get("code"), get("error")) {
        (Some(code), None) if !code.is_empty() => {
            Verdict::Matched(CallbackOutcome::Code(Secret::new(code)))
        }
        (None, Some("access_denied")) => Verdict::Matched(CallbackOutcome::Declined),
        (None, Some(_)) => Verdict::Matched(CallbackOutcome::Failed),
        _ => Verdict::BadRequest,
    }
}
