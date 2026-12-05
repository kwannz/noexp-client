//! 职责：组织 `crates/store` 持久化子系统，统一导出 `SqliteStore`、单系统钥匙串 `KeyringSecretStore`、内嵌记忆库与 `pi` JSONL v3 投影接口。
//! 边界与依赖：位于 `crates/store` 根模块，仅依赖 `kernel` 与底层存储库，不横向引用业务或宿主 crate。
//! 核心不变量/约束：Tier 1 对话真源为 `pi` JSONL v3 + 增量投影；Tier 2 权威为单基线 SQLite；密钥仅由 `secrets.rs` 与 `memory/embedded.rs` 管理。

mod context_store;
mod conversations;
mod feedback_monitor;
pub mod instance_lock;
pub mod memory;
mod message_queue;
mod messages;
pub mod migrations;
mod palaces_permissions;
pub mod pi_exporter;
mod pi_jsonl;
pub mod pi_sessions;
mod plugins_rules_roles;
mod repo;
pub mod run_trace;
mod schedules;
pub mod secrets;
pub mod sqlite;
mod store_impl;
mod tasks;
mod undo;
mod workflows;
mod workspace;
pub use undo::UndoRecord;

pub use conversations::SessionIndexProjection;
pub use feedback_monitor::{
    ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, VersionMilestone,
};
pub use instance_lock::{InstanceLock, DEFAULT_DB_FILE_NAME};
pub use memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};
pub use migrations::{LegacyArchiveNotice, SchemaFingerprint, BASELINE_SCHEMA_VERSION};
pub use pi_exporter::{
    build_assistant_jsonl_entry, parse_image_attachment_block, rewrite_jsonl_tail_atomically,
    serialize_assistant_jsonl_message, serialize_pi_usage, serialize_user_jsonl_content,
    LegacyExportOutcome, LegacyExportStatus,
};
pub use pi_jsonl::{read_pi_jsonl_tail_window, PiJsonlTailWindow};
pub use pi_sessions::{
    conversation_session_jsonl_path, group_bot_session_jsonl_path, sanitize_session_segment,
    PiEntryRecord, PiSessionLink, ProjectionBatchReport,
};
pub use schedules::{
    ScheduleDefinition, ScheduleRunRecord, ScheduleVersion, ScheduleVersionHistory,
};
pub use secrets::{
    GatewaySignIn, GatewaySlot, KeyringProvider, KeyringSecretStore, SecretBackendMode,
    SecretLastOp, SlotRecord,
};
pub use sqlite::{SqliteStore, StartupRecoveryReport};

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
