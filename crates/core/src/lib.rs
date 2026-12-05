//! 职责：`crates/core` 纯领域策略与能力门禁根模块（`guard`、`context`、`prompt`、`tools`、`orchestrate`）。
//! 边界与依赖：仅依赖 `crates/kernel`，严格遵循单向分层（Rule 3），零直接子进程派生（Rule 2）。
//! 核心不变量/约束：所有宿主专有工具（浏览器、SSH、桌面、记忆）与模式/沙箱/审批策略在此集中复用，执行循环由受控 `pi` 侧车承载。

mod cancellation;
pub mod context;
pub mod guard;
pub mod orchestrate;
pub mod prompt;
pub mod tools;

pub use cancellation::combine_cancel_receivers;
pub use context::{mmr_select, rrf_fuse, store_large_output, DEFAULT_RRF_K};
pub use guard::{
    assess_browser_actions, assess_ssh_command, format_action_log_safe, summarize_actions_for_log,
    AskGate, AskOutcome,
};
pub use prompt::{enhance_prompt_via_gateway, PromptEnhanceResult};
pub use tools::ssh_manager::{SshManager, DEFAULT_SSH_TIMEOUT_SECS};
pub use tools::ssh_trust::{request_trust_host_and_persist, HostKeyChallenge};
