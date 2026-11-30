pub mod client;
pub mod config;
#[cfg(any(test, feature = "test-mocks"))]
pub mod tests;

pub use client::{
    control_socket_path_for, platform_supports_control_master, SystemSshExecutor,
    DEFAULT_SSH_SOCKET_DIR, DEFAULT_SSH_TIMEOUT_SECS,
};
pub use config::{default_ssh_config_path, parse_ssh_config_file, validate_ssh_alias};
pub use kernel::SshDriver;
