use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Clone, Debug)]
pub struct HostOriginPolicy {
    allowed_hosts: [String; 2],
    allowed_origins: [String; 2],
}

impl HostOriginPolicy {
    pub fn for_loopback_port(port: u16) -> Self {
        Self {
            allowed_hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
            allowed_origins: [
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ],
        }
    }

    pub fn is_allowed_host(&self, raw: &str) -> bool {
        let normalized = raw.trim().to_ascii_lowercase();
        self.allowed_hosts.iter().any(|h| h == &normalized)
    }

    pub fn is_allowed_origin(&self, raw: &str) -> bool {
        let normalized = raw.trim().to_ascii_lowercase();
        self.allowed_origins.iter().any(|o| o == &normalized)
    }
}

/// Rejects every request with a missing/non-whitelisted `Host` header or a
/// non-whitelisted `Origin` header (when present), defending against DNS rebinding
/// and cross-site attacks from arbitrary web pages.
pub async fn host_and_origin_guard(
    State(policy): State<HostOriginPolicy>,
    req: Request,
    next: Next,
) -> Response {
    let mut host_iter = req.headers().get_all(HOST).iter();
    let Some(host_val) = host_iter.next() else {
        return forbidden("Missing Host header");
    };
    if host_iter.next().is_some() {
        return forbidden("Multiple Host headers are not allowed");
    }
    let Ok(host_str) = host_val.to_str() else {
        return forbidden("Invalid Host header encoding");
    };
    if !policy.is_allowed_host(host_str) {
        return forbidden("Host header is not in loopback allowlist");
    }

    let mut origin_iter = req.headers().get_all(ORIGIN).iter();
    if let Some(origin_val) = origin_iter.next() {
        if origin_iter.next().is_some() {
            return forbidden("Multiple Origin headers are not allowed");
        }
        let Ok(origin_str) = origin_val.to_str() else {
            return forbidden("Invalid Origin header encoding");
        };
        if !policy.is_allowed_origin(origin_str) {
            return forbidden("Origin header is not in loopback allowlist");
        }
    }

    next.run(req).await
}

fn forbidden(message: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "code": "forbidden",
            "message": message
        })),
    )
        .into_response()
}
