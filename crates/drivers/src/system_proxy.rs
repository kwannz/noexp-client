//! 职责：在 macOS 桌面端启动早期从系统代理设置（`scutil --proxy`）向当前进程注入标准代理环境变量。
//! 边界与依赖：归属 `crates/drivers`，仅通过 `crate::process::run_blocking` 执行 `/usr/sbin/scutil`，供 `desktop` 壳层经 `app` 调用。
//! 核心不变量/约束：测试模式（`NOEXP_TEST_MODE`）及用户已显式配置任一代理变量时跳过；过滤 `ExceptionsList` 中的 `198.18.0.0/15` 避免 Fake-IP 旁路冲突。

#[cfg(target_os = "macos")]
use std::time::Duration;

#[cfg(target_os = "macos")]
use crate::process::{self, ProcessSpec};

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedSystemProxy {
    http_proxy: Option<String>,
    https_proxy: Option<String>,
    all_proxy: Option<String>,
    no_proxy: Vec<String>,
}

/// Hydrates process-level `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY` from macOS
/// system proxy settings when running outside `TEST_MODE` and no proxy env var is already set.
///
/// Must be called once at desktop startup before `AppContext` / `HttpModelClient` is created.
pub fn hydrate_system_proxy() {
    #[cfg(target_os = "macos")]
    hydrate_macos_system_proxy();
}

#[cfg(target_os = "macos")]
fn hydrate_macos_system_proxy() {
    match kernel::env::TEST_MODE.get() {
        Ok(true) => return,
        Ok(false) => {}
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to read TEST_MODE; skipping macOS system proxy hydration"
            );
            return;
        }
    }

    if has_any_non_empty_env(&[
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]) {
        return;
    }

    let spec = ProcessSpec::new("/usr/sbin/scutil").arg("--proxy");
    let raw_output = match process::run_blocking(spec, Some(Duration::from_secs(2))) {
        Ok(output) => output,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to query macOS system proxy via scutil --proxy"
            );
            return;
        }
    };
    let output = match raw_output.into_output() {
        Ok(output) => output,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "macOS scutil --proxy output exceeded capture limit"
            );
            return;
        }
    };
    if !output.status.success() {
        tracing::warn!(
            status = %output.status,
            "macOS scutil --proxy exited unsuccessfully"
        );
        return;
    }
    let text = match String::from_utf8(output.stdout) {
        Ok(text) => text,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "macOS scutil --proxy output was not valid UTF-8"
            );
            return;
        }
    };

    let parsed = parse_scutil_proxy(&text);
    let mut hydrated = false;
    if let Some(ref http) = parsed.http_proxy {
        std::env::set_var("HTTP_PROXY", http);
        hydrated = true;
    }
    if let Some(ref https) = parsed.https_proxy {
        std::env::set_var("HTTPS_PROXY", https);
        hydrated = true;
    }
    if let Some(ref all) = parsed.all_proxy {
        std::env::set_var("ALL_PROXY", all);
        hydrated = true;
    }
    if hydrated && !parsed.no_proxy.is_empty() && !has_any_non_empty_env(&["NO_PROXY", "no_proxy"])
    {
        std::env::set_var("NO_PROXY", parsed.no_proxy.join(","));
    }
    if hydrated {
        tracing::info!(
            has_http = parsed.http_proxy.is_some(),
            has_https = parsed.https_proxy.is_some(),
            has_all = parsed.all_proxy.is_some(),
            no_proxy_entries = parsed.no_proxy.len(),
            "Hydrated process proxy environment from macOS system proxy settings"
        );
    }
}

#[cfg(target_os = "macos")]
fn has_any_non_empty_env(names: &[&str]) -> bool {
    names.iter().any(|name| match std::env::var(name) {
        Ok(val) => !val.trim().is_empty(),
        Err(_) => false,
    })
}

#[cfg(any(target_os = "macos", test))]
fn format_proxy_url(scheme: &str, host: &str, port: u16) -> Option<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() || port == 0 {
        return None;
    }
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        Some(format!("{scheme}://[{trimmed}]:{port}"))
    } else {
        Some(format!("{scheme}://{trimmed}:{port}"))
    }
}

#[cfg(any(target_os = "macos", test))]
fn parse_scutil_proxy(output: &str) -> ParsedSystemProxy {
    let mut http_enable = false;
    let mut http_host: Option<String> = None;
    let mut http_port: Option<u16> = None;

    let mut https_enable = false;
    let mut https_host: Option<String> = None;
    let mut https_port: Option<u16> = None;

    let mut socks_enable = false;
    let mut socks_host: Option<String> = None;
    let mut socks_port: Option<u16> = None;

    let mut exceptions = Vec::new();
    let mut in_exceptions = false;

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if in_exceptions {
            if line == "}" {
                in_exceptions = false;
                continue;
            }
            if let Some((_, val)) = line.split_once(':') {
                let entry = val.trim();
                if entry.is_empty() || entry.eq_ignore_ascii_case("198.18.0.0/15") {
                    continue;
                }
                let normalized = entry
                    .strip_prefix("*.")
                    .map(|suffix| format!(".{suffix}"))
                    .unwrap_or_else(|| entry.to_owned());
                if !exceptions.contains(&normalized) {
                    exceptions.push(normalized);
                }
            }
            continue;
        }

        let Some((raw_key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        let val = raw_val.trim();

        match key {
            "ExceptionsList" if val.contains('{') => {
                in_exceptions = true;
            }
            "HTTPEnable" => http_enable = val == "1",
            "HTTPProxy" => http_host = Some(val.to_owned()),
            "HTTPPort" => http_port = val.parse::<u16>().ok(),
            "HTTPSEnable" => https_enable = val == "1",
            "HTTPSProxy" => https_host = Some(val.to_owned()),
            "HTTPSPort" => https_port = val.parse::<u16>().ok(),
            "SOCKSEnable" => socks_enable = val == "1",
            "SOCKSProxy" => socks_host = Some(val.to_owned()),
            "SOCKSPort" => socks_port = val.parse::<u16>().ok(),
            _ => {}
        }
    }

    let http_proxy = if http_enable {
        match (http_host.as_deref(), http_port) {
            (Some(host), Some(port)) => format_proxy_url("http", host, port),
            _ => None,
        }
    } else {
        None
    };

    let https_proxy = if https_enable {
        match (https_host.as_deref(), https_port) {
            (Some(host), Some(port)) => format_proxy_url("http", host, port),
            _ => None,
        }
    } else {
        None
    };

    let all_proxy = if socks_enable {
        match (socks_host.as_deref(), socks_port) {
            (Some(host), Some(port)) => format_proxy_url("socks5", host, port),
            _ => None,
        }
    } else {
        None
    };

    ParsedSystemProxy {
        http_proxy,
        https_proxy,
        all_proxy,
        no_proxy: exceptions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_https_and_filters_fake_ip_from_exceptions() {
        let sample = "<dictionary> {\r\n\
  ExceptionsList : <array> {\r\n\
    0 : *.local\r\n\
    1 : 192.168.0.0/16\r\n\
    2 : 127.0.0.0/8\r\n\
    3 : 198.18.0.0/15\r\n\
    4 : 10.0.0.0/8\r\n\
    5 : localhost\r\n\
  }\r\n\
  HTTPEnable : 1\r\n\
  HTTPPort : 1082\r\n\
  HTTPProxy : 127.0.0.1\r\n\
  HTTPSEnable : 1\r\n\
  HTTPSPort : 1082\r\n\
  HTTPSProxy : 127.0.0.1\r\n\
  SOCKSEnable : 0\r\n\
}\r\n";

        let parsed = parse_scutil_proxy(sample);
        assert_eq!(parsed.http_proxy.as_deref(), Some("http://127.0.0.1:1082"));
        assert_eq!(parsed.https_proxy.as_deref(), Some("http://127.0.0.1:1082"));
        assert_eq!(parsed.all_proxy, None);
        assert_eq!(
            parsed.no_proxy,
            vec![
                ".local",
                "192.168.0.0/16",
                "127.0.0.0/8",
                "10.0.0.0/8",
                "localhost",
            ]
        );
        assert!(!parsed.no_proxy.iter().any(|e| e.contains("198.18")));
    }

    #[test]
    fn parses_socks5_when_enabled() {
        let sample = "<dictionary> {\n\
  HTTPEnable : 0\n\
  HTTPSEnable : 0\n\
  SOCKSEnable : 1\n\
  SOCKSProxy : 127.0.0.1\n\
  SOCKSPort : 7891\n\
}\n";

        let parsed = parse_scutil_proxy(sample);
        assert_eq!(parsed.http_proxy, None);
        assert_eq!(parsed.https_proxy, None);
        assert_eq!(parsed.all_proxy.as_deref(), Some("socks5://127.0.0.1:7891"));
        assert!(parsed.no_proxy.is_empty());
    }

    #[test]
    fn returns_empty_when_all_proxies_disabled() {
        let sample = "<dictionary> {\n\
  HTTPEnable : 0\n\
  HTTPProxy : 127.0.0.1\n\
  HTTPPort : 7890\n\
  HTTPSEnable : 0\n\
  HTTPSProxy : 127.0.0.1\n\
  HTTPSPort : 7890\n\
  SOCKSEnable : 0\n\
  SOCKSProxy : 127.0.0.1\n\
  SOCKSPort : 7891\n\
}\n";

        let parsed = parse_scutil_proxy(sample);
        assert_eq!(parsed.http_proxy, None);
        assert_eq!(parsed.https_proxy, None);
        assert_eq!(parsed.all_proxy, None);
    }
}
