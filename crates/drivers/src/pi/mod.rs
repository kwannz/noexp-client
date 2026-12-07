//! 职责：聚合导出 `drivers::pi` 安全侧车驱动模块（清单校验、沙箱派生、严格 LF 分帧、RPC 传输、会话文件锁与温进程池）。
//! 边界与依赖：位于 `crates/drivers/src/pi`，仅向上层（`crates/app`）暴露受控的 `pi` 侧车接口，内部子进程统一由 `sandbox::spawn_confined` 派生。
//! 核心不变量/约束：零环回工具端口、零环境凭据注入、二进制 SHA-256 强制校验与 `<= 4` 温进程池上限。

pub mod error;
pub mod frame;
pub mod lock;
pub mod manifest;
pub mod policy;
pub mod pool;
pub mod rpc_ops;
pub mod sandbox;
pub mod transport;

pub use error::PiError;
pub use frame::{encode_jsonl_record, FrameError, LineFramer, MAX_PI_RECORD_BYTES};
pub use lock::SessionFileLock;
pub use manifest::{
    current_pi_platform_key, embedded_pi_manifest, resolve_and_verify_pi_binary,
    PiBinaryVerification, VerifiedPiBinary,
};
pub use pool::{
    PiPoolConfig, PiPoolLease, PiPoolTelemetry, PiProcessPool, DEFAULT_IDLE_RSS_SOFT_CAP_BYTES,
    MAX_PI_POOL_PROCESSES,
};
pub use sandbox::{
    build_pi_cli_args, build_pi_env, build_pi_linux_bwrap_args, build_pi_macos_sandbox_profile,
    collect_pi_denied_read_dirs, is_allowed_pi_read_only_path, is_forbidden_pi_env_key,
    is_under_denied_prefix, pi_linux_uds_relay_env, probe_pi_sandbox_availability, spawn_confined,
    ConfinedPiSpawn, PiLaunchSpec, PiSandboxPolicy, PiSessionTarget, PiTempDirGuard,
};
pub use transport::{
    normalize_pi_session_event, PiBridgeFuture, PiBridgeHandler, PiBridgeRequest,
    PiExtensionUiResponse, PiProcess, PiRpcEvent, PiRpcResponse, MAX_STDERR_TAIL_BYTES,
};
