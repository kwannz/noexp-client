//! 职责：在 macOS 桌面端启动早期及运行期从系统代理设置（`scutil --proxy`）动态同步当前进程的标准代理环境变量。
//! 边界与依赖：归属 `crates/drivers`，仅通过 `crate::process::run_blocking` 执行 `/usr/sbin/scutil`，供 `desktop` 壳层与 `app` 调用。
//! 核心不变量/约束：测试模式（`NOEXP_TEST_MODE`）及用户启动前已显式配置任一代理变量时永不改写；仅移除由本模块注入且已关闭的代理变量；过滤 `ExceptionsList` 中的 `198.18.0.0/15` 避免 Fake-IP 旁路冲突。

#[cfg(any(target_os = "macos", test))]
use std::collections::HashSet;
#[cfg(target_os = "macos")]
use std::sync::{Mutex, OnceLock};
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use crate::process::{self, ProcessSpec};

#[cfg(target_os = "macos")]
const REFRESH_THROTTLE: Duration = Duration::from_secs(2);

#[cfg(target_os = "macos")]
const USER_PROXY_ENV_KEYS: &[&str] = &[
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Default)]
struct ProxyHydrationState {
    initialized: bool,
    #[cfg(target_os = "macos")]
    last_checked: Option<Instant>,
    user_supplied_proxy: bool,
    hydrated_keys: HashSet<&'static str>,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Default, PartialEq, Eq)]
struct EnvTransition {
    set: Vec<(&'static str, String)>,
    remove: Vec<&'static str>,
}

#[cfg(any(target_os = "macos", test))]
impl ProxyHydrationState {
    fn initialize(&mut self, has_user_proxy: bool) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.user_supplied_proxy = has_user_proxy;
    }

    fn compute_transition(
        &mut self,
        parsed: &ParsedSystemProxy,
        has_existing_no_proxy: bool,
    ) -> EnvTransition {
        if self.user_supplied_proxy {
            return EnvTransition::default();
        }

        let mut transition = EnvTransition::default();
        for (key, value) in [
            ("HTTP_PROXY", parsed.http_proxy.as_deref()),
            ("HTTPS_PROXY", parsed.https_proxy.as_deref()),
            ("ALL_PROXY", parsed.all_proxy.as_deref()),
        ] {
            match value {
                Some(val) => {
                    self.hydrated_keys.insert(key);
                    transition.set.push((key, val.to_owned()));
                }
                None => {
                    if self.hydrated_keys.remove(key) {
                        transition.remove.push(key);
                    }
                }
            }
        }

        let any_proxy_active = parsed.http_proxy.is_some()
            || parsed.https_proxy.is_some()
            || parsed.all_proxy.is_some();
        if any_proxy_active && !parsed.no_proxy.is_empty() {
            if self.hydrated_keys.contains("NO_PROXY") || !has_existing_no_proxy {
                self.hydrated_keys.insert("NO_PROXY");
                transition.set.push(("NO_PROXY", parsed.no_proxy.join(",")));
            }
        } else if self.hydrated_keys.remove("NO_PROXY") {
            transition.remove.push("NO_PROXY");
        }

        transition
    }
}

#[cfg(target_os = "macos")]
fn hydration_state() -> &'static Mutex<ProxyHydrationState> {
    static STATE: OnceLock<Mutex<ProxyHydrationState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ProxyHydrationState::default()))
}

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
    sync_macos_system_proxy(true);
}

/// Refreshes process-level proxy env vars from macOS `scutil --proxy` (throttled to at most once
/// every 2 seconds outside `TEST_MODE`). Preserves any user-supplied proxy env vars that were
/// already present before initial hydration, and removes previously hydrated env vars when the
/// corresponding macOS system proxy is turned off.
pub fn refresh_system_proxy() {
    #[cfg(target_os = "macos")]
    sync_macos_system_proxy(false);
}

#[cfg(target_os = "macos")]
fn sync_macos_system_proxy(force: bool) {
    match kernel::env::TEST_MODE.get() {
        Ok(true) => return,
        Ok(false) => {}
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to read TEST_MODE; skipping macOS system proxy synchronization"
            );
            return;
        }
    }

    let mut state = hydration_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.initialized {
        state.initialize(has_any_non_empty_env(USER_PROXY_ENV_KEYS));
    }
    if state.user_supplied_proxy {
        return;
    }

    let now = Instant::now();
    if !force
        && state
            .last_checked
            .is_some_and(|checked| now.saturating_duration_since(checked) < REFRESH_THROTTLE)
    {
        return;
    }
    state.last_checked = Some(now);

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
    let has_existing_no_proxy = has_any_non_empty_env(&["NO_PROXY", "no_proxy"]);
    let transition = state.compute_transition(&parsed, has_existing_no_proxy);

    let mut changed = false;
    for (key, value) in &transition.set {
        if std::env::var(key).ok().as_deref() != Some(value.as_str()) {
            std::env::set_var(key, value);
            changed = true;
        }
    }
    for key in &transition.remove {
        std::env::remove_var(key);
        changed = true;
    }

    if changed {
        tracing::info!(
            has_http = parsed.http_proxy.is_some(),
            has_https = parsed.https_proxy.is_some(),
            has_all = parsed.all_proxy.is_some(),
            removed_keys = transition.remove.len(),
            no_proxy_entries = parsed.no_proxy.len(),
            "Synchronized process proxy environment from macOS system proxy settings"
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

    #[test]
    fn state_transition_handles_turn_on_port_change_and_turn_off() {
        let mut state = ProxyHydrationState::default();
        state.initialize(false);

        // Turn on HTTP + HTTPS + NO_PROXY
        let on = ParsedSystemProxy {
            http_proxy: Some("http://127.0.0.1:7890".into()),
            https_proxy: Some("http://127.0.0.1:7890".into()),
            all_proxy: None,
            no_proxy: vec![".local".into(), "localhost".into()],
        };
        let t1 = state.compute_transition(&on, false);
        assert_eq!(
            t1.set,
            vec![
                ("HTTP_PROXY", "http://127.0.0.1:7890".to_string()),
                ("HTTPS_PROXY", "http://127.0.0.1:7890".to_string()),
                ("NO_PROXY", ".local,localhost".to_string()),
            ]
        );
        assert!(t1.remove.is_empty());

        // Port change + enable SOCKS5 while NO_PROXY is now present from our own hydration
        let changed = ParsedSystemProxy {
            http_proxy: Some("http://127.0.0.1:1082".into()),
            https_proxy: Some("http://127.0.0.1:1082".into()),
            all_proxy: Some("socks5://127.0.0.1:1083".into()),
            no_proxy: vec![".local".into(), "10.0.0.0/8".into()],
        };
        let t2 = state.compute_transition(&changed, true);
        assert_eq!(
            t2.set,
            vec![
                ("HTTP_PROXY", "http://127.0.0.1:1082".to_string()),
                ("HTTPS_PROXY", "http://127.0.0.1:1082".to_string()),
                ("ALL_PROXY", "socks5://127.0.0.1:1083".to_string()),
                ("NO_PROXY", ".local,10.0.0.0/8".to_string()),
            ]
        );
        assert!(t2.remove.is_empty());

        // Turn off all proxies (even if scutil still reports ExceptionsList)
        let off = ParsedSystemProxy {
            http_proxy: None,
            https_proxy: None,
            all_proxy: None,
            no_proxy: vec![".local".into()],
        };
        let t3 = state.compute_transition(&off, true);
        assert!(t3.set.is_empty());
        assert_eq!(
            t3.remove,
            vec!["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"]
        );

        // Second refresh while still off is a no-op
        let t4 = state.compute_transition(&off, false);
        assert_eq!(t4, EnvTransition::default());
    }

    #[test]
    fn state_transition_preserves_user_supplied_proxy_and_no_proxy() {
        let mut user_state = ProxyHydrationState::default();
        user_state.initialize(true);
        let parsed = ParsedSystemProxy {
            http_proxy: Some("http://127.0.0.1:7890".into()),
            https_proxy: Some("http://127.0.0.1:7890".into()),
            all_proxy: Some("socks5://127.0.0.1:7891".into()),
            no_proxy: vec![".local".into()],
        };
        assert_eq!(
            user_state.compute_transition(&parsed, false),
            EnvTransition::default()
        );
        assert_eq!(
            user_state.compute_transition(&ParsedSystemProxy::default(), true),
            EnvTransition::default()
        );

        // User had NO_PROXY set (without HTTP_PROXY): proxy keys are managed, NO_PROXY untouched.
        let mut no_proxy_user_state = ProxyHydrationState::default();
        no_proxy_user_state.initialize(false);
        let t_on = no_proxy_user_state.compute_transition(&parsed, true);
        assert_eq!(
            t_on.set,
            vec![
                ("HTTP_PROXY", "http://127.0.0.1:7890".to_string()),
                ("HTTPS_PROXY", "http://127.0.0.1:7890".to_string()),
                ("ALL_PROXY", "socks5://127.0.0.1:7891".to_string()),
            ]
        );
        assert!(t_on.remove.is_empty());

        let t_off = no_proxy_user_state.compute_transition(&ParsedSystemProxy::default(), true);
        assert!(t_off.set.is_empty());
        assert_eq!(t_off.remove, vec!["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"]);
    }
}
