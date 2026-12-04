pub mod account;
pub mod background_tracker;
pub mod code_metrics;
pub mod command;
pub mod command_registry;
pub use command::Command;
mod desktop_profile;
pub mod diagnose;
pub use desktop_profile::DesktopProfile;
pub mod dispatch;
mod dispatch_account;
pub mod dispatch_computer;
pub mod dispatch_fanout;
mod dispatch_files;
mod dispatch_group;
pub mod dispatch_memory;
pub mod dispatch_monitor;
pub mod dispatch_narration;
pub mod dispatch_plugins;
pub mod dispatch_queue;
pub mod dispatch_review;
pub mod dispatch_rules;
pub mod dispatch_schedules;
pub mod dispatch_skills;
mod dispatch_ssh;
pub mod dispatch_tasks;
pub mod dispatch_transcription;
pub mod dispatch_video_export;
mod dispatch_workflows;
pub mod dispatch_workspace;
pub mod event_log;
pub mod local_folders;
pub mod logging;
pub mod memory_router;
pub mod pi;
pub mod preview;
pub mod scheduler;
pub mod startup_cleanup;
pub mod wiring;

#[cfg(test)]
mod tests_dispatch;

pub use background_tracker::BackgroundTaskTracker;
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
