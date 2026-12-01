use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kernel::{AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use super::embedded::init_palace_schema;
use crate::DbResultExt;

/// Owns the persistent mapping from logical palace IDs to random storage IDs.
pub(super) struct PalaceFiles {
    dir: PathBuf,
    index: Mutex<Connection>,
}

impl PalaceFiles {
    pub(super) fn open(dir: &Path) -> AppResult<Self> {
        let index = Connection::open(dir.join(".palace-files.sqlite3")).db()?;
        index.execute_batch(
            "CREATE TABLE IF NOT EXISTS palace_files (
                palace_id TEXT PRIMARY KEY, storage_id TEXT UNIQUE NOT NULL
             );",
        ).db()?;
        let known_files = {
            let mut stmt = index.prepare("SELECT storage_id FROM palace_files").db()?;
            let ids = stmt.query_map([], |row| row.get::<_, String>(0)).db()?
                .collect::<Result<Vec<_>, _>>().db()?;
            ids.into_iter().map(|id| {
                Uuid::parse_str(&id)
                    .map(|id| format!("{id}.db"))
                    .map_err(|err| AppError::Storage(format!("Invalid palace storage ID: {err}")))
            }).collect::<AppResult<HashSet<_>>>()?
        };
        let files = Self { dir: dir.to_path_buf(), index: Mutex::new(index) };
        let mut legacy_paths = Vec::new();
        for entry in fs::read_dir(dir).map_err(|err| AppError::Storage(err.to_string()))? {
            let path = entry.map_err(|err| AppError::Storage(err.to_string()))?.path();
            if path.is_file() && path.extension().is_some_and(|ext| ext == "db")
                && !known_files.contains(path.file_name().and_then(|name| name.to_str()).ok_or_else(|| {
                    AppError::Storage("Palace filename is not UTF-8".to_string())
                })?)
            {
                legacy_paths.push(path);
            }
        }
        for path in legacy_paths {
            files.migrate_legacy_file(&path)?;
        }
        Ok(files)
    }

    pub(super) fn path_for(&self, palace_id: &str) -> AppResult<PathBuf> {
        let palace_id = palace_id.trim();
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput("Palace ID cannot be empty".to_string()));
        }
        let mut index = self.index.lock()
            .map_err(|err| AppError::Storage(format!("Palace index lock poisoned: {err}")))?;
        let tx = index.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).db()?;
        let stored = tx.query_row("SELECT storage_id FROM palace_files WHERE palace_id = ?1",
            params![palace_id], |row| row.get::<_, String>(0)).optional().db()?;
        let id = match stored {
            Some(id) => Uuid::parse_str(&id)
                .map_err(|err| AppError::Storage(format!("Invalid palace storage ID: {err}")))?,
            None => {
                let id = Uuid::new_v4();
                if self.dir.join(format!("{id}.db")).exists() {
                    return Err(AppError::Storage("Generated palace storage ID already exists".to_string()));
                }
                tx.execute("INSERT INTO palace_files (palace_id, storage_id) VALUES (?1, ?2)",
                    params![palace_id, id.to_string()]).db()?;
                id
            }
        };
        tx.commit().db()?;
        Ok(self.dir.join(format!("{id}.db")))
    }

    pub(super) fn existing_palace_ids(&self) -> AppResult<Vec<String>> {
        let index = self.index.lock()
            .map_err(|err| AppError::Storage(format!("Palace index lock poisoned: {err}")))?;
        let mut stmt = index.prepare("SELECT palace_id, storage_id FROM palace_files").db()?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).db()?;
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

    fn migrate_legacy_file(&self, source: &Path) -> AppResult<()> {
        let legacy = Connection::open(source).db()?;
        let owners = {
            let mut stmt = legacy.prepare("SELECT DISTINCT palace_id FROM memories").db()?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).db()?
                .collect::<Result<Vec<_>, _>>().db()?;
            rows
        };
        for owner in &owners {
            let destination = self.path_for(owner)?;
            let mut target = Connection::open(destination).db()?;
            init_palace_schema(&target)?;
            target.execute("ATTACH DATABASE ?1 AS legacy", params![source.to_str().ok_or_else(|| {
                AppError::Storage("Legacy palace path is not UTF-8".to_string())
            })?]).db()?;
            let tx = target.transaction().db()?;
            tx.execute(
                "INSERT OR IGNORE INTO memories
                 (id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding)
                 SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
                 FROM legacy.memories WHERE palace_id = ?1", params![owner],
            ).db()?;
            tx.execute_batch("DELETE FROM memories_fts;
                INSERT INTO memories_fts (id, room, content) SELECT id, room, content FROM memories;")
                .db()?;
            tx.commit().db()?;
        }
        // All destinations are durable before retiring the source. On error the source remains,
        // and INSERT OR IGNORE makes a later startup safely resume an interrupted migration.
        legacy.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").db()?;
        drop(legacy);
        fs::remove_file(source).map_err(|err| AppError::Storage(err.to_string()))?;
        tracing::info!(module = "STO", path = %source.display(), palaces = owners.len(),
            "Migrated legacy palace storage to random IDs");
        Ok(())
    }
}
