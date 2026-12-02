pub mod binary;
pub mod client;
pub mod config;
pub mod forward;
pub mod host_key;
mod remote_job;
#[cfg(test)]
mod tests;

pub use binary::{resolve_ssh_binary, resolve_ssh_binary_with_env, standard_ssh_fallback_paths};
pub use client::{
    control_socket_path_for, default_ssh_socket_dir, platform_supports_control_master,
    SystemSshExecutor, DEFAULT_SSH_SOCKET_DIR, DEFAULT_SSH_TIMEOUT_SECS,
    SERVER_ALIVE_COUNT_MAX, SERVER_ALIVE_INTERVAL_SECS, SSH_CANCELLED_REMOTE_WARNING,
};
pub use config::{default_ssh_config_path, parse_ssh_config_file, validate_ssh_alias};
pub use forward::{format_local_forward_spec, pick_local_forward_port};
pub use host_key::{
    append_trusted_host_key, is_changed_host_key_error, is_unknown_host_key_error, known_host_fingerprint,
    replace_trusted_host_key, scan_host_key,
    scan_host_key_with_binaries, ScannedHostKey,
};
pub use kernel::SshDriver;
