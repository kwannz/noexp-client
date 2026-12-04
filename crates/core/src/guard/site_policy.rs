//! 职责：统一校验出站 HTTP(S) 与浏览器导航 URL 的源规范化及 SSRF 私网/环回/隧道网段拦截策略。
//! 边界与依赖：归属 `crates/core/src/guard`（Layer 0），仅依赖 `kernel`、`chrono`、`uuid` 与标准库网络类型。
//! 核心不变量/约束：拦截全部私网、环回、IMDS、CGNAT、NAT64、6to4、Teredo（`2001::/32`）与站点本地段（`fec0::/10`）；Rust 出站连接器在 `crates/net/src/outbound.rs` 固定已校验解析 IP 以消除 DNS rebinding TOCTOU，而浏览器页面导航的底层 DNS 解析边界仍受 `ego-browser` 自身网络栈约束。

#![allow(unexpected_cfgs)]

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, AskKind, AskRequest, BrowserAction, ErrorClass, RiskCategory, RuleLayer,
};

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

/// Result of post-action navigation review (`Reviewing` state, Section 6.7 / S-09 / S-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostNavReview {
    /// Final top-level URL and all open tab URLs remain within permitted public origins.
    Allowed,
    /// Navigation or a background tab landed on a private/loopback/forbidden SSRF target.
    SsrfBlocked { url: String, reason: String },
    /// Navigation or a newly opened tab crossed into one or more unpermitted origins.
    UnpermittedRedirect {
        unpermitted_origins: Vec<String>,
        detected_urls: Vec<String>,
    },
}

fn err(code: &'static str, msg: impl Into<String>) -> AppError {
    AppError::coded(code, ErrorClass::UserFixable, msg)
}

fn build_parsed_origin(
    scheme: String,
    host: String,
    fmt_host: &str,
    port: u16,
    default_port: u16,
) -> ParsedHttpOrigin {
    let canonical_origin = if port == default_port {
        format!("{scheme}://{fmt_host}")
    } else {
        format!("{scheme}://{fmt_host}:{port}")
    };
    ParsedHttpOrigin {
        scheme,
        host,
        port,
        canonical_origin,
    }
}

pub fn parse_http_origin(raw_url: &str, invalid_code: &'static str) -> AppResult<ParsedHttpOrigin> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(err(invalid_code, "URL cannot be empty"));
    }
    let Some((scheme_raw, after_scheme)) = trimmed.split_once("://") else {
        return Err(err(
            invalid_code,
            format!("Blocked non-HTTP(S) URL: '{trimmed}'"),
        ));
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80_u16,
        "https" => 443_u16,
        other => {
            return Err(err(
                invalid_code,
                format!("Blocked unsupported URL scheme '{other}://' (only http/https allowed)"),
            ))
        }
    };

    let authority = &after_scheme[..after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len())];
    if authority.is_empty() {
        return Err(err(
            invalid_code,
            format!("URL is missing a host: '{trimmed}'"),
        ));
    }
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let (host_raw, port_opt, is_bracketed) = split_host_and_port(host_port, invalid_code)?;
    let port = port_opt.unwrap_or(default_port);

    if is_bracketed {
        let ipv6_raw = host_raw.trim();
        if ipv6_raw.contains('%') {
            return Err(err(
                invalid_code,
                format!("IPv6 zone identifiers are not allowed in URL: '{trimmed}'"),
            ));
        }
        let host = ipv6_raw
            .parse::<Ipv6Addr>()
            .map_err(|_| {
                err(
                    invalid_code,
                    format!("Malformed bracketed IPv6 literal in URL: '{trimmed}'"),
                )
            })?
            .to_string();
        let bracketed = format!("[{host}]");
        return Ok(build_parsed_origin(
            scheme,
            host,
            &bracketed,
            port,
            default_port,
        ));
    }

    let host_trimmed = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if host_trimmed.is_empty()
        || host_trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '%')
    {
        return Err(err(
            invalid_code,
            format!("Invalid host in URL: '{trimmed}'"),
        ));
    }
    let host = host_trimmed
        .parse::<IpAddr>()
        .map_or(host_trimmed, |ip| ip.to_string());
    let fmt_host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.clone()
    };
    Ok(build_parsed_origin(
        scheme,
        host,
        &fmt_host,
        port,
        default_port,
    ))
}

fn matches_saved_gateway(
    target: &ParsedHttpOrigin,
    saved_url: Option<&str>,
    code: &'static str,
) -> bool {
    saved_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| parse_http_origin(s, code).ok())
        .is_some_and(|saved| target.same_origin(&saved))
}

pub fn validate_outbound_url(
    raw_url: &str,
    saved_gateway_url: Option<&str>,
    invalid_code: &'static str,
    blocked_code: &'static str,
) -> AppResult<ParsedHttpOrigin> {
    let target = parse_http_origin(raw_url, invalid_code)?;
    if let Some(reason) = check_blocked_host(&target.host) {
        if !matches_saved_gateway(&target, saved_gateway_url, invalid_code) {
            return Err(err(
                blocked_code,
                format!("Blocked outbound request to internal/private destination '{}' (port {}): {reason}", target.host, target.port),
            ));
        }
    }
    Ok(target)
}

pub fn validate_gateway_config_url(raw_url: &str) -> AppResult<ParsedHttpOrigin> {
    let target = parse_http_origin(raw_url, "NET-040")?;
    if let Some(reason) =
        check_blocked_host(&target.host).filter(|_| !is_loopback_host(&target.host))
    {
        return Err(err(
            "NET-041",
            format!(
                "Blocked outbound request to internal/private destination '{}' (port {}): {reason}",
                target.host, target.port
            ),
        ));
    }
    Ok(target)
}

fn is_loopback_host(host: &str) -> bool {
    if matches!(host, "localhost" | "ip6-localhost" | "ip6-loopback")
        || host.ends_with(".localhost")
    {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_loopback(),
        Ok(IpAddr::V6(v6)) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        Err(_) => parse_non_canonical_ipv4(host).is_some_and(|v4| v4.is_loopback()),
    }
}

pub fn validate_navigation_url(raw_url: &str) -> AppResult<String> {
    let parsed = parse_http_origin(raw_url, "BRW-020")?;
    if let Some(reason) = check_blocked_host(&parsed.host) {
        return Err(err(
            "BRW-021",
            format!(
                "Blocked internal/private browser destination '{}': {reason}",
                parsed.host
            ),
        ));
    }
    Ok(parsed.canonical_origin)
}

fn split_host_and_port<'a>(
    host_port: &'a str,
    code: &'static str,
) -> AppResult<(&'a str, Option<u16>, bool)> {
    let parse_p = |s: &str| {
        s.parse::<u16>()
            .map_err(|_| err(code, format!("Invalid port '{s}' in URL")))
    };
    if let Some(rest) = host_port.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return Err(err(
                code,
                format!("Malformed IPv6 host in URL: '{host_port}'"),
            ));
        };
        if tail.is_empty() {
            return Ok((ipv6, None, true));
        }
        let Some(ps) = tail.strip_prefix(':') else {
            return Err(err(
                code,
                format!("Unexpected trailing characters after IPv6 host: '{host_port}'"),
            ));
        };
        return Ok((ipv6, Some(parse_p(ps)?), true));
    }
    match host_port.rsplit_once(':') {
        Some((h, "")) => Ok((h, None, false)),
        Some((h, ps)) => Ok((h, Some(parse_p(ps)?), false)),
        None => Ok((host_port, None, false)),
    }
}

fn check_blocked_host(host: &str) -> Option<&'static str> {
    if matches!(
        host,
        "localhost" | "ip6-localhost" | "ip6-loopback" | "metadata.google.internal"
    ) || [".localhost", ".local", ".internal", ".home.arpa"]
        .iter()
        .any(|s| host.ends_with(s))
    {
        return Some("loopback or local/internal hostname is not allowed");
    }
    host.parse::<IpAddr>()
        .ok()
        .or_else(|| parse_non_canonical_ipv4(host).map(IpAddr::V4))
        .and_then(check_blocked_ip)
}

pub(crate) fn check_blocked_ip(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => check_blocked_ipv4(v4),
        IpAddr::V6(v6) => check_blocked_ipv6(v6),
    }
}

fn check_blocked_ipv4(v4: Ipv4Addr) -> Option<&'static str> {
    let [a, b, _, _] = v4.octets();
    if v4.is_loopback() {
        Some("loopback IPv4 address (127.0.0.0/8)")
    } else if v4.is_private() {
        Some("RFC1918 private IPv4 address")
    } else if v4.is_link_local() {
        Some("link-local / cloud metadata IPv4 address (169.254.0.0/16)")
    } else if a == 0 {
        Some("unspecified / current-network IPv4 address (0.0.0.0/8)")
    } else if a == 100 && (64..=127).contains(&b) {
        Some("shared CGNAT IPv4 address (100.64.0.0/10)")
    } else if v4.is_broadcast() || v4.is_multicast() || a >= 240 {
        Some("broadcast, multicast, or reserved IPv4 address")
    } else if a == 198 && matches!(b, 18 | 19) {
        Some("benchmarking private IPv4 address (198.18.0.0/15)")
    } else {
        None
    }
}

fn extract_embedded_ipv4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return Some(mapped);
    }
    let [s0, s1, s2, s3, s4, s5, s6, s7] = v6.segments();
    let tail_v4 = Ipv4Addr::new((s6 >> 8) as u8, s6 as u8, (s7 >> 8) as u8, s7 as u8);
    if ([s0, s1, s2, s3, s4, s5] == [0; 6] && !v6.is_unspecified() && !v6.is_loopback())
        || [s0, s1, s2, s3, s4, s5] == [0, 0, 0, 0, 0xffff, 0]
        || [s0, s1, s2, s3, s4, s5] == [0x0064, 0xff9b, 0, 0, 0, 0]
    {
        return Some(tail_v4);
    }
    (s0 == 0x2002).then(|| Ipv4Addr::new((s1 >> 8) as u8, s1 as u8, (s2 >> 8) as u8, s2 as u8))
}

fn check_blocked_ipv6(v6: Ipv6Addr) -> Option<&'static str> {
    if v6.is_loopback() {
        return Some("loopback IPv6 address (::1)");
    }
    if v6.is_unspecified() {
        return Some("unspecified IPv6 address (::)");
    }
    if v6.is_multicast() {
        return Some("multicast IPv6 address");
    }
    if let Some(reason) = extract_embedded_ipv4(v6).and_then(check_blocked_ipv4) {
        return Some(reason);
    }
    let [seg0, seg1, seg2, ..] = v6.segments();
    if (seg0, seg1, seg2) == (0x0064, 0xff9b, 0x0001) {
        Some("local-use NAT64 IPv6 address (64:ff9b:1::/48)")
    } else if (seg0, seg1) == (0x2001, 0x0000) {
        Some("Teredo tunneling IPv6 address (2001::/32)")
    } else if seg0 == 0x2001 && matches!(seg1, 0x0db8 | 0x0002) {
        Some("documentation or benchmarking IPv6 address")
    } else if (seg0 & 0xfe00) == 0xfc00 {
        Some("unique-local private IPv6 address (fc00::/7)")
    } else if (seg0 & 0xffc0) == 0xfe80 {
        Some("link-local IPv6 address (fe80::/10)")
    } else if (seg0 & 0xffc0) == 0xfec0 {
        Some("deprecated site-local IPv6 address (fec0::/10)")
    } else {
        None
    }
}

fn parse_ipv4_component(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        return (!hex.is_empty())
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten();
    }
    if part.len() > 1 && part.starts_with('0') {
        return u32::from_str_radix(part, 8).ok();
    }
    part.parse::<u32>().ok()
}

fn parse_non_canonical_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.split('.').collect();
    if !(1..=4).contains(&parts.len()) {
        return None;
    }
    let vals: Vec<u32> = parts
        .into_iter()
        .map(parse_ipv4_component)
        .collect::<Option<_>>()?;
    let ip_u32 = match vals.as_slice() {
        [a] => *a,
        [a, b] if *a <= 0xff && *b <= 0x00ff_ffff => (a << 24) | b,
        [a, b, c] if *a <= 0xff && *b <= 0xff && *c <= 0xffff => (a << 24) | (b << 16) | c,
        [a, b, c, d] if [*a, *b, *c, *d].iter().all(|&x| x <= 0xff) => {
            (a << 24) | (b << 16) | (c << 8) | d
        }
        _ => return None,
    };
    Some(Ipv4Addr::from(ip_u32))
}

pub fn collect_unpermitted_origins(
    actions: &[BrowserAction],
    permitted: &HashSet<String>,
) -> AppResult<Vec<String>> {
    let (mut missing, mut seen) = (Vec::new(), HashSet::new());
    for action in actions {
        if let BrowserAction::Navigate { url } = action {
            let origin = validate_navigation_url(url)?;
            if !permitted.contains(&origin) && seen.insert(origin.clone()) {
                missing.push(origin);
            }
        }
    }
    Ok(missing)
}

pub fn check_post_action_navigation(
    final_url: &str,
    tab_urls: &[String],
    permitted: &HashSet<String>,
) -> PostNavReview {
    let mut urls = Vec::with_capacity(tab_urls.len() + 1);
    for u in std::iter::once(final_url).chain(tab_urls.iter().map(String::as_str)) {
        let clean = u.trim();
        if !clean.is_empty() && !urls.iter().any(|x| x == clean) {
            urls.push(clean.to_string());
        }
    }
    let (mut unpermitted_origins, mut detected_urls, mut seen) =
        (Vec::new(), Vec::new(), HashSet::new());
    for url in urls {
        if matches!(
            url.to_ascii_lowercase().as_str(),
            "about:blank" | "about:newtab"
        ) {
            continue;
        }
        match validate_navigation_url(&url) {
            Ok(origin) if !permitted.contains(&origin) && seen.insert(origin.clone()) => {
                unpermitted_origins.push(origin);
                detected_urls.push(url);
            }
            Ok(_) => {}
            Err(e) => {
                return PostNavReview::SsrfBlocked {
                    url,
                    reason: e.detail().to_string(),
                }
            }
        }
    }
    if unpermitted_origins.is_empty() {
        PostNavReview::Allowed
    } else {
        PostNavReview::UnpermittedRedirect {
            unpermitted_origins,
            detected_urls,
        }
    }
}

pub fn build_site_access_ask_request(
    conversation_id: &str,
    space_id: Option<String>,
    new_origins: &[String],
    is_post_redirect_review: bool,
) -> AskRequest {
    let joined = new_origins.join(", ");
    let (summary, why_asked, rule_id) = if is_post_redirect_review {
        (
            format!("Browser navigated outside permitted sites to: {joined}"),
            format!("Reviewing post-action navigation: the page or a new tab reached unpermitted site(s) ({joined}). Confirm to allow reading this page and add it to the conversation's permitted sites."),
            "default_site_redirect_review",
        )
    } else {
        let s = if new_origins.len() == 1 {
            format!("Allow browser access to {joined} in this conversation?")
        } else {
            format!(
                "Allow browser access to {} sites ({joined}) in this conversation?",
                new_origins.len()
            )
        };
        (
            s,
            format!("The browser carries your logged-in session. Confirm before visiting new site(s) ({joined}); approval applies to this conversation."),
            "default_site_access",
        )
    };
    AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id,
        kind: AskKind::SiteAccess,
        category: RiskCategory::ExternalSubmit,
        summary,
        why_asked,
        rule_id: Some(rule_id.into()),
        rule_layer: Some(RuleLayer::Default),
        matched_snippet: Some(joined),
        merged_items: new_origins.to_vec(),
        target_url: new_origins.first().cloned(),
        actions_preview: new_origins
            .iter()
            .map(|o| format!("allow-site -> {o}"))
            .collect(),
        created_at: Utc::now().to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s10_blocks_loopback_private_link_local_and_non_http_ssrf_targets() {
        let blocked = [
            "http://127.0.0.1:8080/admin",
            "http://localhost:1421/api/command",
            "https://sub.localhost/secret",
            "http://[::1]:8080/",
            "http://[::ffff:127.0.0.1]/",
            "http://10.0.0.1/internal",
            "http://172.16.0.5/metrics",
            "http://192.168.1.1/router",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/cgnat",
            "http://0.0.0.0/",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://127.1/",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://public.example.com@127.0.0.1/steal",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
        ];

        for url in blocked {
            let err = validate_navigation_url(url)
                .expect_err(&format!("S-10 SSRF policy must block: {url}"));
            assert!(
                err.code() == "BRW-020" || err.code() == "BRW-021",
                "unexpected error code for `{url}`: {}",
                err.code()
            );
        }

        // Public origins are allowed and normalized cleanly.
        assert_eq!(
            validate_navigation_url("https://docs.rs:443/tokio/latest").expect("docs.rs"),
            "https://docs.rs"
        );
        assert_eq!(
            validate_navigation_url("http://example.com:80/path").expect("example.com"),
            "http://example.com"
        );
        assert_eq!(
            validate_navigation_url("https://api.example.com:8443/v1").expect("custom port"),
            "https://api.example.com:8443"
        );
    }

    #[test]
    fn s10_merges_multiple_new_origins_and_detects_unpermitted_redirects_across_tabs() {
        let mut permitted = HashSet::new();
        permitted.insert("https://a.example.com".to_string());

        let actions = vec![
            BrowserAction::Navigate {
                url: "https://a.example.com/start".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://b.example.com/page1".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://c.example.com/page2".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://b.example.com/page3".to_string(),
            },
        ];

        let missing = collect_unpermitted_origins(&actions, &permitted).expect("collect origins");
        assert_eq!(
            missing,
            vec![
                "https://b.example.com".to_string(),
                "https://c.example.com".to_string(),
            ]
        );

        let ask =
            build_site_access_ask_request("conv-1", Some("sp-1".to_string()), &missing, false);
        assert_eq!(ask.kind, AskKind::SiteAccess);
        assert_eq!(ask.merged_items, missing);
        assert_eq!(ask.rule_layer, Some(RuleLayer::Default));

        // Post-action redirect on top-level URL or background tab triggers UnpermittedRedirect.
        let top_redirect = check_post_action_navigation(
            "https://evil.example.org/exfil?q=secret",
            &["https://a.example.com/start".to_string()],
            &permitted,
        );
        assert!(matches!(
            top_redirect,
            PostNavReview::UnpermittedRedirect { ref unpermitted_origins, .. }
                if unpermitted_origins == &vec!["https://evil.example.org".to_string()]
        ));

        let tab_redirect = check_post_action_navigation(
            "https://a.example.com/start",
            &[
                "https://a.example.com/start".to_string(),
                "https://tracker.example.net/pixel".to_string(),
            ],
            &permitted,
        );
        assert!(matches!(
            tab_redirect,
            PostNavReview::UnpermittedRedirect { ref unpermitted_origins, .. }
                if unpermitted_origins == &vec!["https://tracker.example.net".to_string()]
        ));

        let ssrf_redirect = check_post_action_navigation(
            "https://a.example.com/start",
            &["http://127.0.0.1:1421/api/command".to_string()],
            &permitted,
        );
        assert!(matches!(ssrf_redirect, PostNavReview::SsrfBlocked { .. }));
    }

    #[test]
    fn p1_2_blocks_ipv6_zone_ids_ipv4_compatible_nat64_and_6to4_ssrf_bypasses() {
        let bypass_vectors = [
            "http://[fe80::1%25en0]/",
            "http://[::ffff:169.254.169.254%25lo0]/latest/meta-data/",
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://[::169.254.169.254]/latest/meta-data/",
            "http://[::127.0.0.1]/v1",
            "http://[64:ff9b::169.254.169.254]/latest/meta-data/",
            "http://[64:ff9b:1::1]/v1",
            "http://[2002:a9fe:a9fe::1]/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://[not-a-valid-ipv6]/v1",
        ];
        for url in bypass_vectors {
            let nav_err = validate_navigation_url(url)
                .expect_err(&format!("navigation SSRF guard must reject {url}"));
            assert!(matches!(nav_err.code(), "BRW-020" | "BRW-021"));

            let out_err = validate_outbound_url(url, None, "NET-040", "NET-041")
                .expect_err(&format!("outbound SSRF guard must reject {url}"));
            assert!(matches!(out_err.code(), "NET-040" | "NET-041"));

            if url != "http://[::127.0.0.1]/v1" {
                let gw_err = validate_gateway_config_url(url)
                    .expect_err(&format!("save_config SSRF guard must reject {url}"));
                assert!(matches!(gw_err.code(), "NET-040" | "NET-041"));
            }
        }
        // Also reject IPv4-compatible loopback on save_config unless canonical loopback (`::1` or `::ffff:127.0.0.1`)
        assert!(validate_gateway_config_url("http://[::127.0.0.1]/v1").is_err());
    }

    #[test]
    fn ce12_blocks_ipv6_teredo_and_site_local_and_holds_randomized_ip_invariants() {
        fn splitmix64(state: &mut u64) -> u64 {
            *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = *state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        let explicit = [
            "http://[2001::1]/",
            "https://[2001:0000:4136:e378:8000:63bf:3fff:fdd2]:8443/v1",
            "http://[2001:0:0:0:0:ffff:7f00:1]/",
            "http://[fec0::1]/",
            "https://[feff:ffff:ffff:ffff::1]/",
        ];
        for url in explicit {
            assert_eq!(
                validate_navigation_url(url).expect_err(url).code(),
                "BRW-021"
            );
            assert_eq!(
                validate_outbound_url(url, None, "NET-040", "NET-041")
                    .expect_err(url)
                    .code(),
                "NET-041"
            );
            assert_eq!(
                validate_gateway_config_url(url).expect_err(url).code(),
                "NET-041"
            );
        }

        let mut seed = 0x2026_1204_ce12_0001_u64;
        for step in 0..256_usize {
            let r1 = splitmix64(&mut seed);
            let r2 = splitmix64(&mut seed);
            let low96_a = (r1 >> 48) as u16;
            let low96_b = (r1 >> 32) as u16;
            let low96_c = (r1 >> 16) as u16;
            let low96_d = r1 as u16;
            let low96_e = (r2 >> 16) as u16;
            let low96_f = r2 as u16;

            // Randomized Teredo (`2001:0000::/32`), site-local (`fec0::/10`), ULA (`fc00::/7`),
            // link-local (`fe80::/10`), local-use NAT64 (`64:ff9b:1::/48`), and embedded RFC1918/IMDS.
            let teredo = Ipv6Addr::new(
                0x2001, 0x0000, low96_a, low96_b, low96_c, low96_d, low96_e, low96_f,
            );
            let site_local = Ipv6Addr::new(
                0xfec0 | (low96_a & 0x003f),
                low96_b,
                low96_c,
                low96_d,
                low96_e,
                low96_f,
                (r2 >> 32) as u16,
                (r2 >> 48) as u16,
            );
            let ula = Ipv6Addr::new(
                0xfc00 | (low96_a & 0x01ff),
                low96_b,
                low96_c,
                low96_d,
                low96_e,
                low96_f,
                1,
                1,
            );
            let link_local_v6 = Ipv6Addr::new(
                0xfe80 | (low96_a & 0x003f),
                low96_b,
                low96_c,
                low96_d,
                low96_e,
                low96_f,
                1,
                1,
            );
            let blocked_v4 = match step % 8 {
                0 => Ipv4Addr::new(10, (r1 >> 16) as u8, (r1 >> 8) as u8, r1 as u8),
                1 => Ipv4Addr::new(172, 16 + ((r1 as u8) & 0x0f), (r1 >> 8) as u8, r2 as u8),
                2 => Ipv4Addr::new(192, 168, (r1 >> 8) as u8, r1 as u8),
                3 => Ipv4Addr::new(169, 254, (r1 >> 8) as u8, r1 as u8),
                4 => Ipv4Addr::new(100, 64 + ((r1 as u8) & 0x3f), (r1 >> 8) as u8, r2 as u8),
                5 => Ipv4Addr::new(198, 18 + ((r1 as u8) & 1), (r1 >> 8) as u8, r2 as u8),
                6 => Ipv4Addr::new(0, (r1 >> 16) as u8, (r1 >> 8) as u8, r1 as u8),
                _ => Ipv4Addr::new(224 + ((r1 as u8) & 0x1f), (r1 >> 8) as u8, r2 as u8, 1),
            };
            let nat64 = Ipv6Addr::new(
                0x0064,
                0xff9b,
                0,
                0,
                0,
                0,
                u16::from_be_bytes([blocked_v4.octets()[0], blocked_v4.octets()[1]]),
                u16::from_be_bytes([blocked_v4.octets()[2], blocked_v4.octets()[3]]),
            );

            for ip in [
                IpAddr::V6(teredo),
                IpAddr::V6(site_local),
                IpAddr::V6(ula),
                IpAddr::V6(link_local_v6),
                IpAddr::V6(nat64),
                IpAddr::V4(blocked_v4),
            ] {
                let url = match ip {
                    IpAddr::V4(v4) => format!("http://{v4}:8080/check"),
                    IpAddr::V6(v6) => format!("http://[{v6}]:8080/check"),
                };
                assert!(
                    validate_navigation_url(&url).is_err(),
                    "step {step}: navigation policy must block {url}"
                );
                assert!(
                    validate_outbound_url(&url, None, "NET-040", "NET-041").is_err(),
                    "step {step}: outbound policy must block {url}"
                );
                assert!(
                    validate_gateway_config_url(&url).is_err(),
                    "step {step}: gateway config policy must block {url}"
                );
            }

            // Public global unicast IPv6 (`2606:4700::/32` and `2001:4860::/32`) must remain allowed.
            let pub_v6 = if step % 2 == 0 {
                Ipv6Addr::new(0x2606, 0x4700, low96_a, low96_b, low96_c, low96_d, 1, 1)
            } else {
                Ipv6Addr::new(0x2001, 0x4860, low96_a, low96_b, low96_c, low96_d, 1, 8888)
            };
            let pub_url = format!("https://[{pub_v6}]/ok");
            assert!(
                validate_navigation_url(&pub_url).is_ok(),
                "step {step}: public unicast {pub_url} must be allowed"
            );
            assert!(
                validate_outbound_url(&pub_url, None, "NET-040", "NET-041").is_ok(),
                "step {step}: public unicast {pub_url} must be allowed"
            );
        }
    }
}

#[cfg(test)]
#[path = "site_policy_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "site_policy_formal_tests.rs"]
mod formal_kani;
