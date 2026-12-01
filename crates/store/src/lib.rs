mod compaction;
mod conversations;
mod extras;
pub mod instance_lock;
pub mod memory;
mod messages;
pub mod migrations;
pub mod presets;
pub mod run_trace;
pub mod secrets;
pub mod sqlite;
mod stage5_state;
mod stage7_state;
mod stage8_state;
mod stage8_work;
mod stage9_workspace;
mod store_impl;
pub mod tree;

pub use instance_lock::{InstanceLock, DEFAULT_DB_FILE_NAME};
pub use memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};
pub use presets::default_presets;
pub use secrets::{
    KeyringProvider, KeyringSecretStore, MemorySecretStore, SecretBackend, SecretBackendMode,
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
