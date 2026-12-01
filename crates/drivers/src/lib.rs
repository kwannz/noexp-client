pub mod cli_agents;
pub mod computer;
pub mod ego;
pub mod plugin_host;
pub mod ssh;
pub mod terminal;
pub mod workspace_git;

pub use cli_agents::{
    build_external_cli_command_args, map_permission_to_claude_args, map_permission_to_codex_args,
    probe_cli_agents, resolve_cli_binary_with_env, EXTERNAL_CLI_NAMES,
};
pub use computer::{
    candidate_agent_desktop_paths, compute_tree_diff, extract_opened_surfaces,
    resolve_agent_desktop_binary, AgentDesktopConfig, AgentDesktopDriver, CachedSnapshot,
    DEFAULT_COMPUTER_TIMEOUT_MS, ENV_AGENT_DESKTOP_BIN, MAX_TREE_DIFF_ENTRIES,
};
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
pub use terminal::{
    build_macos_sandbox_profile, is_large_terminal_output, probe_sandbox_availability,
    resolve_shell_invocation, spawn_sandboxed, strip_verbatim_prefix, ManagedTerminal,
    DEFAULT_MAX_CAPTURE_BYTES, DEFAULT_TERMINAL_TIMEOUT_SECS, ENV_SANDBOX_EXEC_BIN,
    LARGE_OUTPUT_THRESHOLD_BYTES, MAX_TERMINAL_TIMEOUT_SECS,
};
pub use workspace_git::{
    resolve_git_binary, sanitize_worktree_dir_name, validate_git_branch_name,
    validate_snapshot_ref, LocalWorkspaceHost,
};

#[cfg(any(test, feature = "test-mocks"))]
pub use ego::tests::mock::MockBrowserDriver;
#[cfg(any(test, feature = "test-mocks"))]
pub use ssh::tests::mock::MockSshExecutor;
