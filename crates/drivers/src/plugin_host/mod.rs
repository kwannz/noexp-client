pub mod hash;
pub mod host;
#[cfg(test)]
mod tests;

pub use hash::{
    compute_entry_hash, compute_manifest_hash, sanitize_plugin_tool_description, sha256_file,
    sha256_hex, stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck,
    MAX_PLUGIN_TOOL_DESCRIPTION_CHARS,
};
pub use host::{build_plugin_env, McpStdioPluginHost, DEFAULT_PLUGIN_RPC_TIMEOUT_MS};
