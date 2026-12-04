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
mod repo;
mod request_usage;
mod run_items;
pub mod run_trace;
mod schedule_versions;
mod schedules;
pub mod secrets;
mod skills;
pub mod sqlite;
mod ssh_hosts;
mod store_impl;
mod stored_outputs;
mod tasks;
mod tree;
mod workflows;
mod workspace;

pub use feedback_monitor::{
    ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, VersionMilestone,
};
pub use instance_lock::{InstanceLock, DEFAULT_DB_FILE_NAME};
pub use memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};
pub use migrations::{LegacyArchiveNotice, SchemaFingerprint, BASELINE_SCHEMA_VERSION};
pub use pi_exporter::{LegacyExportOutcome, LegacyExportStatus};
pub use pi_sessions::{
    conversation_session_jsonl_path, group_bot_session_jsonl_path, sanitize_session_segment,
    PiEntryRecord, PiSessionLink, ProjectionBatchReport,
};
pub use schedule_versions::{ScheduleDefinition, ScheduleVersion, ScheduleVersionHistory};
pub use schedules::ScheduleRunRecord;
pub use secrets::{
    GatewaySignIn, GatewaySlot, KeyringProvider, KeyringSecretStore, SecretBackendMode,
    SecretLastOp, SlotRecord,
};
pub use sqlite::SqliteStore;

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
