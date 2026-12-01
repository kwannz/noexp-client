use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::{AppError, AppResult, ErrorClass};

/// Canonicalized HTTP(S) origin parsed at the system boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpOrigin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub canonical_origin: String,
}

impl ParsedHttpOrigin {
    pub fn same_origin(&self, other: &Self) -> bool {
        self.scheme == other.scheme && self.host == other.host && self.port == other.port
    }
}

/// Parses an HTTP(S) URL into its canonical scheme, host, effective port, and origin string.
/// Rejects non-HTTP(S) schemes, missing/invalid hosts, and malformed ports with `invalid_code`.
pub fn parse_http_origin(raw_url: &str, invalid_code: &'static str) -> AppResult<ParsedHttpOrigin> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(AppError::coded(
            invalid_code,
            ErrorClass::UserFixable,
            "URL cannot be empty",
        ));
    }

    let Some((scheme_raw, after_scheme)) = trimmed.split_once("://") else {
        return Err(AppError::coded(
            invalid_code,
            ErrorClass::UserFixable,
            format!("Blocked non-HTTP(S) URL: '{trimmed}'"),
        ));
    };

    let scheme = scheme_raw.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80_u16,
        "https" => 443_u16,
        other => {
            return Err(AppError::coded(
                invalid_code,
                ErrorClass::UserFixable,
                format!("Blocked unsupported URL scheme '{other}://' (only http/https allowed)"),
            ));
        }
    };

    let authority_end = match after_scheme.find(['/', '?', '#']) {
        Some(idx) => idx,
        None => after_scheme.len(),
    };
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() {
        return Err(AppError::coded(
            invalid_code,
            ErrorClass::UserFixable,
            format!("URL is missing a host: '{trimmed}'"),
        ));
    }

    // Peel userinfo (`user@host`) from the rightmost `@` so `public.com@127.0.0.1`
    // can never masquerade as `public.com`.
    let host_port = match authority.rsplit_once('@') {
        Some((_, hp)) => hp,
        None => authority,
    };

    let (host_raw, port_opt) = split_host_and_port(host_port, invalid_code)?;
    let host_trimmed = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if host_trimmed.is_empty()
        || host_trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AppError::coded(
            invalid_code,
            ErrorClass::UserFixable,
            format!("Invalid host in URL: '{trimmed}'"),
        ));
    }

    let host = match host_trimmed.parse::<IpAddr>() {
        Ok(ip) => ip.to_string(),
        Err(_) => host_trimmed,
    };
    let port = match port_opt {
        Some(explicit) => explicit,
        None => default_port,
    };
    let formatted_host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.clone()
    };
    let canonical_origin = if port == default_port {
        format!("{scheme}://{formatted_host}")
    } else {
        format!("{scheme}://{formatted_host}:{port}")
    };

    Ok(ParsedHttpOrigin {
        scheme,
        host,
        port,
        canonical_origin,
    })
}

/// Validates that `raw_url` is a public HTTP(S) destination (no loopback, private,
/// link-local, metadata, CGNAT, multicast, or internal hostnames).
pub fn validate_public_http_origin(
    raw_url: &str,
    invalid_code: &'static str,
    blocked_code: &'static str,
) -> AppResult<String> {
    let parsed = parse_http_origin(raw_url, invalid_code)?;
    if let Some(reason) = check_blocked_host(&parsed.host) {
        return Err(AppError::coded(
            blocked_code,
            ErrorClass::UserFixable,
            format!(
                "Blocked internal/private destination '{}': {reason}",
                parsed.host
            ),
        ));
    }
    Ok(parsed.canonical_origin)
}

/// Validates a server-side outbound HTTP(S) target (such as gateway connection test or
/// telemetry flush) against the shared SSRF address policy (D8a).
///
/// Loopback/private/link-local targets are rejected with `blocked_code` UNLESS their
/// `(scheme, host, port)` exactly matches the user's `saved_gateway_url`.
pub fn validate_outbound_url(
    raw_url: &str,
    saved_gateway_url: Option<&str>,
    invalid_code: &'static str,
    blocked_code: &'static str,
) -> AppResult<ParsedHttpOrigin> {
    let target = parse_http_origin(raw_url, invalid_code)?;
    let Some(reason) = check_blocked_host(&target.host) else {
        return Ok(target);
    };

    if let Some(saved_raw) = saved_gateway_url {
        let saved_trimmed = saved_raw.trim();
        if !saved_trimmed.is_empty() {
            if let Ok(saved) = parse_http_origin(saved_trimmed, invalid_code) {
                if target.same_origin(&saved) {
                    return Ok(target);
                }
            }
        }
    }

    Err(AppError::coded(
        blocked_code,
        ErrorClass::UserFixable,
        format!(
            "Blocked outbound request to internal/private destination '{}' (port {}): {reason}",
            target.host, target.port
        ),
    ))
}

fn split_host_and_port<'a>(
    host_port: &'a str,
    invalid_code: &'static str,
) -> AppResult<(&'a str, Option<u16>)> {
    if let Some(rest) = host_port.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return Err(AppError::coded(
                invalid_code,
                ErrorClass::UserFixable,
                format!("Malformed IPv6 host in URL: '{host_port}'"),
            ));
        };
        if tail.is_empty() {
            return Ok((ipv6, None));
        }
        let Some(port_str) = tail.strip_prefix(':') else {
            return Err(AppError::coded(
                invalid_code,
                ErrorClass::UserFixable,
                format!("Unexpected trailing characters after IPv6 host: '{host_port}'"),
            ));
        };
        let port = port_str.parse::<u16>().map_err(|_| {
            AppError::coded(
                invalid_code,
                ErrorClass::UserFixable,
                format!("Invalid port '{port_str}' in URL"),
            )
        })?;
        return Ok((ipv6, Some(port)));
    }

    if let Some((host, port_str)) = host_port.rsplit_once(':') {
        if port_str.is_empty() {
            return Ok((host, None));
        }
        let port = port_str.parse::<u16>().map_err(|_| {
            AppError::coded(
                invalid_code,
                ErrorClass::UserFixable,
                format!("Invalid port '{port_str}' in URL"),
            )
        })?;
        Ok((host, Some(port)))
    } else {
        Ok((host_port, None))
    }
}

/// Returns a human-readable rejection reason if `host` is a loopback, private, link-local,
/// cloud-metadata, CGNAT, broadcast/multicast, or local/internal hostname.
pub fn check_blocked_host(host: &str) -> Option<&'static str> {
    if host == "localhost"
        || host == "ip6-localhost"
        || host == "ip6-loopback"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
        || host == "metadata.google.internal"
    {
        return Some("loopback or local/internal hostname is not allowed");
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        return check_blocked_ip(ip);
    }

    // Catch non-canonical IPv4 literals (decimal `2130706433`, hex `0x7f000001`,
    // octal `0177.0.0.1`, shorthand `127.1`).
    if let Some(ipv4) = parse_non_canonical_ipv4(host) {
        return check_blocked_ip(IpAddr::V4(ipv4));
    }

    None
}

fn check_blocked_ip(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => check_blocked_ipv4(v4),
        IpAddr::V6(v6) => check_blocked_ipv6(v6),
    }
}

fn check_blocked_ipv4(v4: Ipv4Addr) -> Option<&'static str> {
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
    if a == 198 && (b == 18 || b == 19) {
        return Some("benchmarking private IPv4 address (198.18.0.0/15)");
    }
    None
}

fn check_blocked_ipv6(v6: Ipv6Addr) -> Option<&'static str> {
    if let Some(mapped_v4) = v6.to_ipv4_mapped() {
        return check_blocked_ipv4(mapped_v4);
    }
    if v6.is_loopback() {
        return Some("loopback IPv6 address (::1)");
    }
    if v6.is_unspecified() {
        return Some("unspecified IPv6 address (::)");
    }
    if v6.is_multicast() {
        return Some("multicast IPv6 address");
    }
    let seg0 = v6.segments()[0];
    if (seg0 & 0xfe00) == 0xfc00 {
        return Some("unique-local private IPv6 address (fc00::/7)");
    }
    if (seg0 & 0xffc0) == 0xfe80 {
        return Some("link-local IPv6 address (fe80::/10)");
    }
    None
}

fn parse_ipv4_component(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        if hex.is_empty() {
            return None;
        }
        return match u32::from_str_radix(hex, 16) {
            Ok(v) => Some(v),
            Err(_) => None,
        };
    }
    if part.len() > 1 && part.starts_with('0') {
        return match u32::from_str_radix(part, 8) {
            Ok(v) => Some(v),
            Err(_) => None,
        };
    }
    match part.parse::<u32>() {
        Ok(v) => Some(v),
        Err(_) => None,
    }
}

fn parse_non_canonical_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut vals = Vec::with_capacity(parts.len());
    for part in parts {
        vals.push(parse_ipv4_component(part)?);
    }
    let ip_u32 = match vals.as_slice() {
        [a] => *a,
        [a, b] => {
            if *a <= 0xff && *b <= 0x00ff_ffff {
                (a << 24) | b
            } else {
                return None;
            }
        }
        [a, b, c] => {
            if *a <= 0xff && *b <= 0xff && *c <= 0xffff {
                (a << 24) | (b << 16) | c
            } else {
                return None;
            }
        }
        [a, b, c, d] => {
            if *a <= 0xff && *b <= 0xff && *c <= 0xff && *d <= 0xff {
                (a << 24) | (b << 16) | (c << 8) | d
            } else {
                return None;
            }
        }
        [] | [_, _, _, _, _, ..] => return None,
    };
    Some(Ipv4Addr::from(ip_u32))
}
