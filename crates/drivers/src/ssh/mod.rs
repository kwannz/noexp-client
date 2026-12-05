//! 职责：组织真实 OpenSSH 驱动、主连接、转发与主机信任入口。
//! 边界与依赖：公开 kernel 端口实现，内部模块复用统一进程边界。
//! 核心不变量：连接状态与清理结果来自真实系统，凭据不写入应用日志。

pub mod binary;
mod cleanup;
pub mod client;
pub mod config;
pub mod forward;
pub mod host_key;
mod master;
mod remote_job;
#[cfg(test)]
mod tests;

pub use binary::{resolve_ssh_binary, resolve_ssh_binary_with_env, standard_ssh_fallback_paths};
pub use client::{
    control_socket_path_for, default_ssh_socket_dir, platform_supports_control_master,
    SystemSshExecutor, DEFAULT_SSH_SOCKET_DIR, DEFAULT_SSH_TIMEOUT_SECS, SERVER_ALIVE_COUNT_MAX,
    SERVER_ALIVE_INTERVAL_SECS, SSH_CANCELLED_REMOTE_WARNING,
};
pub use config::{default_ssh_config_path, parse_ssh_config_file, validate_ssh_alias};
pub use forward::{format_local_forward_spec, pick_local_forward_port};
pub use host_key::{
    append_trusted_host_key, is_changed_host_key_error, is_unknown_host_key_error,
    known_host_fingerprint, replace_trusted_host_key, scan_host_key, scan_host_key_with_binaries,
    ScannedHostKey,
};
pub use kernel::SshDriver;
