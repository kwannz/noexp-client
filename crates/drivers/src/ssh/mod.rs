pub mod client;
pub mod config;
pub mod host_key;
#[cfg(any(test, feature = "test-mocks"))]
pub mod tests;

pub use client::{
    control_socket_path_for, platform_supports_control_master, SystemSshExecutor,
    DEFAULT_SSH_SOCKET_DIR, DEFAULT_SSH_TIMEOUT_SECS, SSH_CANCELLED_REMOTE_WARNING,
};
pub use config::{default_ssh_config_path, parse_ssh_config_file, validate_ssh_alias};
pub use host_key::{
    append_trusted_host_key, default_known_hosts_path, is_unknown_host_key_error, scan_host_key,
    scan_host_key_with_binaries, ScannedHostKey,
};
pub use kernel::SshDriver;
