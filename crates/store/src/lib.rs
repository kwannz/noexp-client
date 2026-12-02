mod chat_drafts;
mod compaction;
mod conversations;
mod fanout;
mod json_column;
mod group_bots;
mod feedback_monitor;
pub mod instance_lock;
pub mod memory;
mod message_queue;
mod message_tree;
mod messages;
mod model_directory;
pub mod migrations;
mod palaces_permissions;
mod plugins_rules_roles;
pub mod builtin_skills;
pub mod run_trace;
mod schedules;
pub mod secrets;
mod skills;
pub mod sqlite;
mod ssh_hosts;
mod store_impl;
mod stored_outputs;
mod tasks;
pub mod tree;
mod workflows;
mod workspace;

pub use instance_lock::{InstanceLock, DEFAULT_DB_FILE_NAME};
pub use memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};
pub use builtin_skills::default_skills;
pub use feedback_monitor::{ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, VersionMilestone};
pub use schedules::ScheduleRunRecord;
pub use secrets::{
    KeyringProvider, KeyringSecretStore, MemorySecretStore, SecretBackend, SecretBackendMode, SecretLastOp,
};
pub use sqlite::SqliteStore;
pub use tree::TreeEngine;

use kernel::{AppError, AppResult};

pub(crate) trait DbResultExt<T> {
    fn db(self) -> AppResult<T>;
}

impl<T> DbResultExt<T> for Result<T, rusqlite::Error> {
    fn db(self) -> AppResult<T> {
        self.map_err(|e| AppError::Storage(e.to_string()))
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod message_tree_tests;
