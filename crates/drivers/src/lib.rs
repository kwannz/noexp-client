//! 职责：`crates/drivers` 外部能力驱动层根模块，汇聚受控的 `pi` 侧车池、浏览器、桌面控制、SSH、本地终端与 Git 工作区驱动。
//! 边界与依赖：仅单向依赖 `crates/kernel`，是全工作区唯一允许派生操作系统子进程的 crate（统一经 `src/process.rs`）。
//! 核心不变量/约束：终端与 `pi` 子进程分别严格收敛于各自唯一沙箱入口（`terminal::sandbox::spawn_sandboxed` 与 `pi::sandbox::spawn_confined`）。

mod binary_lookup;
pub mod computer;
mod device_name;
pub mod ego;
mod jsonl_frame;
pub mod jsonrpc;
pub mod narration;
mod open;
pub mod pi;
mod process;
pub mod ssh;
mod system_proxy;
pub mod terminal;
pub mod transcription;
pub mod video_export;
pub mod workspace_git;

pub use computer::{
    compute_tree_diff, extract_opened_surfaces, resolve_cua_driver_binary, CachedSnapshot,
    CuaDriver, CuaDriverConfig, DEFAULT_COMPUTER_TIMEOUT_MS, MAX_TREE_DIFF_ENTRIES,
};
pub use device_name::suggested_device_name;
pub use ego::{
    clean_and_truncate_snapshot, summarize_snapshot, EgoLiteConfig, EgoLiteDriver,
    DEFAULT_MAX_SNAPSHOT_CHARS, DEFAULT_SCRIPT_TIMEOUT_MS,
};
pub use open::open_https_url;
pub use pi::{
    PiBinaryVerification, PiBridgeFuture, PiBridgeHandler, PiBridgeRequest, PiError,
    PiExtensionUiResponse, PiLaunchSpec, PiPoolConfig, PiPoolLease, PiPoolTelemetry, PiProcess,
    PiProcessPool, PiRpcEvent, PiRpcResponse, PiSandboxPolicy, PiSessionTarget, SessionFileLock,
    VerifiedPiBinary, MAX_PI_POOL_PROCESSES,
};
pub use ssh::{resolve_ssh_binary, SystemSshExecutor, DEFAULT_SSH_TIMEOUT_SECS};
pub use system_proxy::{hydrate_system_proxy, refresh_system_proxy};
pub use terminal::{
    build_macos_sandbox_profile, probe_sandbox_availability, resolve_shell_invocation,
    spawn_sandboxed, strip_verbatim_prefix, ManagedTerminal, DEFAULT_MAX_CAPTURE_BYTES,
    DEFAULT_TERMINAL_TIMEOUT_SECS, MAX_TERMINAL_TIMEOUT_SECS,
};
pub use workspace_git::{
    cleanup_orphaned_worktrees_sync, resolve_git_binary, sanitize_worktree_dir_name,
    validate_git_branch_name, validate_snapshot_ref, LocalWorkspaceHost, OrphanCleanupFailure,
    OrphanWorktreeCleanup,
};
