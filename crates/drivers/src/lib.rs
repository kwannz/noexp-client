mod binary_lookup;
pub mod computer;
mod device_name;
pub mod ego;
pub mod narration;
mod open;
pub mod plugin_host;
mod process;
pub mod ssh;
pub mod terminal;
pub mod transcription;
pub mod video_export;
pub mod workspace_git;

pub use computer::{
    compute_tree_diff, extract_opened_surfaces, resolve_agent_desktop_binary, AgentDesktopConfig,
    AgentDesktopDriver, CachedSnapshot, DEFAULT_COMPUTER_TIMEOUT_MS, ENV_AGENT_DESKTOP_BIN,
    MAX_TREE_DIFF_ENTRIES,
};
pub use device_name::suggested_device_name;
pub use ego::{
    clean_and_truncate_snapshot, summarize_snapshot, EgoLiteConfig, EgoLiteDriver,
    DEFAULT_MAX_SNAPSHOT_CHARS, DEFAULT_SCRIPT_TIMEOUT_MS,
};
pub use open::open_https_url;
pub use plugin_host::{
    build_plugin_env, compute_entry_hash, compute_manifest_hash, sanitize_plugin_tool_description,
    sha256_file, sha256_hex, stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck,
    McpStdioPluginHost, DEFAULT_PLUGIN_RPC_TIMEOUT_MS, MAX_PLUGIN_TOOL_DESCRIPTION_CHARS,
};
pub use ssh::{resolve_ssh_binary, SystemSshExecutor, DEFAULT_SSH_TIMEOUT_SECS};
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
