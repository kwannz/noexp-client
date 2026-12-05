//! 职责：管理 `CuaDriver` 运行时配置、`cua-driver` 可执行文件隔离解析、MCP 子进程会话状态与有界缓存辅助工具。
//! 边界与依赖：位于 `crates/drivers/src/computer`，仅对父模块暴露会话与缓存原语，经 `crate::jsonrpc` 承载 stdio JSON-RPC 2.0。
//! 核心不变量/约束：`NOEXP_TEST_MODE` 下阻断宿主机自动发现（`CMP-050`）；窗口与快照属主缓存均受硬容量上限约束；畸形协议帧统一报 `CMP-068`。

use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;

use tokio::sync::watch;

use crate::binary_lookup::{resolve_binary, user_tool_candidates, BinarySpec};
use crate::computer::protocol::malformed;
use crate::jsonrpc::{JsonRpcError, StdioJsonRpcSession};
use kernel::{AppError, AppResult, ErrorClass};

pub const DEFAULT_COMPUTER_TIMEOUT_MS: u64 = 15_000;
pub(crate) const MAX_CACHED_BASELINES: usize = 32;
pub(crate) const MAX_CACHED_WINDOWS: usize = 128;
pub(crate) const MAX_SNAPSHOT_OWNERS: usize = 256;

/// Runtime configuration for [`super::CuaDriver`].
#[derive(Debug, Clone)]
pub struct CuaDriverConfig {
    pub binary_path: Option<PathBuf>,
    pub session_id: Option<String>,
    pub timeout_ms: u64,
    pub disable_auto_discovery: bool,
}

impl CuaDriverConfig {
    /// Test-isolated configuration that never auto-discovers a host-installed `cua-driver`.
    pub fn test_isolated() -> Self {
        Self {
            disable_auto_discovery: true,
            ..Self::default()
        }
    }
}

impl Default for CuaDriverConfig {
    fn default() -> Self {
        Self {
            binary_path: None,
            session_id: None,
            timeout_ms: DEFAULT_COMPUTER_TIMEOUT_MS,
            disable_auto_discovery: false,
        }
    }
}

/// Resolves the `cua-driver` executable path while enforcing `NOEXP_TEST_MODE` isolation.
pub fn resolve_cua_driver_binary(config: &CuaDriverConfig) -> AppResult<PathBuf> {
    let user_dirs: Vec<PathBuf> = kernel::home_dir()
        .into_iter()
        .flat_map(|h| [h.join(".local/bin"), h.join(".cargo/bin")])
        .collect();
    let path_var = std::env::var_os("PATH");
    let candidates =
        user_tool_candidates("cua-driver", cfg!(windows), &user_dirs, path_var.as_deref());
    #[cfg(target_os = "macos")]
    let candidates = {
        let mut candidates = candidates;
        candidates.push(PathBuf::from(
            "/Applications/CuaDriver.app/Contents/MacOS/cua-driver",
        ));
        candidates
    };
    resolve_binary(&BinarySpec {
        tool: "cua-driver",
        explicit: config.binary_path.as_deref(),
        env_var: kernel::env::CUA_DRIVER_BIN.name,
        discovery_disabled: config.disable_auto_discovery,
        test_mode_block_code: Some("CMP-050"),
        invalid_code: "CMP-051",
        not_found_code: "CMP-052",
        not_found_hint: "install via https://cua.ai/driver/install.sh or set NOEXP_CUA_DRIVER_BIN",
        candidates,
    })
}

pub(crate) struct CuaMcpSession {
    pub(crate) rpc: StdioJsonRpcSession,
    pub(crate) binary_path: PathBuf,
    pub(crate) server_version: Option<String>,
}

pub(crate) struct ActiveCancelGuard<'a> {
    pub(crate) map: &'a StdMutex<HashMap<u64, watch::Sender<bool>>>,
    pub(crate) call_id: u64,
}

impl Drop for ActiveCancelGuard<'_> {
    fn drop(&mut self) {
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.call_id);
    }
}

pub(crate) struct PendingOpGuard<'a> {
    pub(crate) counter: &'a AtomicU64,
}

impl Drop for PendingOpGuard<'_> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn cancelled_error() -> AppError {
    AppError::Cancelled("Computer action cancelled".to_string())
}

pub(crate) fn insert_bounded<K: Eq + Hash + Clone, V>(
    map: &mut HashMap<K, V>,
    cap: usize,
    key: K,
    val: V,
) {
    if map.len() >= cap && !map.contains_key(&key) {
        if let Some(evict) = map.keys().next().cloned() {
            map.remove(&evict);
        }
    }
    map.insert(key, val);
}

pub(crate) async fn wait_epoch_changed(rx: &mut watch::Receiver<u64>, observed: u64) {
    while *rx.borrow_and_update() == observed {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
            return;
        }
    }
}

pub(crate) fn map_jsonrpc_error(err: JsonRpcError, op: &str) -> AppError {
    let transient =
        |code: &'static str, msg: String| AppError::coded(code, ErrorClass::Transient, msg);
    match err {
        JsonRpcError::Cancelled => cancelled_error(),
        JsonRpcError::TimedOut { after_ms } => transient(
            "CMP-057",
            format!("cua-driver '{op}' timed out after {after_ms}ms"),
        ),
        JsonRpcError::Spawn { detail } => {
            transient("CMP-053", format!("Failed to spawn cua-driver: {detail}"))
        }
        JsonRpcError::TransportClosed { stderr_tail } => {
            let t = stderr_tail.trim();
            let suffix = if t.is_empty() {
                String::new()
            } else {
                format!(": {t}")
            };
            transient(
                "CMP-060",
                format!("cua-driver mcp closed stdout during '{op}'{suffix}"),
            )
        }
        JsonRpcError::Framing { detail } => {
            malformed(format!("JSON-RPC framing error on '{op}': {detail}"))
        }
        JsonRpcError::RemoteError { code, message, .. } => transient(
            "CMP-061",
            format!("cua-driver JSON-RPC error ({code}) on '{op}': {message}"),
        ),
    }
}

pub(crate) fn repeated_crash_error(tool_name: &str) -> AppError {
    AppError::coded(
        "CMP-060",
        ErrorClass::Transient,
        format!("cua-driver mcp crashed repeatedly while calling '{tool_name}'"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mode_disables_auto_discovery_with_cmp_050() {
        let cfg = CuaDriverConfig::test_isolated();
        let err = resolve_cua_driver_binary(&cfg).expect_err("isolated config must fail closed");
        assert_eq!(err.code(), "CMP-050");
    }

    #[test]
    fn insert_bounded_enforces_window_and_snapshot_owner_caps() {
        let mut windows = HashMap::new();
        for i in 0..(MAX_CACHED_WINDOWS + 40) {
            insert_bounded(
                &mut windows,
                MAX_CACHED_WINDOWS,
                format!("w-{i}"),
                (100_u32, i as u64, "App".to_string()),
            );
            assert!(windows.len() <= MAX_CACHED_WINDOWS);
        }
        assert_eq!(windows.len(), MAX_CACHED_WINDOWS);

        let mut owners = HashMap::new();
        for i in 0..(MAX_SNAPSHOT_OWNERS + 40) {
            insert_bounded(
                &mut owners,
                MAX_SNAPSHOT_OWNERS,
                format!("s{i:08x}"),
                (100_u32, 1_u64, "App".to_string()),
            );
            assert!(owners.len() <= MAX_SNAPSHOT_OWNERS);
        }
        assert_eq!(owners.len(), MAX_SNAPSHOT_OWNERS);
    }
}
