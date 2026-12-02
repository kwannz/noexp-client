use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kernel::{AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::DbResultExt;

/// Owns the persistent mapping from logical palace IDs to random storage IDs.
pub(super) struct PalaceFiles {
    dir: PathBuf,
    index: Mutex<Connection>,
}

impl PalaceFiles {
    pub(super) fn open(dir: &Path) -> AppResult<Self> {
        let index = Connection::open(dir.join(".palace-files.sqlite3")).db()?;
        index
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS palace_files (
                palace_id TEXT PRIMARY KEY, storage_id TEXT UNIQUE NOT NULL
             );",
            )
            .db()?;
        Ok(Self {
            dir: dir.to_path_buf(),
            index: Mutex::new(index),
        })
    }

    fn registered_path(&self, index: &Connection, palace_id: &str) -> AppResult<Option<PathBuf>> {
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput(
                "Palace ID cannot be empty".to_string(),
            ));
        }
        let stored = index
            .query_row(
                "SELECT storage_id FROM palace_files WHERE palace_id = ?1",
                params![palace_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .db()?;
        stored
            .map(|raw| {
                let id = Uuid::parse_str(&raw).map_err(|err| {
                    AppError::Storage(format!("Invalid palace storage ID: {err}"))
                })?;
                Ok(self.dir.join(format!("{id}.db")))
            })
            .transpose()
    }

    /// Path of a palace that already has a storage ID; never registers a new one.
    pub(super) fn existing_path(&self, palace_id: &str) -> AppResult<Option<PathBuf>> {
        let index = self
            .index
            .lock()
            .map_err(|err| AppError::Storage(format!("Palace index lock poisoned: {err}")))?;
        self.registered_path(&index, palace_id.trim())
    }

    pub(super) fn path_for(&self, palace_id: &str) -> AppResult<PathBuf> {
        let palace_id = palace_id.trim();
        let mut index = self
            .index
            .lock()
            .map_err(|err| AppError::Storage(format!("Palace index lock poisoned: {err}")))?;
        let tx = index
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .db()?;
        let path = match self.registered_path(&tx, palace_id)? {
            Some(path) => path,
            None => {
                let id = Uuid::new_v4();
                let path = self.dir.join(format!("{id}.db"));
                if path.exists() {
                    return Err(AppError::Storage(
                        "Generated palace storage ID already exists".to_string(),
                    ));
                }
                tx.execute(
                    "INSERT INTO palace_files (palace_id, storage_id) VALUES (?1, ?2)",
                    params![palace_id, id.to_string()],
                )
                .db()?;
                path
            }
        };
        tx.commit().db()?;
        Ok(path)
    }

    pub(super) fn existing_palace_ids(&self) -> AppResult<Vec<String>> {
        let index = self
            .index
            .lock()
            .map_err(|err| AppError::Storage(format!("Palace index lock poisoned: {err}")))?;
        let mut stmt = index
            .prepare("SELECT palace_id, storage_id FROM palace_files")
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .db()?;
        let mut ids = Vec::new();
        for row in rows {
            let (palace_id, storage_id) = row.db()?;
            let storage_id = Uuid::parse_str(&storage_id)
                .map_err(|err| AppError::Storage(format!("Invalid palace storage ID: {err}")))?;
            if self.dir.join(format!("{storage_id}.db")).exists() {
                ids.push(palace_id);
            }
        }
        Ok(ids)
    }
}
