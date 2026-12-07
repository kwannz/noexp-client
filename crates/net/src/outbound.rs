//! 职责：出站 HTTP 连接器的 SSRF 网段校验与已验证解析 IP 固定（防 DNS rebinding TOCTOU）。
//! 边界与依赖：归属 `crates/net` 内部（`pub(crate)`），仅依赖 `kernel`、`reqwest::dns`、`tokio::net` 与标准库（浏览器侧 DNS 仍由 `ego-browser` 自身约束）。
//! 核心不变量/约束：域名仅解析一次并全量校验返回 IP（任一命中私网/环回/IMDS/Teredo/站点本地段即 fail-closed 拒绝），通过 RAII `PinLease` 固定给底层连接器且禁用重定向。

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, ErrorClass};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

pub(crate) type DnsLookup = Arc<
    dyn Fn(&str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> + Send + Sync,
>;

pub(crate) fn system_dns_lookup() -> DnsLookup {
    Arc::new(|host: &str| {
        let owned = host.to_owned();
        Box::pin(async move {
            let resolved = tokio::net::lookup_host((owned.as_str(), 0)).await?;
            let mut ips = Vec::new();
            for addr in resolved {
                if !ips.contains(&addr.ip()) {
                    ips.push(addr.ip());
                }
            }
            Ok(ips)
        })
    })
}

struct PinnedEntry {
    ips: Arc<[IpAddr]>,
    leases: usize,
}

pub(crate) struct PinnedResolver {
    lookup: DnsLookup,
    allow_localhost: bool,
    pins: Arc<Mutex<HashMap<String, PinnedEntry>>>,
}

pub(crate) struct PinLease {
    host: String,
    pins: Arc<Mutex<HashMap<String, PinnedEntry>>>,
}

impl Drop for PinLease {
    fn drop(&mut self) {
        let mut guard = self
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let remove = if let Some(entry) = guard.get_mut(&self.host) {
            entry.leases = entry.leases.saturating_sub(1);
            entry.leases == 0
        } else {
            false
        };
        if remove {
            guard.remove(&self.host);
        }
    }
}

impl PinnedResolver {
    pub(crate) fn new(lookup: DnsLookup, allow_localhost: bool) -> Arc<Self> {
        Arc::new(Self {
            lookup,
            allow_localhost,
            pins: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Validates `raw_base_url`, resolves its hostname at most once, rejects any blocked IP
    /// fail-closed (`NET-040` / `NET-041`), and returns a `PinLease` holding the validated IPs
    /// in place while `reqwest` establishes the TCP/TLS connection.
    pub(crate) async fn prepare_base_url(
        &self,
        raw_base_url: &str,
        allow_loopback: bool,
    ) -> AppResult<(String, Option<PinLease>)> {
        let trimmed = raw_base_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                "Outbound HTTP URL cannot be empty",
            ));
        }
        let Some((scheme_raw, after_scheme)) = trimmed.split_once("://") else {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                format!("Blocked non-HTTP(S) outbound URL: '{trimmed}'"),
            ));
        };
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                format!("Blocked unsupported outbound URL scheme '{scheme}://'"),
            ));
        }
        let authority_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if authority.is_empty() || authority.contains('@') {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                format!("Invalid or credential-bearing authority in URL: '{trimmed}'"),
            ));
        }

        let (host, is_bracketed_v6) = extract_host(authority, trimmed)?;
        if is_bracketed_v6 {
            let v6 = host.parse::<Ipv6Addr>().map_err(|_| {
                AppError::coded(
                    "NET-040",
                    ErrorClass::UserFixable,
                    format!("Malformed IPv6 host in URL: '{trimmed}'"),
                )
            })?;
            if let Some(reason) = check_blocked_ipv6(v6, false) {
                let canonical_loopback =
                    v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback());
                if !(allow_loopback && canonical_loopback) {
                    return Err(blocked_err(&host, reason));
                }
            }
            return Ok((trimmed.to_owned(), None));
        }

        if let Ok(ip) = host.parse::<IpAddr>() {
            if let Some(reason) = check_blocked_ip(ip) {
                if !(allow_loopback && is_canonical_loopback_ip(ip)) {
                    return Err(blocked_err(&host, reason));
                }
            }
            return Ok((trimmed.to_owned(), None));
        }

        if let Some(non_canon_v4) = parse_non_canonical_ipv4(&host) {
            let reason = check_blocked_ipv4(non_canon_v4, false)
                .unwrap_or("non-canonical IPv4 host encoding");
            return Err(blocked_err(&host, reason));
        }

        if is_blocked_hostname(&host) {
            if !(allow_loopback && host == "localhost") {
                return Err(blocked_err(
                    &host,
                    "loopback or local/internal hostname is not allowed",
                ));
            }
        }

        if let Some(existing_lease) = self.try_retain_existing(&host) {
            return Ok((trimmed.to_owned(), Some(existing_lease)));
        }

        let ips = (self.lookup)(&host).await.map_err(|err| {
            AppError::Gateway(format!("DNS resolution failed for '{host}': {err}"))
        })?;
        if ips.is_empty() {
            return Err(AppError::Gateway(format!(
                "DNS resolution returned no addresses for '{host}'"
            )));
        }

        if host == "localhost" && allow_loopback {
            for &ip in &ips {
                if !is_canonical_loopback_ip(ip) {
                    return Err(blocked_err(
                        &host,
                        "localhost resolved to a non-loopback address",
                    ));
                }
            }
        } else {
            for &ip in &ips {
                if let Some(reason) = check_blocked_resolved_ip(ip) {
                    return Err(blocked_err(&host, reason));
                }
            }
        }

        let lease = self.insert_pin(&host, ips.into());
        Ok((trimmed.to_owned(), Some(lease)))
    }

    fn try_retain_existing(&self, host: &str) -> Option<PinLease> {
        let mut guard = self
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = guard.get_mut(host)?;
        entry.leases += 1;
        Some(PinLease {
            host: host.to_owned(),
            pins: Arc::clone(&self.pins),
        })
    }

    fn insert_pin(&self, host: &str, ips: Arc<[IpAddr]>) -> PinLease {
        let mut guard = self
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.get_mut(host) {
            Some(entry) => {
                entry.ips = ips;
                entry.leases += 1;
            }
            None => {
                guard.insert(host.to_owned(), PinnedEntry { ips, leases: 1 });
            }
        }
        PinLease {
            host: host.to_owned(),
            pins: Arc::clone(&self.pins),
        }
    }

    fn pinned_ips(&self, host: &str) -> Option<Arc<[IpAddr]>> {
        let guard = self
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.get(host).map(|e| Arc::clone(&e.ips))
    }
}

impl Resolve for PinnedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name
            .as_str()
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if let Some(ips) = self.pinned_ips(&host) {
            let addrs: Addrs = Box::new(
                ips.iter()
                    .copied()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|ip| SocketAddr::new(ip, 0)),
            );
            return Box::pin(std::future::ready(Ok(addrs)));
        }

        let lookup = Arc::clone(&self.lookup);
        let allow_localhost = self.allow_localhost;
        Box::pin(async move {
            if is_blocked_hostname(&host) && !(allow_localhost && host == "localhost") {
                return Err(Box::new(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("blocked internal hostname '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            let ips = lookup(&host)
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            if ips.is_empty() {
                return Err(Box::new(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no addresses resolved for '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            for &ip in &ips {
                if host == "localhost" && allow_localhost {
                    if !is_canonical_loopback_ip(ip) {
                        return Err(Box::new(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "localhost resolved to non-loopback IP",
                        ))
                            as Box<dyn std::error::Error + Send + Sync>);
                    }
                } else if let Some(reason) = check_blocked_resolved_ip(ip) {
                    return Err(Box::new(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("blocked resolved IP {ip} for '{host}': {reason}"),
                    ))
                        as Box<dyn std::error::Error + Send + Sync>);
                }
            }
            let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

fn blocked_err(host: &str, reason: &str) -> AppError {
    AppError::coded(
        "NET-041",
        ErrorClass::UserFixable,
        format!("Blocked outbound request to internal/private destination '{host}': {reason}"),
    )
}

fn extract_host(authority: &str, raw_url: &str) -> AppResult<(String, bool)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                format!("Malformed bracketed IPv6 host in URL: '{raw_url}'"),
            ));
        };
        if ipv6.contains('%') {
            return Err(AppError::coded(
                "NET-040",
                ErrorClass::UserFixable,
                format!("IPv6 zone identifiers are not allowed in URL: '{raw_url}'"),
            ));
        }
        if !tail.is_empty() {
            let Some(port_str) = tail.strip_prefix(':') else {
                return Err(AppError::coded(
                    "NET-040",
                    ErrorClass::UserFixable,
                    format!("Unexpected trailing characters after IPv6 host: '{raw_url}'"),
                ));
            };
            port_str.parse::<u16>().map_err(|_| {
                AppError::coded(
                    "NET-040",
                    ErrorClass::UserFixable,
                    format!("Invalid port '{port_str}' in URL: '{raw_url}'"),
                )
            })?;
        }
        return Ok((ipv6.trim().to_ascii_lowercase(), true));
    }

    let host_raw = match authority.rsplit_once(':') {
        Some((h, port_str)) if !port_str.is_empty() => {
            port_str.parse::<u16>().map_err(|_| {
                AppError::coded(
                    "NET-040",
                    ErrorClass::UserFixable,
                    format!("Invalid port '{port_str}' in URL: '{raw_url}'"),
                )
            })?;
            h
        }
        Some((h, _)) => h,
        None => authority,
    };
    let clean = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty()
        || clean
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '%')
    {
        return Err(AppError::coded(
            "NET-040",
            ErrorClass::UserFixable,
            format!("Invalid host in URL: '{raw_url}'"),
        ));
    }
    Ok((clean, false))
}

fn is_blocked_hostname(host: &str) -> bool {
    host == "localhost"
        || host == "ip6-localhost"
        || host == "ip6-loopback"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
        || host == "metadata.google.internal"
}

fn is_canonical_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

pub(crate) fn check_blocked_ip(ip: IpAddr) -> Option<&'static str> {
    check_blocked_ip_inner(ip, false)
}

/// Validates a DNS-resolved IP address for a verified non-IP public hostname.
///
/// Allows RFC 2544 Fake-IP TUN addresses (`198.18.0.0/15` and IPv4-mapped `::ffff:198.18.0.0/15`)
/// used by local transparent proxy stacks (Clash/Surge/Mihomo) while continuing to block all
/// loopback, RFC1918, link-local/IMDS, CGNAT, ULA, Teredo, site-local, and reserved ranges.
pub(crate) fn check_blocked_resolved_ip(ip: IpAddr) -> Option<&'static str> {
    check_blocked_ip_inner(ip, true)
}

fn check_blocked_ip_inner(ip: IpAddr, allow_fake_ip_tun: bool) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => check_blocked_ipv4(v4, allow_fake_ip_tun),
        IpAddr::V6(v6) => check_blocked_ipv6(v6, allow_fake_ip_tun),
    }
}

fn check_blocked_ipv4(v4: Ipv4Addr, allow_fake_ip_tun: bool) -> Option<&'static str> {
    let [a, b, _, _] = v4.octets();
    if v4.is_loopback() {
        return Some("loopback IPv4 address (127.0.0.0/8)");
    }
    if v4.is_private() {
        return Some("RFC1918 private IPv4 address");
    }
    if v4.is_link_local() {
        return Some("link-local / cloud metadata IPv4 address (169.254.0.0/16)");
    }
    if a == 0 {
        return Some("unspecified / current-network IPv4 address (0.0.0.0/8)");
    }
    if a == 100 && (64..=127).contains(&b) {
        return Some("shared CGNAT IPv4 address (100.64.0.0/10)");
    }
    if v4.is_broadcast() || v4.is_multicast() || a >= 240 {
        return Some("broadcast, multicast, or reserved IPv4 address");
    }
    if !allow_fake_ip_tun && a == 198 && (b == 18 || b == 19) {
        return Some("benchmarking private IPv4 address (198.18.0.0/15)");
    }
    None
}

fn extract_embedded_ipv4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return Some(mapped);
    }
    let [s0, s1, s2, s3, s4, s5, s6, s7] = v6.segments();
    let tail_v4 = Ipv4Addr::new((s6 >> 8) as u8, s6 as u8, (s7 >> 8) as u8, s7 as u8);
    if [s0, s1, s2, s3, s4, s5] == [0, 0, 0, 0, 0, 0] && !v6.is_unspecified() && !v6.is_loopback() {
        return Some(tail_v4);
    }
    if [s0, s1, s2, s3, s4, s5] == [0, 0, 0, 0, 0xffff, 0]
        || [s0, s1, s2, s3, s4, s5] == [0x0064, 0xff9b, 0, 0, 0, 0]
    {
        return Some(tail_v4);
    }
    if s0 == 0x2002 {
        return Some(Ipv4Addr::new(
            (s1 >> 8) as u8,
            s1 as u8,
            (s2 >> 8) as u8,
            s2 as u8,
        ));
    }
    None
}

fn check_blocked_ipv6(v6: Ipv6Addr, allow_fake_ip_tun: bool) -> Option<&'static str> {
    if v6.is_loopback() {
        return Some("loopback IPv6 address (::1)");
    }
    if v6.is_unspecified() {
        return Some("unspecified IPv6 address (::)");
    }
    if v6.is_multicast() {
        return Some("multicast IPv6 address");
    }
    if let Some(embedded_v4) = extract_embedded_ipv4(v6) {
        let allow_embedded_fake_ip = allow_fake_ip_tun && v6.to_ipv4_mapped().is_some();
        if let Some(reason) = check_blocked_ipv4(embedded_v4, allow_embedded_fake_ip) {
            return Some(reason);
        }
    }
    let [seg0, seg1, seg2, ..] = v6.segments();
    if seg0 == 0x0064 && seg1 == 0xff9b && seg2 == 0x0001 {
        return Some("local-use NAT64 IPv6 address (64:ff9b:1::/48)");
    }
    if seg0 == 0x2001 && seg1 == 0x0000 {
        return Some("Teredo tunneling IPv6 address (2001::/32)");
    }
    if seg0 == 0x2001 && (seg1 == 0x0db8 || seg1 == 0x0002) {
        return Some("documentation or benchmarking IPv6 address");
    }
    if (seg0 & 0xfe00) == 0xfc00 {
        return Some("unique-local private IPv6 address (fc00::/7)");
    }
    if (seg0 & 0xffc0) == 0xfe80 {
        return Some("link-local IPv6 address (fe80::/10)");
    }
    if (seg0 & 0xffc0) == 0xfec0 {
        return Some("deprecated site-local IPv6 address (fec0::/10)");
    }
    None
}

fn parse_ipv4_component(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') {
        return u32::from_str_radix(part, 8).ok();
    }
    part.parse::<u32>().ok()
}

fn parse_non_canonical_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut vals = Vec::with_capacity(parts.len());
    for p in &parts {
        vals.push(parse_ipv4_component(p)?);
    }
    let ip_u32 = match vals.as_slice() {
        [a] => *a,
        [a, b] if *a <= 0xff && *b <= 0x00ff_ffff => (a << 24) | b,
        [a, b, c] if *a <= 0xff && *b <= 0xff && *c <= 0xffff => (a << 24) | (b << 16) | c,
        [a, b, c, d] if *a <= 0xff && *b <= 0xff && *c <= 0xff && *d <= 0xff => {
            (a << 24) | (b << 16) | (c << 8) | d
        }
        _ => return None,
    };
    Some(Ipv4Addr::from(ip_u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub_lookup(ips: Vec<IpAddr>) -> DnsLookup {
        Arc::new(move |_host: &str| {
            let ips = ips.clone();
            Box::pin(async move { Ok(ips) })
        })
    }

    #[tokio::test]
    async fn fake_ip_tun_is_allowed_for_dns_resolved_public_hostname() {
        let fake_v4: IpAddr = "198.18.0.47".parse().expect("valid ipv4");
        let fake_v6_mapped: IpAddr = "::ffff:198.18.0.47".parse().expect("valid ipv6");

        let resolver_v4 = PinnedResolver::new(stub_lookup(vec![fake_v4]), false);
        let (url, lease) = resolver_v4
            .prepare_base_url("https://ai.noexp.net/v1", false)
            .await
            .expect("public hostname resolving to 198.18.0.47 must be allowed");
        assert_eq!(url, "https://ai.noexp.net/v1");
        assert!(lease.is_some());

        let resolver_v6 = PinnedResolver::new(stub_lookup(vec![fake_v6_mapped]), false);
        let (url_v6, lease_v6) = resolver_v6
            .prepare_base_url("https://ai.noexp.net/v1", false)
            .await
            .expect("public hostname resolving to ::ffff:198.18.0.47 must be allowed");
        assert_eq!(url_v6, "https://ai.noexp.net/v1");
        assert!(lease_v6.is_some());
    }

    #[tokio::test]
    async fn direct_fake_ip_literal_is_still_rejected_with_net_041() {
        let resolver = PinnedResolver::new(stub_lookup(vec![]), false);

        for literal in [
            "https://198.18.0.47/",
            "https://198.19.255.1/v1",
            "https://[::ffff:198.18.0.47]/",
        ] {
            let err = resolver
                .prepare_base_url(literal, false)
                .await
                .err()
                .expect("direct 198.18.0.0/15 literal must be rejected");
            assert_eq!(
                err.code(),
                "NET-041",
                "literal {literal} must return NET-041"
            );
        }
    }

    #[tokio::test]
    async fn dns_resolved_private_and_internal_ips_remain_blocked_fail_closed() {
        let blocked_ips = [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "192.168.1.1",
            "100.64.0.1",
            "fc00::1",
            "fe80::1",
        ];

        for raw in blocked_ips {
            let ip: IpAddr = raw.parse().expect("valid ip");
            let resolver = PinnedResolver::new(stub_lookup(vec![ip]), false);
            let err = resolver
                .prepare_base_url("https://ai.noexp.net/v1", false)
                .await
                .err()
                .expect("public hostname resolving to private/internal IP must be rejected");
            assert_eq!(
                err.code(),
                "NET-041",
                "resolved IP {raw} must be rejected with NET-041"
            );
        }
    }
}
