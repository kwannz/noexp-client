//! 职责：`crates/app` 组装根对外模块入口，聚合双壳层共享的命令、运行时、调度与观测能力。
//! 边界与依赖：依赖 `kernel`、`core`、`store`、`net`、`drivers`，供 `desktop` 与 `server` 壳层调用。
//! 核心不变量/约束：所有命令统一经 `Command` 与 `AppContext::dispatch*` 分发，零双轨特化逻辑。

pub mod account;
pub mod background_tracker;
pub mod command_registry;
pub use command_registry::Command;
mod desktop_profile;
pub mod diagnose;
pub use desktop_profile::DesktopProfile;
pub mod dispatch;
mod dispatch_chat_ext;
pub mod dispatch_computer;
mod dispatch_files;
mod dispatch_history;
pub mod dispatch_memory;
pub mod dispatch_ops;
pub mod dispatch_plugins;
pub mod dispatch_review;
mod dispatch_ssh;
pub mod dispatch_studio;
mod dispatch_terminal;
mod dispatch_workflows;
pub mod dispatch_workspace;
pub mod event_log;
pub mod local_folders;
pub mod logging;
pub mod memory_router;
pub mod pi;
pub mod preview;
pub mod scheduler;
mod shutdown;
pub mod startup_cleanup;
pub mod wiring;
mod workspace_context;

#[cfg(test)]
mod dispatch_tests;

pub use background_tracker::BackgroundTaskTracker;
pub use drivers::{hydrate_system_proxy, refresh_system_proxy};
pub use event_log::{EventReplayBatch, EventReplayLog, EventSubscription, SequencedStreamEvent};
pub use logging::{
    enforce_log_retention, init_logging, process_reporter_token, REPORTER_TOKEN_HEADER,
};
#[cfg(feature = "desktop-updates")]
pub use net::update_transport;
pub use preview::{PREVIEW_SANDBOX_CSP, PREVIEW_SANDBOX_HTML};
pub use scheduler::{spawn_scheduler_loop, SchedulerHandle, DEFAULT_SCHEDULER_POLL_SECS};
pub use store::{FeedbackReport, InstanceLock, SecretBackendMode};
pub use wiring::AppContext;
