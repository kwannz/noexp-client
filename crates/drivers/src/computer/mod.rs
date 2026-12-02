pub mod driver;
mod image;
mod protocol;
pub mod tree_diff;

pub use driver::{
    resolve_agent_desktop_binary, AgentDesktopConfig,
    AgentDesktopDriver, DEFAULT_COMPUTER_TIMEOUT_MS, ENV_AGENT_DESKTOP_BIN,
};
pub use tree_diff::{
    compute_tree_diff, extract_opened_surfaces, CachedSnapshot, MAX_TREE_DIFF_ENTRIES,
};
