pub mod ego;
pub mod plugin_host;
pub mod ssh;

pub use ego::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot, EgoLiteConfig,
    EgoLiteDriver, DEFAULT_MAX_SNAPSHOT_CHARS, DEFAULT_SCRIPT_TIMEOUT_MS,
};
pub use plugin_host::{
    build_plugin_env, compute_entry_hash, compute_manifest_hash, sanitize_plugin_tool_description,
    sha256_file, sha256_hex, stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck,
    McpStdioPluginHost, DEFAULT_PLUGIN_RPC_TIMEOUT_MS, MAX_PLUGIN_TOOL_DESCRIPTION_CHARS,
};
pub use ssh::{resolve_ssh_binary, SystemSshExecutor, DEFAULT_SSH_TIMEOUT_SECS};

#[cfg(any(test, feature = "test-mocks"))]
pub use ego::tests::mock::MockBrowserDriver;
#[cfg(any(test, feature = "test-mocks"))]
pub use ssh::tests::mock::MockSshExecutor;
