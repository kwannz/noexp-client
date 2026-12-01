use std::collections::HashSet;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, AskRequest, AskKind, BrowserAction, ErrorClass, RiskCategory,
    RuleLayer,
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

/// Parses an HTTP(S) URL into its canonical scheme, host, effective port, and origin string.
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

fn matches_saved_gateway(
    target: &ParsedHttpOrigin,
    saved_gateway_url: Option<&str>,
    invalid_code: &'static str,
) -> bool {
    let Some(saved_raw) = saved_gateway_url else {
        return false;
    };
    let saved_trimmed = saved_raw.trim();
    if saved_trimmed.is_empty() {
        return false;
    }
    match parse_http_origin(saved_trimmed, invalid_code) {
        Ok(saved) => target.same_origin(&saved),
        Err(_) => false,
    }
}

/// Validates a server-side outbound HTTP(S) target (gateway connection test)
/// against the shared SSRF address policy (D8a). Loopback/private/link-local targets are
/// blocked with `blocked_code` unless `(scheme, host, port)` matches `saved_gateway_url`.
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

    if matches_saved_gateway(&target, saved_gateway_url, invalid_code) {
        return Ok(target);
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

/// Async outbound URL policy check with DNS resolution (4.5 / D8a):
/// runs lexical validation first, exempts exact saved-gateway origins, and resolves
/// domain names via `resolver` so any domain resolving to a blocked IP (loopback,
/// RFC1918 private, link-local, CGNAT, multicast/reserved) receives the exact same
/// `blocked_code` (`NET-041`) rejection as specifying that IP directly.
pub async fn validate_outbound_url_with_resolver<F, Fut>(
    raw_url: &str,
    saved_gateway_url: Option<&str>,
    invalid_code: &'static str,
    blocked_code: &'static str,
    resolver: F,
) -> AppResult<ParsedHttpOrigin>
where
    F: FnOnce(String, u16) -> Fut,
    Fut: Future<Output = Result<Vec<IpAddr>, String>>,
{
    let target = validate_outbound_url(raw_url, saved_gateway_url, invalid_code, blocked_code)?;
    if matches_saved_gateway(&target, saved_gateway_url, invalid_code) {
        return Ok(target);
    }
    // Literal IP addresses were already validated by `validate_outbound_url`.
    if target.host.parse::<IpAddr>().is_ok() || parse_non_canonical_ipv4(&target.host).is_some() {
        return Ok(target);
    }

    let resolved_ips = resolver(target.host.clone(), target.port)
        .await
        .map_err(|reason| {
            AppError::coded(
                invalid_code,
                ErrorClass::Transient,
                format!(
                    "DNS resolution failed for outbound host '{}' (port {}): {reason}",
                    target.host, target.port
                ),
            )
        })?;
    if resolved_ips.is_empty() {
        return Err(AppError::coded(
            invalid_code,
            ErrorClass::Transient,
            format!(
                "DNS resolution returned no addresses for outbound host '{}'",
                target.host
            ),
        ));
    }

    for ip in resolved_ips {
        if let Some(reason) = check_blocked_ip(ip) {
            return Err(AppError::coded(
                blocked_code,
                ErrorClass::UserFixable,
                format!(
                    "Blocked outbound request to internal/private destination '{}' (port {}): DNS resolved to {ip} ({reason})",
                    target.host, target.port
                ),
            ));
        }
    }

    Ok(target)
}

/// Validates a browser navigation URL against SSRF / private-network / non-HTTP(S) rules
/// and returns its canonical origin (`scheme://host[:port]`, omitting default `:80`/`:443`).
pub fn validate_navigation_url(raw_url: &str) -> AppResult<String> {
    let parsed = parse_http_origin(raw_url, "BRW-020")?;
    if let Some(reason) = check_blocked_host(&parsed.host) {
        return Err(AppError::coded(
            "BRW-021",
            ErrorClass::UserFixable,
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

fn check_blocked_host(host: &str) -> Option<&'static str> {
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

/// Validates every `Navigate` action against SSRF/private-network rules and returns
/// all unique origins not yet present in `permitted_origins` (Section 6.7 / S-10).
pub fn collect_unpermitted_origins(
    actions: &[BrowserAction],
    permitted_origins: &HashSet<String>,
) -> AppResult<Vec<String>> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    for action in actions {
        if let BrowserAction::Navigate { url } = action {
            let origin = validate_navigation_url(url)?;
            if !permitted_origins.contains(&origin) && seen.insert(origin.clone()) {
                missing.push(origin);
            }
        }
    }
    Ok(missing)
}

/// Checks post-action top-level URL and all open tab URLs against SSRF rules and the
/// conversation's permitted origins (`Reviewing` step, Section 6.7 / S-09 / S-10).
pub fn check_post_action_navigation(
    final_url: &str,
    tab_urls: &[String],
    permitted_origins: &HashSet<String>,
) -> PostNavReview {
    let mut urls_to_check = Vec::with_capacity(tab_urls.len() + 1);
    if !final_url.trim().is_empty() {
        urls_to_check.push(final_url.trim().to_string());
    }
    for u in tab_urls {
        let clean = u.trim();
        if !clean.is_empty() && !urls_to_check.iter().any(|x| x == clean) {
            urls_to_check.push(clean.to_string());
        }
    }

    let mut unpermitted_origins = Vec::new();
    let mut detected_urls = Vec::new();
    let mut seen = HashSet::new();

    for url in urls_to_check {
        let lower = url.to_ascii_lowercase();
        if lower == "about:blank" || lower == "about:newtab" {
            continue;
        }
        match validate_navigation_url(&url) {
            Ok(origin) => {
                if !permitted_origins.contains(&origin) && seen.insert(origin.clone()) {
                    unpermitted_origins.push(origin);
                    detected_urls.push(url);
                }
            }
            Err(err) => {
                return PostNavReview::SsrfBlocked {
                    url,
                    reason: err.detail().to_string(),
                };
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

/// Builds a single merged Section 6.2 `AskRequest` (`AskKind::SiteAccess`)
/// asking the user to approve one or more new site origins for this conversation.
pub fn build_site_access_ask_request(
    conversation_id: &str,
    space_id: Option<String>,
    new_origins: &[String],
    is_post_redirect_review: bool,
) -> AskRequest {
    let joined = new_origins.join(", ");
    let summary = if is_post_redirect_review {
        format!("Browser navigated outside permitted sites to: {joined}")
    } else if new_origins.len() == 1 {
        format!("Allow browser access to {joined} in this conversation?")
    } else {
        format!(
            "Allow browser access to {} sites ({joined}) in this conversation?",
            new_origins.len()
        )
    };
    let why_asked = if is_post_redirect_review {
        format!(
            "Reviewing post-action navigation: the page or a new tab reached unpermitted site(s) ({joined}). Confirm to allow reading this page and add it to the conversation's permitted sites."
        )
    } else {
        format!(
            "The browser carries your logged-in session. Confirm before visiting new site(s) ({joined}); approval applies to this conversation."
        )
    };
    let actions_preview: Vec<String> = new_origins
        .iter()
        .map(|origin| format!("allow-site -> {origin}"))
        .collect();

    AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id,
        kind: AskKind::SiteAccess,
        category: RiskCategory::ExternalSubmit,
        summary,
        why_asked,
        rule_id: Some(if is_post_redirect_review {
            "default_site_redirect_review".to_string()
        } else {
            "default_site_access".to_string()
        }),
        rule_layer: Some(RuleLayer::Default),
        matched_snippet: Some(joined),
        merged_items: new_origins.to_vec(),
        target_url: new_origins.first().cloned(),
        actions_preview,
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

        let ask = build_site_access_ask_request("conv-1", Some("sp-1".to_string()), &missing, false);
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
    fn outbound_dns_policy_blocks_domains_resolving_to_internal_ips_and_allows_public_or_saved() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            // Domain resolving to public + loopback must be blocked with NET-041
            let err = validate_outbound_url_with_resolver(
                "https://mixed.example.test/v1",
                None,
                "NET-040",
                "NET-041",
                |_host, _port| async {
                    Ok(vec![
                        IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
                        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
                    ])
                },
            )
            .await
            .expect_err("mixed public+loopback must be rejected");
            assert_eq!(err.code(), "NET-041");

            // Domain resolving purely to public IP is allowed
            let ok = validate_outbound_url_with_resolver(
                "https://api.example.test/v1",
                None,
                "NET-040",
                "NET-041",
                |_host, _port| async { Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]) },
            )
            .await
            .expect("public IP allowed");
            assert_eq!(ok.canonical_origin, "https://api.example.test");

            // Exact saved gateway origin is exempted without blocking
            let saved_ok = validate_outbound_url_with_resolver(
                "http://local-gw.example.test:8080/v1",
                Some("http://local-gw.example.test:8080/v1"),
                "NET-040",
                "NET-041",
                |_host, _port| async { Ok(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))]) },
            )
            .await
            .expect("exact saved gateway allowed");
            assert_eq!(saved_ok.canonical_origin, "http://local-gw.example.test:8080");
        });
    }
}
