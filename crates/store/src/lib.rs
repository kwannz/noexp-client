mod chat_drafts;
mod compaction;
mod conversations;
mod fanout;
mod feedback_monitor;
mod group_bots;
pub mod instance_lock;
mod json_column;
pub mod memory;
mod message_queue;
mod message_tree;
mod messages;
pub mod migrations;
mod model_directory;
mod palaces_permissions;
pub mod pi_exporter;
pub mod pi_sessions;
mod plugins_rules_roles;
mod request_usage;
mod run_items;
pub mod run_trace;
mod schedule_versions;
mod schedules;
mod secret_document;
mod secret_memory;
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

pub use feedback_monitor::{
    ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, VersionMilestone,
};
pub use instance_lock::{InstanceLock, DEFAULT_DB_FILE_NAME};
pub use memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};
pub use migrations::{LegacyArchiveNotice, SchemaFingerprint, BASELINE_SCHEMA_VERSION};
pub use pi_exporter::{LegacyExportOutcome, LegacyExportStatus};
pub use pi_sessions::{PiEntryRecord, PiSessionLink, ProjectionBatchReport};
pub use schedule_versions::{ScheduleDefinition, ScheduleVersion, ScheduleVersionHistory};
pub use schedules::ScheduleRunRecord;
pub use secret_document::{GatewaySignIn, GatewaySlot, SlotRecord};
pub use secrets::{
    KeyringProvider, KeyringSecretStore, MemorySecretStore, SecretBackend, SecretBackendMode,
    SecretLastOp,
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
mod message_tree_tests;
#[cfg(test)]
mod tests;
