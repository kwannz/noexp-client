use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Clone, Debug)]
pub struct HostOriginPolicy {
    allowed_hosts: [String; 3],
    allowed_origins: [String; 3],
}

impl HostOriginPolicy {
    pub fn for_loopback_port(port: u16) -> Self {
        Self {
            allowed_hosts: [
                format!("127.0.0.1:{port}"),
                format!("localhost:{port}"),
                format!("[::1]:{port}"),
            ],
            allowed_origins: [
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
                format!("http://[::1]:{port}"),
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
///
/// Exception (isolated preview iframe): `Origin: null` is permitted ONLY for
/// `GET /__preview_sandbox` and is strictly rejected (`403`) on `/api/*` and all other routes.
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
        let trimmed_origin = origin_str.trim();
        let is_preview_null_origin = trimmed_origin.eq_ignore_ascii_case("null")
            && req.method() == Method::GET
            && req.uri().path() == "/__preview_sandbox";
        if !is_preview_null_origin && !policy.is_allowed_origin(trimmed_origin) {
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
