//! 职责：定义多模型供应商配置、模型目标解析与供应商配置安全校验（计划 04 / M1）。
//! 边界与依赖：位于 `crates/kernel`，仅依赖 `serde`/`ts-rs` 与内核错误类型，不访问存储、网络或配置落盘。
//! 核心不变量：非 NOEXP 模型统一规约为 `<provider_id>/<upstream_model_id>`，裸模型 ID 归属 `noexp`；供应商地址强制 HTTPS 并拦截 SSRF；同一 origin 重复注册返回 `CFG-012`。

use std::collections::BTreeSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{AppError, AppResult};
use crate::types::GlobalConfig;

pub const NOEXP_PROVIDER_ID: &str = "noexp";
pub const BUILTIN_DEEPSEEK_PROVIDER_ID: &str = "deepseek";
pub const DEFAULT_DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com/v1";

const CFG_INVALID_PROVIDER_ID: &str = "CFG-010";
const CFG_INVALID_PROVIDER_URL: &str = "CFG-011";
pub const CFG_DUPLICATE_PROVIDER_ORIGIN: &str = "CFG-012";
const PROVIDER_ID_MAX_LEN: usize = 64;
const HTTPS_DEFAULT_PORT: u16 = 443;

/// Wire dialect a provider speaks. NOEXP keeps the Responses API; DeepSeek and other
/// OpenAI-compatible providers use Chat Completions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProviderApiKind {
    #[default]
    #[serde(rename = "openai_completions")]
    #[ts(rename = "openai_completions")]
    OpenAiCompletions,
    #[serde(rename = "openai_responses")]
    #[ts(rename = "openai_responses")]
    OpenAiResponses,
}

/// One external model provider. `api_key` is populated only for the settings write path;
/// read paths must clear it and expose `has_api_key` instead.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_kind: ProviderApiKind,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub has_api_key: bool,
}

impl fmt::Debug for ModelProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelProviderConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_kind", &self.api_kind)
            .field("enabled", &self.enabled)
            .field("api_key", &"[REDACTED]")
            .field("has_api_key", &self.has_api_key)
            .finish()
    }
}

fn default_enabled() -> bool {
    true
}

/// The NOEXP gateway is the implicit owner of every model ID without a provider prefix.
pub fn default_provider_id() -> String {
    NOEXP_PROVIDER_ID.to_string()
}

/// A model selection resolved to its provider and the provider's own upstream model ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedModelTarget {
    pub provider_id: String,
    pub upstream_model_id: String,
}

impl ResolvedModelTarget {
    /// Canonical wire form: NOEXP stays bare for backward compatibility; every other
    /// provider always carries its `<provider_id>/` prefix.
    pub fn canonical_model_id(&self) -> String {
        if self.provider_id == NOEXP_PROVIDER_ID {
            self.upstream_model_id.clone()
        } else {
            format!("{}/{}", self.provider_id, self.upstream_model_id)
        }
    }

    pub fn is_noexp(&self) -> bool {
        self.provider_id == NOEXP_PROVIDER_ID
    }
}

/// Resolves a model ID against the configured providers. A bare ID belongs to NOEXP; an
/// explicit `noexp/` prefix is stripped; a prefix belonging to a configured provider (the
/// built-in DeepSeek provider always counts) names that provider. Any other slash-bearing
/// ID stays a NOEXP upstream ID so pre-existing slash-capable gateway model IDs keep working.
pub fn resolve_model_target(config: &GlobalConfig, model_id: &str) -> ResolvedModelTarget {
    let raw = model_id.trim();
    if let Some((prefix, upstream)) = raw.split_once('/') {
        if !upstream.is_empty() && prefix == NOEXP_PROVIDER_ID {
            return ResolvedModelTarget {
                provider_id: NOEXP_PROVIDER_ID.to_string(),
                upstream_model_id: upstream.to_string(),
            };
        }
        if !upstream.is_empty() && is_configured_non_noexp_provider(config, prefix) {
            return ResolvedModelTarget {
                provider_id: prefix.to_string(),
                upstream_model_id: upstream.to_string(),
            };
        }
    }
    ResolvedModelTarget {
        provider_id: NOEXP_PROVIDER_ID.to_string(),
        upstream_model_id: raw.to_string(),
    }
}

fn is_configured_non_noexp_provider(config: &GlobalConfig, id: &str) -> bool {
    id == BUILTIN_DEEPSEEK_PROVIDER_ID
        || config
            .providers
            .iter()
            .any(|provider| provider.id == id && provider.id != NOEXP_PROVIDER_ID)
}

fn provider_id_error(detail: impl Into<String>) -> AppError {
    AppError::coded(
        CFG_INVALID_PROVIDER_ID,
        crate::ErrorClass::UserFixable,
        detail,
    )
}

/// Validates a provider ID: 1–64 lowercase ASCII letters, digits, `-` or `_`, starting with
/// a letter or digit. `noexp` is reserved for the built-in gateway and cannot be shadowed.
pub fn validate_provider_id(id: &str) -> AppResult<()> {
    if id.is_empty() || id.len() > PROVIDER_ID_MAX_LEN {
        return Err(provider_id_error(format!(
            "Provider ID must be 1-{PROVIDER_ID_MAX_LEN} characters"
        )));
    }
    if !id
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(provider_id_error(
            "Provider ID must use lowercase ASCII letters, digits, '-' or '_', starting with a letter or digit",
        ));
    }
    if id == NOEXP_PROVIDER_ID {
        return Err(provider_id_error(
            "Provider ID 'noexp' is reserved for the built-in gateway",
        ));
    }
    Ok(())
}

fn provider_url_error(detail: impl Into<String>) -> AppError {
    AppError::coded(
        CFG_INVALID_PROVIDER_URL,
        crate::ErrorClass::UserFixable,
        format!("Invalid provider base URL: {}", detail.into()),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProviderUrl {
    origin: String,
    normalized: String,
}

/// Validates and canonicalizes a provider base URL. Only HTTPS is accepted; credentials in
/// the URL, fragments, queries, loopback, private, link-local, CGNAT, metadata and tunnelled
/// IP literals are rejected. DNS names are blocked for known internal suffixes; the net
/// connector still pins the resolved public IP to close the rebinding window.
pub fn normalize_provider_base_url(raw_url: &str) -> AppResult<String> {
    Ok(parse_provider_url(raw_url)?.normalized)
}

fn parse_provider_url(raw_url: &str) -> AppResult<ProviderUrl> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(provider_url_error("URL cannot be empty"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(provider_url_error(
            "URL must not contain whitespace or control characters",
        ));
    }
    let Some((scheme, after_scheme)) = trimmed.split_once("://") else {
        return Err(provider_url_error("URL must start with https://"));
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(provider_url_error("Only HTTPS provider URLs are allowed"));
    }

    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() {
        return Err(provider_url_error("URL is missing a host"));
    }
    if authority.contains('@') {
        return Err(provider_url_error(
            "Credentials in provider URLs are not allowed",
        ));
    }

    let (host_raw, port, bracketed) = split_host_and_port(authority)?;
    let formatted_host = if bracketed {
        let ipv6 = host_raw
            .parse::<Ipv6Addr>()
            .map_err(|_| provider_url_error("Malformed bracketed IPv6 host"))?;
        if let Some(reason) = blocked_ipv6_reason(ipv6) {
            return Err(provider_url_error(format!(
                "Blocked internal/private provider host '[{ipv6}]': {reason}"
            )));
        }
        format!("[{ipv6}]")
    } else {
        let host = canonical_host(host_raw)?;
        if let Some(reason) = blocked_host_reason(&host) {
            return Err(provider_url_error(format!(
                "Blocked internal/private provider host '{host}': {reason}"
            )));
        }
        if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        }
    };

    let rest = &after_scheme[authority_end..];
    if rest.contains('#') {
        return Err(provider_url_error("URL fragments are not allowed"));
    }
    if rest.contains('?') {
        return Err(provider_url_error("URL query strings are not allowed"));
    }
    let path = rest.trim_end_matches('/');
    if !path.is_empty() && !path.starts_with('/') {
        return Err(provider_url_error("URL path must start with '/'"));
    }
    if path.contains('\\') {
        return Err(provider_url_error("Backslashes are not allowed in URLs"));
    }

    let origin = if port == HTTPS_DEFAULT_PORT {
        format!("https://{formatted_host}")
    } else {
        format!("https://{formatted_host}:{port}")
    };
    Ok(ProviderUrl {
        normalized: format!("{origin}{path}"),
        origin,
    })
}

fn split_host_and_port(host_port: &str) -> AppResult<(&str, u16, bool)> {
    if let Some(rest) = host_port.strip_prefix('[') {
        let (ipv6, tail) = rest
            .split_once(']')
            .ok_or_else(|| provider_url_error("Malformed bracketed IPv6 host"))?;
        if ipv6.contains('%') {
            return Err(provider_url_error("IPv6 zone identifiers are not allowed"));
        }
        let port = match tail {
            "" => HTTPS_DEFAULT_PORT,
            _ => {
                let raw_port = tail
                    .strip_prefix(':')
                    .ok_or_else(|| provider_url_error("Unexpected characters after IPv6 host"))?;
                parse_port(raw_port)?
            }
        };
        return Ok((ipv6, port, true));
    }
    if host_port.matches(':').count() > 1 {
        return Err(provider_url_error(
            "IPv6 provider hosts must be enclosed in brackets",
        ));
    }
    match host_port.rsplit_once(':') {
        Some((_, "")) => Err(provider_url_error("URL port cannot be empty")),
        Some((host, raw_port)) => Ok((host, parse_port(raw_port)?, false)),
        None => Ok((host_port, HTTPS_DEFAULT_PORT, false)),
    }
}

fn parse_port(raw: &str) -> AppResult<u16> {
    if raw.is_empty() || !raw.chars().all(|c| c.is_ascii_digit()) {
        return Err(provider_url_error(format!("Invalid port '{raw}'")));
    }
    match raw.parse::<u16>() {
        Ok(0) | Err(_) => Err(provider_url_error(format!("Invalid port '{raw}'"))),
        Ok(port) => Ok(port),
    }
}

fn canonical_host(raw: &str) -> AppResult<String> {
    let host = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err(provider_url_error("URL is missing a host"));
    }
    if host.len() > 253
        || host
            .chars()
            .any(|c| c == '%' || c == '\\' || c == '[' || c == ']')
    {
        return Err(provider_url_error(format!("Invalid host '{raw}'")));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    // Numeric hosts such as 2130706433 or 0x7f000001 resolve to addresses; canonicalize
    // them before the private/loopback check instead of treating them as DNS names.
    if let Some(ip) = parse_non_canonical_ipv4(&host) {
        return Ok(ip.to_string());
    }
    if !host.contains('.') {
        return Err(provider_url_error(
            "Provider host must be a public fully-qualified domain name or IP address",
        ));
    }
    if !host.split('.').all(valid_hostname_label) {
        return Err(provider_url_error(format!("Invalid host '{raw}'")));
    }
    Ok(host)
}

fn valid_hostname_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn blocked_host_reason(host: &str) -> Option<&'static str> {
    if matches!(
        host,
        "localhost" | "ip6-localhost" | "ip6-loopback" | "metadata.google.internal"
    ) || [".localhost", ".local", ".internal", ".home.arpa", ".lan"]
        .iter()
        .any(|suffix| host.ends_with(suffix))
    {
        return Some("loopback or local/internal hostname is not allowed");
    }
    host.parse::<IpAddr>()
        .ok()
        .and_then(blocked_ip_reason)
        .or_else(|| parse_non_canonical_ipv4(host).and_then(blocked_ipv4_reason))
}

fn blocked_ip_reason(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => blocked_ipv4_reason(v4),
        IpAddr::V6(v6) => blocked_ipv6_reason(v6),
    }
}

fn blocked_ipv4_reason(v4: Ipv4Addr) -> Option<&'static str> {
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

fn blocked_ipv6_reason(v6: Ipv6Addr) -> Option<&'static str> {
    if v6.is_loopback() {
        return Some("loopback IPv6 address (::1)");
    }
    if v6.is_unspecified() {
        return Some("unspecified IPv6 address (::)");
    }
    if v6.is_multicast() {
        return Some("multicast IPv6 address");
    }
    if let Some(reason) = extract_embedded_ipv4(v6).and_then(blocked_ipv4_reason) {
        return Some(reason);
    }
    let [seg0, seg1, seg2, ..] = v6.segments();
    if (seg0, seg1, seg2) == (0x0064, 0xff9b, 0x0001) {
        Some("local-use NAT64 IPv6 address (64:ff9b:1::/48)")
    } else if (seg0, seg1) == (0x2001, 0x0000) {
        Some("Teredo tunnelling IPv6 address (2001::/32)")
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

/// Rejects two providers that share a canonical origin, even when their paths differ.
/// Different ports are distinct origins. Returns `CFG-012` naming both provider IDs.
pub fn validate_provider_origins(providers: &[ModelProviderConfig]) -> AppResult<()> {
    let mut seen: Vec<(String, &str)> =
        vec![(crate::types::GATEWAY_ORIGIN.to_string(), NOEXP_PROVIDER_ID)];
    for provider in providers {
        let origin = parse_provider_url(&provider.base_url)?.origin;
        if let Some((_, other_id)) = seen.iter().find(|(seen, _)| *seen == origin) {
            return Err(AppError::coded(
                CFG_DUPLICATE_PROVIDER_ORIGIN,
                crate::ErrorClass::UserFixable,
                format!(
                    "Providers '{}' and '{}' use the same origin '{}'",
                    other_id, provider.id, origin
                ),
            ));
        }
        seen.push((origin, provider.id.as_str()));
    }
    Ok(())
}

/// Validates the whole provider list: IDs are unique and well-formed, every base URL is a
/// safe HTTPS endpoint, and no two providers share an origin.
pub fn validate_model_providers(providers: &[ModelProviderConfig]) -> AppResult<()> {
    let mut ids = BTreeSet::new();
    for provider in providers {
        validate_provider_id(&provider.id)?;
        normalize_provider_base_url(&provider.base_url)?;
        if !ids.insert(provider.id.as_str()) {
            return Err(provider_id_error(format!(
                "Duplicate provider ID '{}'",
                provider.id
            )));
        }
    }
    validate_provider_origins(providers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn provider(id: &str, base_url: &str) -> ModelProviderConfig {
        ModelProviderConfig {
            id: id.to_string(),
            name: id.to_string(),
            base_url: base_url.to_string(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        }
    }

    fn config_with(id: &str) -> GlobalConfig {
        let mut config = GlobalConfig::default();
        config.providers = vec![provider(id, &format!("https://{id}.example.com/v1"))];
        config
    }

    fn valid_provider_id_strategy() -> impl Strategy<Value = String> {
        "[a-z][a-z0-9_-]{0,31}".prop_filter("noexp is reserved", |id| id != NOEXP_PROVIDER_ID)
    }

    fn model_segment_strategy() -> impl Strategy<Value = String> {
        "[A-Za-z0-9][A-Za-z0-9._:-]{0,31}"
    }

    #[test]
    fn provider_ids_reject_reserved_uppercase_and_invalid_characters() {
        for valid in ["deepseek", "my-provider_2", "a", "0provider"] {
            assert!(validate_provider_id(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "",
            "noexp",
            "DeepSeek",
            "-deepseek",
            "deep seek",
            "deep/seek",
            "deep.seek",
            &"a".repeat(PROVIDER_ID_MAX_LEN + 1),
        ] {
            assert!(validate_provider_id(invalid).is_err(), "{invalid:?}");
        }
        assert_eq!(
            validate_provider_id("noexp").unwrap_err().code(),
            CFG_INVALID_PROVIDER_ID
        );
    }

    #[test]
    fn provider_urls_are_canonicalized_to_their_origin_and_path() {
        assert_eq!(
            normalize_provider_base_url(DEFAULT_DEEPSEEK_BASE_URL).unwrap(),
            DEFAULT_DEEPSEEK_BASE_URL
        );
        assert_eq!(
            normalize_provider_base_url(" HTTPS://API.DeepSeek.com.:443/v1/ ").unwrap(),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_provider_base_url("https://api.example.com:8443/v1/").unwrap(),
            "https://api.example.com:8443/v1"
        );
        assert_eq!(
            normalize_provider_base_url("https://api.example.com").unwrap(),
            "https://api.example.com"
        );
    }

    #[test]
    fn provider_urls_reject_plain_http_credentials_and_ssrf_targets() {
        for url in [
            "http://api.deepseek.com/v1",
            "ftp://api.deepseek.com/v1",
            "api.deepseek.com/v1",
            "https://user:pass@api.deepseek.com/v1",
            "https://",
            "https://localhost/v1",
            "https://metadata.google.internal/v1",
            "https://redis.internal/v1",
            "https://printer.local/v1",
            "https://127.0.0.1/v1",
            "https://10.1.2.3/v1",
            "https://192.168.1.1/v1",
            "https://172.16.0.1/v1",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/v1",
            "https://0.0.0.0/v1",
            "https://2130706433/v1",
            "https://0x7f000001/v1",
            "https://0177.0.0.1/v1",
            "https://[::1]/v1",
            "https://[::ffff:127.0.0.1]/v1",
            "https://[64:ff9b::169.254.169.254]/v1",
            "https://[2002:7f00:1::]/v1",
            "https://[2001::1]/v1",
            "https://api.example.com/v1#fragment",
            "https://api.example.com/v1?token=secret",
            "https://api.example.com/v1\\..\\admin",
        ] {
            assert!(
                normalize_provider_base_url(url).is_err(),
                "SSRF/URL policy must reject {url}"
            );
        }
    }

    #[test]
    fn duplicate_origins_return_cfg_012_but_distinct_ports_are_allowed() {
        let duplicates = vec![
            provider("alpha", "https://api.example.com/v1"),
            provider("beta", "https://API.example.com:443/other"),
        ];
        let error = validate_provider_origins(&duplicates).unwrap_err();
        assert_eq!(error.code(), CFG_DUPLICATE_PROVIDER_ORIGIN);

        let distinct = vec![
            provider("alpha", "https://api.example.com/v1"),
            provider("beta", "https://api.example.com:8443/v1"),
            provider("gamma", "https://other.example.com/v1"),
        ];
        assert!(validate_provider_origins(&distinct).is_ok());
    }

    #[test]
    fn whole_provider_list_rejects_duplicate_ids_before_origin_checks() {
        let providers = vec![
            provider("alpha", "https://one.example.com/v1"),
            provider("alpha", "https://two.example.com/v1"),
        ];
        assert_eq!(
            validate_model_providers(&providers).unwrap_err().code(),
            CFG_INVALID_PROVIDER_ID
        );
    }

    #[test]
    fn resolve_model_target_routes_bare_explicit_and_configured_models() {
        let mut config = config_with("custom");
        config
            .providers
            .push(provider("deepseek", "https://api.deepseek.com/v1"));

        let bare = resolve_model_target(&config, "gpt-6.1-terra");
        assert_eq!(bare.provider_id, NOEXP_PROVIDER_ID);
        assert_eq!(bare.upstream_model_id, "gpt-6.1-terra");
        assert_eq!(bare.canonical_model_id(), "gpt-6.1-terra");

        let explicit_noexp = resolve_model_target(&config, "noexp/gpt-6.1-terra");
        assert_eq!(explicit_noexp.provider_id, NOEXP_PROVIDER_ID);
        assert_eq!(explicit_noexp.upstream_model_id, "gpt-6.1-terra");

        let deepseek = resolve_model_target(&config, "deepseek/deepseek-reasoner");
        assert_eq!(deepseek.provider_id, BUILTIN_DEEPSEEK_PROVIDER_ID);
        assert_eq!(deepseek.upstream_model_id, "deepseek-reasoner");
        assert_eq!(deepseek.canonical_model_id(), "deepseek/deepseek-reasoner");

        let custom = resolve_model_target(&config, "custom/vendor/model");
        assert_eq!(custom.provider_id, "custom");
        assert_eq!(custom.upstream_model_id, "vendor/model");

        let unknown = resolve_model_target(&config, "openrouter/vendor/model");
        assert_eq!(unknown.provider_id, NOEXP_PROVIDER_ID);
        assert_eq!(unknown.upstream_model_id, "openrouter/vendor/model");
    }

    #[test]
    fn provider_debug_never_prints_the_raw_api_key() {
        let mut settings = provider("deepseek", DEFAULT_DEEPSEEK_BASE_URL);
        settings.api_key = "sk-must-not-appear".to_string();
        let rendered = format!("{settings:?}");
        assert!(!rendered.contains("sk-must-not-appear"));
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn serde_defaults_keep_old_configs_and_models_backward_compatible() {
        let mut config_value = serde_json::to_value(GlobalConfig::default()).unwrap();
        config_value.as_object_mut().unwrap().remove("providers");
        let config: GlobalConfig = serde_json::from_value(config_value).unwrap();
        assert!(config.providers.is_empty());

        let spec: crate::types::ModelSpec = serde_json::from_value(serde_json::json!({
            "id": "gpt-6.1-terra",
            "name": "GPT-6.1 Terra",
            "provider": "NOEXP",
            "contextWindow": 1_050_000
        }))
        .unwrap();
        assert_eq!(spec.provider_id, NOEXP_PROVIDER_ID);
        assert_eq!(spec.provider, "NOEXP");
    }

    proptest! {
        #[test]
        fn configured_provider_models_are_fully_qualified(
            id in valid_provider_id_strategy(),
            upstream in model_segment_strategy(),
        ) {
            let config = config_with(&id);
            let full = format!("{id}/{upstream}");
            let target = resolve_model_target(&config, &full);
            prop_assert_eq!(&target.provider_id, &id);
            prop_assert_eq!(&target.upstream_model_id, &upstream);
            prop_assert_eq!(target.canonical_model_id(), full.clone());
            let again = resolve_model_target(&config, &target.canonical_model_id());
            prop_assert_eq!(&again, &target);
        }

        #[test]
        fn bare_models_always_route_to_noexp(upstream in model_segment_strategy()) {
            let target = resolve_model_target(&GlobalConfig::default(), &upstream);
            prop_assert_eq!(&target.provider_id, NOEXP_PROVIDER_ID);
            prop_assert_eq!(&target.upstream_model_id, &upstream);
            prop_assert_eq!(target.canonical_model_id(), upstream);
        }

        #[test]
        fn explicit_noexp_prefix_is_stripped_and_idempotent(
            upstream in model_segment_strategy(),
        ) {
            let config = GlobalConfig::default();
            let target = resolve_model_target(&config, &format!("noexp/{upstream}"));
            prop_assert_eq!(&target.provider_id, NOEXP_PROVIDER_ID);
            prop_assert_eq!(&target.upstream_model_id, &upstream);
            let again = resolve_model_target(&config, &target.canonical_model_id());
            prop_assert_eq!(&again, &target);
        }

        #[test]
        fn generated_provider_ids_pass_validation(id in valid_provider_id_strategy()) {
            prop_assert!(validate_provider_id(&id).is_ok(), "{id}");
        }

        #[test]
        fn same_origin_with_different_paths_is_cfg_012(
            first in valid_provider_id_strategy(),
            second in valid_provider_id_strategy(),
            first_path in "[a-z]{0,8}",
            second_path in "[a-z]{0,8}",
        ) {
            prop_assume!(first != second);
            let providers = vec![
                provider(&first, &format!("https://api.example.com/{first_path}")),
                provider(&second, &format!("https://api.example.com/{second_path}")),
            ];
            let error = validate_provider_origins(&providers).unwrap_err();
            prop_assert_eq!(error.code(), CFG_DUPLICATE_PROVIDER_ORIGIN);
        }

        #[test]
        fn plain_http_provider_urls_are_always_rejected(
            host in "[a-z][a-z0-9-]{2,30}\\.[a-z]{2,10}",
            path in "[a-z]{0,12}",
        ) {
            let url = format!("http://{host}/{path}");
            prop_assert!(normalize_provider_base_url(&url).is_err(), "{url}");
        }

        #[test]
        fn noexp_gateway_origin_is_reserved_as_cfg_012(
            id in valid_provider_id_strategy(),
            path in "[a-z0-9/_-]{0,16}",
        ) {
            let url = if path.is_empty() {
                crate::types::GATEWAY_ORIGIN.to_string()
            } else {
                format!("{}/{}", crate::types::GATEWAY_ORIGIN, path.trim_start_matches('/'))
            };
            let error = validate_provider_origins(&[provider(&id, &url)]).unwrap_err();
            prop_assert_eq!(error.code(), CFG_DUPLICATE_PROVIDER_ORIGIN);
        }
    }
}
