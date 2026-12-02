use std::net::{IpAddr, SocketAddr, UdpSocket};

use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Clone, Debug)]
pub struct HostOriginPolicy {
    allowed_hosts: Vec<String>,
    allowed_origins: Vec<String>,
    lan_enabled: bool,
}

impl HostOriginPolicy {
    /// Builds a strict `Host` & `Origin` allowlist that ALWAYS permits local loopback
    /// (`127.0.0.1`, `localhost`, `[::1]`) and, when LAN hosts are configured, also permits
    /// those explicit LAN IPv4 / hostname entries while rejecting all other hosts/origins (403).
    pub fn for_port_with_hosts(port: u16, extra_hosts: &[String], lan_enabled: bool) -> Self {
        let mut allowed_hosts = Vec::new();
        let mut allowed_origins = Vec::new();

        let mut push_host = |host_with_port: String| {
            let norm = host_with_port.trim().to_ascii_lowercase();
            if norm.is_empty() {
                return;
            }
            if !allowed_hosts.iter().any(|h| h == &norm) {
                allowed_hosts.push(norm.clone());
            }
            let origin = format!("http://{norm}");
            if !allowed_origins.iter().any(|o| o == &origin) {
                allowed_origins.push(origin);
            }
        };

        // Always keep local loopback accessible in both Local and LAN dual-mode.
        push_host(format!("127.0.0.1:{port}"));
        push_host(format!("localhost:{port}"));
        push_host(format!("[::1]:{port}"));
        if port == 80 {
            push_host("127.0.0.1".to_string());
            push_host("localhost".to_string());
            push_host("[::1]".to_string());
        }

        for raw in extra_hosts {
            let trimmed = raw
                .trim()
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_end_matches('/');
            if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains(char::is_whitespace)
            {
                continue;
            }
            let has_explicit_port = if trimmed.starts_with('[') {
                trimmed.contains("]:")
            } else {
                trimmed.contains(':')
            };
            if has_explicit_port {
                push_host(trimmed.to_string());
            } else {
                push_host(format!("{trimmed}:{port}"));
                if port == 80 {
                    push_host(trimmed.to_string());
                }
            }
        }

        Self {
            allowed_hosts,
            allowed_origins,
            lan_enabled,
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

    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    pub fn lan_enabled(&self) -> bool {
        self.lan_enabled
    }
}

/// Pure-stdlib cross-platform LAN IPv4 discovery (zero subprocesses, Rule 2 compliant).
/// Uses UDP `connect()` routing table lookup (no packets are transmitted on the wire).
pub fn detect_local_lan_ipv4s() -> Vec<String> {
    let probes = [
        "192.168.110.50:80",
        "192.168.0.1:80",
        "10.255.255.1:80",
        "172.16.0.1:80",
        "8.8.8.8:80",
    ];
    let mut found = Vec::new();
    for target in probes {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
            continue;
        };
        if sock.connect(target).is_err() {
            continue;
        }
        if let Ok(local) = sock.local_addr() {
            if let IpAddr::V4(v4) = local.ip() {
                if !v4.is_loopback() && !v4.is_unspecified() && !v4.is_link_local() {
                    let s = v4.to_string();
                    if !found.iter().any(|existing| existing == &s) {
                        found.push(s);
                    }
                }
            }
        }
    }
    found
}

/// Rejects every request with a missing/non-whitelisted `Host` header or a
/// non-whitelisted `Origin` header (when present), defending against DNS rebinding
/// and cross-site attacks from arbitrary web pages in both Local and LAN modes.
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
        let scope = if policy.lan_enabled() {
            "configured local/LAN"
        } else {
            "loopback"
        };
        return forbidden(&format!("Host header is not in {scope} allowlist"));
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
            let scope = if policy.lan_enabled() {
                "configured local/LAN"
            } else {
                "loopback"
            };
            return forbidden(&format!("Origin header is not in {scope} allowlist"));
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

/// True when the TCP peer is this machine: IPv4 or IPv6 loopback, including IPv4-mapped IPv6
/// loopback. Decides `loopback_peer_only` commands; the `Host` header is never consulted.
pub(crate) fn is_loopback_peer(peer: &SocketAddr) -> bool {
    match peer.ip() {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

#[cfg(test)]
mod loopback_peer_tests {
    use super::*;

    #[test]
    fn only_this_machine_is_a_loopback_peer() {
        for (peer, loopback) in [
            ("127.0.0.1:50000", true),
            ("[::1]:50000", true),
            ("[::ffff:127.0.0.1]:50000", true),
            ("192.168.1.5:50000", false),
            ("[::ffff:10.0.0.1]:50000", false),
            ("[fe80::1]:50000", false),
        ] {
            let addr: SocketAddr = peer.parse().expect(peer);
            assert_eq!(is_loopback_peer(&addr), loopback, "{peer}");
        }
    }
}
