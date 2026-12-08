//! 职责：暴露 `crates/app/src/pi` 模块入口，聚合 `PiRuntime`、凭据桥接、管辖目录配置、增量投影与 stdio JSONL 桥接处理器。
//! 边界与依赖：属于 `crates/app` 内部顶层运行时层，串联 `drivers::pi`、`net::pi_gateway_proxy`、`store` 与 `core` 守卫。
//! 核心不变量/约束：外部调用方仅通过 `PiRuntime` 与只读探针访问 `pi` 能力，不暴露内部子进程句柄或单回合 Bearer 令牌。

pub(crate) mod bridge;
mod bridge_context;
mod bridge_tools;
pub(crate) mod compaction;
pub(crate) mod config;
pub mod credentials;
mod delegate;
#[cfg(test)]
#[path = "tests/delegate.rs"]
mod delegate_tests;
pub(crate) mod fanout;
mod group;
mod history;
#[cfg(test)]
#[path = "tests/image_projection_props.rs"]
mod image_projection_props_tests;
mod image_turn;
pub(crate) mod mcp;
pub(crate) mod profile_models;
mod projector;
mod queue;
mod runner;
pub mod runtime;
pub(crate) mod sequencer;
pub(crate) mod session_ops;
pub(crate) mod side_chat;
pub(crate) mod skills_discovery;
pub mod system_skills;
#[cfg(test)]
mod tests;
mod turn_exec;
mod turn_sub;

pub use bridge::{should_materialize_turn_checkpoint, LazyTurnCheckpoint};
pub(crate) use config::{verify_pi_sidecar_ready, PiRuntimePaths};
pub use credentials::AppCredentialProvider;
pub(crate) use projector::{
    cleanup_deleted_conversation_sessions, migrate_legacy_conversations_on_startup,
    nearest_entry_message_id,
};
pub(crate) use runner::fallback_provider_model;
pub use runner::proxy_binding;
pub use runtime::PiRuntime;
