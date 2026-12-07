//! 职责：统一出站 HTTP 客户端与 `/v1/responses` WebSocket 的代理选择、凭据透传及本机/局域网直连旁路（`NET-PROXY-02`/`NET-PROXY-03`）。
//! 边界与依赖：归属 `crates/net` 内部模块（`pub(crate)`），仅依赖 `reqwest`、`base64` 与标准库，不绕过 `outbound::PinnedResolver` SSRF 防护。
//! 核心不变量/约束：环回、RFC1918 私网、链路本地、`localhost`/`*.localhost` 与 `*.local` 恒直连；`NO_PROXY` 规则与代理 Basic 凭据在 HTTP 与 WS 间严格一致。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use reqwest::Url;

/// One proxy target matched for an outbound destination, carrying its `CONNECT` authority and
/// optional `Proxy-Authorization: Basic …` header value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchedProxy {
    url: Url,
    basic_auth: Option<String>,
}

impl MatchedProxy {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let candidate = if trimmed.contains("://") {
            trimmed.to_owned()
        } else {
            format!("http://{trimmed}")
        };
        let url = Url::parse(&candidate).ok()?;
        let host = url.host_str()?;
        if host.is_empty() {
            return None;
        }
        let basic_auth = if !url.username().is_empty() || url.password().is_some() {
            let user = percent_decode(url.username());
            let pass = url
                .password()
                .map(percent_decode)
                .unwrap_or_else(String::new);
            let encoded = BASE64.encode(format!("{user}:{pass}").as_bytes());
            Some(format!("Basic {encoded}"))
        } else {
            None
        };
        Some(Self { url, basic_auth })
    }

    pub(crate) fn scheme(&self) -> &str {
        self.url.scheme()
    }

    pub(crate) fn connect_authority(&self) -> Option<String> {
        let host = self.url.host_str()?;
        let port = self.url.port_or_known_default()?;
        if host.starts_with('[') {
            Some(format!("{host}:{port}"))
        } else if host.contains(':') {
            Some(format!("[{host}]:{port}"))
        } else {
            Some(format!("{host}:{port}"))
        }
    }

    pub(crate) fn basic_auth(&self) -> Option<&str> {
        self.basic_auth.as_deref()
    }

    pub(crate) fn into_reqwest_url(self) -> Url {
        self.url
    }
}

#[derive(Debug, Clone)]
enum NoProxyRule {
    All,
    Ip { net: IpNetwork, port: Option<u16> },
    Domain { suffix: String, port: Option<u16> },
}

#[derive(Debug, Clone, Copy)]
enum IpNetwork {
    V4 { addr: u32, mask: u32 },
    V6 { addr: u128, mask: u128 },
}

impl IpNetwork {
    fn parse(raw: &str) -> Option<Self> {
        let (ip_part, prefix_opt) = match raw.split_once('/') {
            Some((ip_s, prefix_s)) => (ip_s, Some(prefix_s.parse::<u8>().ok()?)),
            None => (raw, None),
        };
        let unbracketed = ip_part.trim_start_matches('[').trim_end_matches(']');
        match unbracketed.parse::<IpAddr>().ok()? {
            IpAddr::V4(v4) => {
                let prefix = prefix_opt.unwrap_or(32);
                if prefix > 32 {
                    return None;
                }
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                };
                Some(Self::V4 {
                    addr: u32::from(v4) & mask,
                    mask,
                })
            }
            IpAddr::V6(v6) => {
                let prefix = prefix_opt.unwrap_or(128);
                if prefix > 128 {
                    return None;
                }
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix)
                };
                Some(Self::V6 {
                    addr: u128::from(v6) & mask,
                    mask,
                })
            }
        }
    }

    fn contains(self, ip: IpAddr) -> bool {
        match (self, ip) {
            (Self::V4 { addr, mask }, IpAddr::V4(v4)) => (u32::from(v4) & mask) == addr,
            (Self::V4 { addr, mask }, IpAddr::V6(v6)) => v6
                .to_ipv4_mapped()
                .is_some_and(|v4| (u32::from(v4) & mask) == addr),
            (Self::V6 { addr, mask }, IpAddr::V6(v6)) => (u128::from(v6) & mask) == addr,
            (Self::V6 { .. }, IpAddr::V4(_)) => false,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct NoProxyRules(Vec<NoProxyRule>);

impl NoProxyRules {
    fn parse(raw: &str) -> Self {
        let mut rules = Vec::new();
        for token in raw.split(',') {
            let item = token.trim();
            if item.is_empty() {
                continue;
            }
            if item == "*" {
                rules.push(NoProxyRule::All);
                continue;
            }
            let (host_part, port) = split_no_proxy_host_port(item);
            if let Some(net) = IpNetwork::parse(host_part) {
                rules.push(NoProxyRule::Ip { net, port });
                continue;
            }
            let suffix = host_part
                .trim_start_matches('.')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if !suffix.is_empty() {
                rules.push(NoProxyRule::Domain { suffix, port });
            }
        }
        Self(rules)
    }

    fn matches(&self, host: &str, port: Option<u16>) -> bool {
        let clean_host = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let parsed_ip = clean_host.parse::<IpAddr>().ok();
        for rule in &self.0 {
            match rule {
                NoProxyRule::All => return true,
                NoProxyRule::Ip {
                    net,
                    port: rule_port,
                } => {
                    if rule_port.is_some() && *rule_port != port {
                        continue;
                    }
                    if let Some(ip) = parsed_ip {
                        if net.contains(ip) {
                            return true;
                        }
                    }
                }
                NoProxyRule::Domain {
                    suffix,
                    port: rule_port,
                } => {
                    if rule_port.is_some() && *rule_port != port {
                        continue;
                    }
                    if parsed_ip.is_none()
                        && (clean_host == *suffix
                            || (clean_host.len() > suffix.len()
                                && clean_host.ends_with(suffix.as_str())
                                && clean_host.as_bytes()[clean_host.len() - suffix.len() - 1]
                                    == b'.'))
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

fn split_no_proxy_host_port(item: &str) -> (&str, Option<u16>) {
    if let Some(rest) = item.strip_prefix('[') {
        if let Some((v6, tail)) = rest.split_once(']') {
            if let Some(port_s) = tail.strip_prefix(':') {
                if let Ok(port) = port_s.parse::<u16>() {
                    return (v6, Some(port));
                }
            }
            return (item, None);
        }
    }
    if item.matches(':').count() == 1 && !item.contains('/') {
        if let Some((h, port_s)) = item.rsplit_once(':') {
            if let Ok(port) = port_s.parse::<u16>() {
                return (h, Some(port));
            }
        }
    }
    (item, None)
}

/// Snapshot of proxy settings read from standard environment variables, shared by `reqwest` HTTP
/// clients and the Responses WebSocket connector (`NET-PROXY-02`, `NET-PROXY-03`).
#[derive(Debug, Clone)]
pub(crate) struct SystemProxy {
    http: Option<MatchedProxy>,
    https: Option<MatchedProxy>,
    no_proxy: NoProxyRules,
}

impl SystemProxy {
    pub(crate) fn read() -> Self {
        let http = first_non_empty_env(&["HTTP_PROXY", "http_proxy"]);
        let https = first_non_empty_env(&["HTTPS_PROXY", "https_proxy"]);
        let all = first_non_empty_env(&["ALL_PROXY", "all_proxy"]);
        let no_proxy = first_non_empty_env(&["NO_PROXY", "no_proxy"]);
        Self::from_values(
            http.as_deref(),
            https.as_deref(),
            all.as_deref(),
            no_proxy.as_deref(),
        )
    }

    pub(crate) fn from_values(
        http: Option<&str>,
        https: Option<&str>,
        all: Option<&str>,
        no_proxy: Option<&str>,
    ) -> Self {
        let fallback = all.and_then(MatchedProxy::parse);
        let http_proxy = http
            .and_then(MatchedProxy::parse)
            .or_else(|| fallback.clone());
        let https_proxy = https.and_then(MatchedProxy::parse).or(fallback);
        let rules = match no_proxy {
            Some(raw) => NoProxyRules::parse(raw),
            None => NoProxyRules::default(),
        };
        Self {
            http: http_proxy,
            https: https_proxy,
            no_proxy: rules,
        }
    }

    /// Returns the proxy for `url`, or `None` when `url` should connect directly.
    /// Loopback, RFC1918 private networks, link-local ranges, `localhost`/`*.localhost` and
    /// `*.local` always bypass the proxy (`NET-PROXY-03`).
    pub(crate) fn intercept(&self, url: &Url) -> Option<MatchedProxy> {
        let host = url.host_str()?;
        if is_local_destination(host) {
            return None;
        }
        let port = match url.scheme() {
            "ws" => url.port().or(Some(80)),
            "wss" => url.port().or(Some(443)),
            _ => url.port_or_known_default(),
        };
        if self.no_proxy.matches(host, port) {
            return None;
        }
        match url.scheme() {
            "http" | "ws" => self.http.clone(),
            "https" | "wss" => self.https.clone(),
            _ => None,
        }
    }
}

fn first_non_empty_env(names: &[&str]) -> Option<String> {
    for &name in names {
        if let Ok(val) = std::env::var(name) {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
    }
    None
}

/// Loopback, RFC1918 private, link-local addresses, `localhost`/`*.localhost` and `*.local`.
pub(crate) fn is_local_destination(host: &str) -> bool {
    let clean = host.trim_start_matches('[').trim_end_matches(']');
    match clean.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => is_local_ipv4(v4),
        Ok(IpAddr::V6(v6)) => is_local_ipv6(v6),
        Err(_) => {
            let name = clean.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
        }
    }
}

fn is_local_ipv4(v4: Ipv4Addr) -> bool {
    v4.is_loopback() || v4.is_private() || v4.is_link_local()
}

fn is_local_ipv6(v6: Ipv6Addr) -> bool {
    let first = v6.segments()[0];
    v6.is_loopback()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || v6.to_ipv4_mapped().is_some_and(is_local_ipv4)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Builds a `reqwest::Proxy` backed by [`SystemProxy::read`], replacing reqwest's built-in env
/// matcher so HTTP clients and the Responses WebSocket share one proxy decision.
///
/// Reads proxy environment variables dynamically on every request so mid-session macOS system
/// proxy toggles take effect without recreating the `reqwest::Client`.
pub(crate) fn for_reqwest() -> reqwest::Proxy {
    reqwest::Proxy::custom(move |url| {
        SystemProxy::read()
            .intercept(url)
            .map(MatchedProxy::into_reqwest_url)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_private_destinations_bypass_proxy_while_public_ones_do_not() {
        for host in [
            "127.0.0.1",
            "127.255.0.9",
            "10.1.2.3",
            "172.16.0.9",
            "172.31.255.254",
            "192.168.1.20",
            "169.254.3.4",
            "[::1]",
            "[fd12::1]",
            "[fe80::1]",
            "[::ffff:192.168.1.2]",
            "localhost",
            "qdrant.localhost",
            "NAS.local",
            "nas.local.",
        ] {
            assert!(is_local_destination(host), "{host} must be local");
        }
        for host in [
            "ai.noexp.net",
            "8.8.8.8",
            "198.51.100.1",
            "172.32.0.1",
            "198.18.0.115",
            "[2001:db8::1]",
            "local.example.com",
        ] {
            assert!(!is_local_destination(host), "{host} must not be local");
        }
    }

    #[test]
    fn no_proxy_rules_and_credentials_match_http_and_ws_consistently() {
        let proxy = SystemProxy::from_values(
            Some("http://noexp:tunnel%20pass@127.0.0.1:8080"),
            Some("http://noexp:tunnel%20pass@127.0.0.1:8443"),
            None,
            Some(".internal.example, 203.0.113.0/24, api.bypass.test:9443"),
        );

        let local_ws = Url::parse("ws://127.0.0.1:9000/v1/responses").expect("url");
        assert!(proxy.intercept(&local_ws).is_none());

        let lan_http = Url::parse("http://192.168.10.5:6333/collections").expect("url");
        assert!(proxy.intercept(&lan_http).is_none());

        let mdns_http = Url::parse("http://mac-mini.local:6333/collections").expect("url");
        assert!(proxy.intercept(&mdns_http).is_none());

        let suffix_bypass = Url::parse("https://svc.internal.example/v1/models").expect("url");
        assert!(proxy.intercept(&suffix_bypass).is_none());

        let cidr_bypass = Url::parse("http://203.0.113.42:8080/v1/models").expect("url");
        assert!(proxy.intercept(&cidr_bypass).is_none());

        let port_bypass = Url::parse("https://api.bypass.test:9443/v1").expect("url");
        assert!(proxy.intercept(&port_bypass).is_none());
        let other_port = Url::parse("https://api.bypass.test:443/v1").expect("url");
        assert!(proxy.intercept(&other_port).is_some());

        let pub_wss = Url::parse("wss://ai.noexp.net/v1/responses").expect("url");
        let matched = proxy.intercept(&pub_wss).expect("matched https proxy");
        assert_eq!(matched.scheme(), "http");
        assert_eq!(
            matched.connect_authority().as_deref(),
            Some("127.0.0.1:8443")
        );
        assert_eq!(matched.basic_auth(), Some("Basic bm9leHA6dHVubmVsIHBhc3M="));
    }

    struct EnvVarGuard {
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl EnvVarGuard {
        fn capture(keys: &[&'static str]) -> Self {
            let saved = keys
                .iter()
                .map(|&key| (key, std::env::var(key).ok()))
                .collect();
            Self { saved }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            for (key, value) in &self.saved {
                match value {
                    Some(val) => std::env::set_var(key, val),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    #[test]
    fn dynamic_system_proxy_read_tracks_env_updates_and_removals() {
        let _guard = EnvVarGuard::capture(&[
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
        ]);
        for key in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
        ] {
            std::env::remove_var(key);
        }

        let target = Url::parse("https://ai.noexp.net/v1/models").expect("url");
        let resolve = |url: &Url| {
            SystemProxy::read()
                .intercept(url)
                .map(MatchedProxy::into_reqwest_url)
        };

        assert_eq!(resolve(&target), None);

        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:7890");
        assert_eq!(
            resolve(&target).as_ref().map(Url::as_str),
            Some("http://127.0.0.1:7890/")
        );

        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:1082");
        assert_eq!(
            resolve(&target).as_ref().map(Url::as_str),
            Some("http://127.0.0.1:1082/")
        );

        std::env::remove_var("HTTPS_PROXY");
        assert_eq!(resolve(&target), None);

        crate::ensure_rustls_provider();
        let _client = reqwest::Client::builder()
            .proxy(for_reqwest())
            .build()
            .expect("client with dynamic proxy");
    }
}
