use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use rusqlite::{params, Connection, OpenFlags};
use uuid::Uuid;

use super::palace_files::PalaceFiles;
use crate::secrets::{KeyringSecretStore, SecretBackend};
use crate::DbResultExt;
use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};

const DEFAULT_ROOM: &str = "general";

/// Safe, deterministic filename stem for a palace ID (prevents path traversal).
pub fn sanitize_palace_file_stem(palace_id: &str) -> AppResult<String> {
    let trimmed = palace_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Palace ID cannot be empty".to_string(),
        ));
    }
    let cleaned: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '_') {
        return Err(AppError::InvalidInput(format!(
            "Invalid palace ID: {palace_id}"
        )));
    }
    Ok(cleaned)
}

fn source_to_str(source: MemorySource) -> &'static str {
    match source {
        MemorySource::AutoDistill => "auto_distill",
        MemorySource::ExplicitUser => "explicit_user",
        MemorySource::ExplicitModel => "explicit_model",
        MemorySource::ToolArtifact => "tool_artifact",
    }
}

fn parse_source(raw: &str) -> MemorySource {
    match raw {
        "auto_distill" => MemorySource::AutoDistill,
        "explicit_model" => MemorySource::ExplicitModel,
        "tool_artifact" => MemorySource::ToolArtifact,
        _ => MemorySource::ExplicitUser,
    }
}

fn build_fts5_match_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" OR "))
    }
}

fn init_palace_schema(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS memories (
             id TEXT PRIMARY KEY,
             palace_id TEXT NOT NULL,
             room TEXT NOT NULL,
             content TEXT NOT NULL,
             source TEXT NOT NULL,
             conversation_id TEXT,
             message_id TEXT,
             created_at TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_memories_room ON memories(room);
         CREATE INDEX IF NOT EXISTS idx_memories_conv_source ON memories(conversation_id, source);
         CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(
             id UNINDEXED,
             room,
             content,
             tokenize = 'unicode61'
         );",
    )
    .db()?;
    Ok(())
}

/// Embedded per-palace SQLite memory backend (Section 6.6).
/// Each palace resides in its own physical `.db` file inside `palaces_dir`
/// to guarantee strict physical isolation across palaces.
#[derive(Clone)]
pub struct EmbeddedSqliteMemoryStore {
    files: Arc<PalaceFiles>,
    /// Every palace operation waits here asynchronously (see `on_blocking_worker`), so a
    /// cancelled one never reaches a blocking worker or blocks the async thread.
    admission: Arc<tokio::sync::Mutex<()>>,
    conns: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<Connection>>>>>,
}

impl EmbeddedSqliteMemoryStore {
    pub fn open(palaces_dir: impl AsRef<Path>) -> AppResult<Self> {
        let dir = palaces_dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|e| {
            AppError::Storage(format!(
                "Failed to create memory palaces directory '{}': {e}",
                dir.display()
            ))
        })?;
        Ok(Self {
            files: Arc::new(PalaceFiles::open(&dir)?),
            admission: Arc::new(tokio::sync::Mutex::new(())),
            conns: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn palace_db_path(&self, palace_id: &str) -> AppResult<PathBuf> {
        self.files.path_for(palace_id)
    }

    pub fn remove_palace_db(&self, palace_id: &str) -> AppResult<bool> {
        let Some(path) = self.files.existing_path(palace_id)? else {
            return Ok(false);
        };
        {
            let mut map = self
                .conns
                .lock()
                .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?;
            map.remove(&path);
        }
        let mut removed = false;
        for candidate in [
            path.clone(),
            PathBuf::from(format!("{}-wal", path.display())),
            PathBuf::from(format!("{}-shm", path.display())),
        ] {
            if candidate.exists() {
                fs::remove_file(&candidate).map_err(|e| {
                    AppError::Storage(format!(
                        "Failed to delete palace file '{}': {e}",
                        candidate.display()
                    ))
                })?;
                if candidate == path {
                    removed = true;
                }
            }
        }
        Ok(removed)
    }

    /// Connection to a palace that already has a storage ID and a file; never creates either.
    fn existing_connection(&self, palace_id: &str) -> AppResult<Option<Arc<Mutex<Connection>>>> {
        let Some(path) = self.files.existing_path(palace_id)? else {
            return Ok(None);
        };
        if !path.exists() {
            return Ok(None);
        }
        self.connection_at(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map(Some)
    }

    fn connection_at(&self, path: &Path, flags: OpenFlags) -> AppResult<Arc<Mutex<Connection>>> {
        let mut map = self
            .conns
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?;
        if let Some(existing) = map.get(path) {
            return Ok(Arc::clone(existing));
        }
        let conn = Connection::open_with_flags(path, flags).db()?;
        init_palace_schema(&conn)?;
        let shared = Arc::new(Mutex::new(conn));
        map.insert(path.to_owned(), Arc::clone(&shared));
        Ok(shared)
    }

    fn keyword_search_sync(
        conn: &Connection,
        query: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        let clean_query = query.trim();
        if clean_query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let clean_room = room.map(str::trim).filter(|r| !r.is_empty());
        let mut hits = Vec::new();
        let mut seen = HashSet::new();

        // 1. Primary FTS5 BM25 search
        if let Some(fts_query) = build_fts5_match_query(clean_query) {
            let sql = if clean_room.is_some() {
                "SELECT m.id, m.palace_id, m.room, m.content, m.source,
                        m.conversation_id, m.message_id, m.created_at,
                        bm25(memories_fts) AS rank_score
                 FROM memories_fts
                 JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1 AND m.room = ?2
                 ORDER BY rank_score ASC
                 LIMIT ?3"
            } else {
                "SELECT m.id, m.palace_id, m.room, m.content, m.source,
                        m.conversation_id, m.message_id, m.created_at,
                        bm25(memories_fts) AS rank_score
                 FROM memories_fts
                 JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1
                 ORDER BY rank_score ASC
                 LIMIT ?2"
            };
            let mut stmt = conn.prepare(sql).db()?;
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(MemoryEntry, f64)> {
                let source_raw: String = row.get(4)?;
                let entry = MemoryEntry {
                    id: row.get(0)?,
                    palace_id: row.get(1)?,
                    room: row.get(2)?,
                    content: row.get(3)?,
                    source: parse_source(&source_raw),
                    conversation_id: row.get(5)?,
                    message_id: row.get(6)?,
                    created_at: row.get(7)?,
                };
                let bm25_val: f64 = row.get(8)?;
                Ok((entry, bm25_val))
            };
            let rows = if let Some(r) = clean_room {
                stmt.query_map(params![fts_query, r, limit as i64], map_row)
                    .db()?
                    .collect::<Result<Vec<_>, _>>()
                    .db()?
            } else {
                stmt.query_map(params![fts_query, limit as i64], map_row)
                    .db()?
                    .collect::<Result<Vec<_>, _>>()
                    .db()?
            };
            for (entry, bm25_val) in rows {
                if seen.insert(entry.id.clone()) {
                    let tokens = estimate_tokens(&entry.content) as usize;
                    // BM25 in SQLite FTS5 is lower-is-better (often negative); invert into positive relevance
                    let score = 1.0_f32 / (1.0_f32 + (bm25_val.abs() as f32));
                    hits.push(MemorySearchHit {
                        entry,
                        score,
                        tokens,
                    });
                }
            }
        }

        // 2. CJK / substring fallback when FTS5 unicode61 token boundaries do not split CJK phrases
        if hits.len() < limit {
            let remaining = limit - hits.len();
            let like_pattern = format!("%{}%", clean_query);
            let sql = if clean_room.is_some() {
                "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at
                 FROM memories
                 WHERE room = ?1 AND (content LIKE ?2 OR room LIKE ?2)
                 ORDER BY created_at DESC
                 LIMIT ?3"
            } else {
                "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at
                 FROM memories
                 WHERE content LIKE ?1 OR room LIKE ?1
                 ORDER BY created_at DESC
                 LIMIT ?2"
            };
            let mut stmt = conn.prepare(sql).db()?;
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<MemoryEntry> {
                let source_raw: String = row.get(4)?;
                Ok(MemoryEntry {
                    id: row.get(0)?,
                    palace_id: row.get(1)?,
                    room: row.get(2)?,
                    content: row.get(3)?,
                    source: parse_source(&source_raw),
                    conversation_id: row.get(5)?,
                    message_id: row.get(6)?,
                    created_at: row.get(7)?,
                })
            };
            let rows = if let Some(r) = clean_room {
                stmt.query_map(params![r, like_pattern, remaining as i64], map_row)
                    .db()?
                    .collect::<Result<Vec<_>, _>>()
                    .db()?
            } else {
                stmt.query_map(params![like_pattern, remaining as i64], map_row)
                    .db()?
                    .collect::<Result<Vec<_>, _>>()
                    .db()?
            };
            for entry in rows {
                if seen.insert(entry.id.clone()) {
                    let tokens = estimate_tokens(&entry.content) as usize;
                    hits.push(MemorySearchHit {
                        entry,
                        score: 0.4,
                        tokens,
                    });
                }
            }
        }

        Ok(hits)
    }
}

impl EmbeddedSqliteMemoryStore {
    /// Runs palace SQLite work on a blocking worker. Callers queue for `admission` asynchronously,
    /// so a deadline can cancel the wait, the async thread never busy-waits on a foreign SQLite
    /// lock, and at most one operation (the one already admitted) occupies a blocking worker.
    async fn on_blocking_worker<T, F>(&self, op: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Self) -> AppResult<T> + Send + 'static,
    {
        let admission = Arc::clone(&self.admission).lock_owned().await;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let result = op(&store);
            drop(admission);
            result
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory task failed: {err}")))?
    }

    fn write_entry_blocking(&self, saved: &MemoryEntry) -> AppResult<()> {
        let path = self.palace_db_path(&saved.palace_id)?;
        let conn_arc = self.connection_at(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        let mut conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT INTO memories (
                id, palace_id, room, content, source, conversation_id, message_id, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET palace_id=excluded.palace_id, room=excluded.room,
                 content=excluded.content, source=excluded.source, conversation_id=excluded.conversation_id,
                 message_id=excluded.message_id, created_at=excluded.created_at",
            params![
                saved.id,
                saved.palace_id,
                saved.room,
                saved.content,
                source_to_str(saved.source),
                saved.conversation_id,
                saved.message_id,
                saved.created_at,
            ],
        )
        .db()?;
        tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![saved.id])
            .db()?;
        tx.execute(
            "INSERT INTO memories_fts (id, room, content) VALUES (?1, ?2, ?3)",
            params![saved.id, saved.room, saved.content],
        )
        .db()?;
        tx.commit().db()?;
        Ok(())
    }

    fn list_blocking(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(conn_arc) = self.existing_connection(palace_id)? else {
            return Ok(Vec::new());
        };
        let conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let clean_room = room.map(str::trim).filter(|r| !r.is_empty());
        let clean_query = query.map(str::trim).filter(|q| !q.is_empty());

        let mut sql = String::from(
            "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at
             FROM memories WHERE 1 = 1",
        );
        let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(r) = clean_room {
            sql.push_str(" AND room = ?");
            bind_values.push(rusqlite::types::Value::Text(r.to_string()));
        }
        if let Some(q) = clean_query {
            sql.push_str(" AND (content LIKE ? OR room LIKE ?)");
            let pat = format!("%{q}%");
            bind_values.push(rusqlite::types::Value::Text(pat.clone()));
            bind_values.push(rusqlite::types::Value::Text(pat));
        }
        sql.push_str(" ORDER BY created_at DESC LIMIT ?");
        bind_values.push(rusqlite::types::Value::Integer(limit as i64));

        let mut stmt = conn.prepare(&sql).db()?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |row| {
                let source_raw: String = row.get(4)?;
                Ok(MemoryEntry {
                    id: row.get(0)?,
                    palace_id: row.get(1)?,
                    room: row.get(2)?,
                    content: row.get(3)?,
                    source: parse_source(&source_raw),
                    conversation_id: row.get(5)?,
                    message_id: row.get(6)?,
                    created_at: row.get(7)?,
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    fn delete_blocking(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let Some(conn_arc) = self.existing_connection(palace_id)? else {
            return Ok(false);
        };
        let mut conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let tx = conn.transaction().db()?;
        let affected = tx
            .execute("DELETE FROM memories WHERE id = ?1", params![entry_id])
            .db()?;
        tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![entry_id])
            .db()?;
        tx.commit().db()?;
        Ok(affected > 0)
    }

    /// Cascade-deletes ONLY `MemorySource::AutoDistill` entries belonging to `conversation_id`
    /// across all embedded palace DBs, strictly preserving ExplicitUser / ExplicitModel / ToolArtifact.
    fn delete_auto_for_conversation_blocking(&self, conversation_id: &str) -> AppResult<usize> {
        let conv_id = conversation_id.trim();
        if conv_id.is_empty() {
            return Ok(0);
        }
        let mut total_deleted = 0usize;
        for palace_id in self.files.existing_palace_ids()? {
            let Some(conn_arc) = self.existing_connection(&palace_id)? else {
                continue;
            };
            let mut conn = conn_arc
                .lock()
                .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
            let tx = conn.transaction().db()?;
            let ids: Vec<String> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT id FROM memories
                         WHERE conversation_id = ?1 AND source = 'auto_distill'",
                    )
                    .db()?;
                let mapped = stmt
                    .query_map(params![conv_id], |row| row.get::<_, String>(0))
                    .db()?;
                let mut found = Vec::new();
                for row in mapped {
                    found.push(row.db()?);
                }
                found
            };
            for id in &ids {
                tx.execute("DELETE FROM memories WHERE id = ?1", params![id])
                    .db()?;
                tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![id])
                    .db()?;
            }
            tx.commit().db()?;
            total_deleted += ids.len();
        }
        Ok(total_deleted)
    }

    fn rebuild_index_blocking(&self, palace_id: &str) -> AppResult<usize> {
        let Some(conn_arc) = self.existing_connection(palace_id)? else {
            return Ok(0);
        };
        let mut conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let tx = conn.transaction().db()?;
        tx.execute("DELETE FROM memories_fts", []).db()?;
        let inserted = tx
            .execute(
                "INSERT INTO memories_fts (id, room, content)
                 SELECT id, room, content FROM memories",
                [],
            )
            .db()?;
        tx.commit().db()?;
        Ok(inserted)
    }
}

#[async_trait]
impl MemoryStore for EmbeddedSqliteMemoryStore {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        let palace_id = entry.palace_id.trim();
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput(
                "MemoryEntry.palace_id cannot be empty".to_string(),
            ));
        }
        let content = entry.content.trim();
        if content.is_empty() {
            return Err(AppError::InvalidInput(
                "Memory content cannot be empty".to_string(),
            ));
        }
        let saved = MemoryEntry {
            id: if entry.id.trim().is_empty() {
                Uuid::new_v4().to_string()
            } else {
                entry.id.trim().to_string()
            },
            palace_id: palace_id.to_string(),
            room: if entry.room.trim().is_empty() {
                DEFAULT_ROOM.to_string()
            } else {
                entry.room.trim().to_string()
            },
            content: content.to_string(),
            source: entry.source,
            conversation_id: entry
                .conversation_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            message_id: entry
                .message_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            created_at: if entry.created_at.trim().is_empty() {
                Utc::now().to_rfc3339()
            } else {
                entry.created_at.trim().to_string()
            },
        };
        self.on_blocking_worker({
            let saved = saved.clone();
            move |store| store.write_entry_blocking(&saved)
        })
        .await?;
        Ok(saved)
    }

    async fn search(
        &self,
        palace_id: &str,
        query: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let palace_id = palace_id.to_owned();
        let query = query.to_owned();
        let room = room.map(str::to_owned);
        self.on_blocking_worker(move |store| {
            let Some(conn_arc) = store.existing_connection(&palace_id)? else {
                return Ok(Vec::new());
            };
            let conn = conn_arc
                .lock()
                .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
            Self::keyword_search_sync(&conn, &query, room.as_deref(), limit)
        })
        .await
    }

    async fn list(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        let palace_id = palace_id.to_owned();
        let room = room.map(str::to_owned);
        let query = query.map(str::to_owned);
        self.on_blocking_worker(move |store| {
            store.list_blocking(&palace_id, room.as_deref(), query.as_deref(), limit)
        })
        .await
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let palace_id = palace_id.to_owned();
        let entry_id = entry_id.to_owned();
        self.on_blocking_worker(move |store| store.delete_blocking(&palace_id, &entry_id))
            .await
    }

    /// Cascade-deletes ONLY `MemorySource::AutoDistill` entries belonging to `conversation_id`
    /// across all embedded palace DBs, strictly preserving ExplicitUser / ExplicitModel / ToolArtifact.
    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let conversation_id = conversation_id.to_owned();
        self.on_blocking_worker(move |store| {
            store.delete_auto_for_conversation_blocking(&conversation_id)
        })
        .await
    }

    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> {
        self.list(palace_id, None, None, 100_000).await
    }

    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let mut imported = 0usize;
        for item in entries {
            let mut normalized = item.clone();
            normalized.palace_id = palace_id.to_string();
            if normalized.content.trim().is_empty() {
                continue;
            }
            let _saved = self.save(&normalized).await?;
            imported += 1;
        }
        Ok(imported)
    }

    async fn rebuild_index(&self, palace_id: &str) -> AppResult<usize> {
        let palace_id = palace_id.to_owned();
        self.on_blocking_worker(move |store| store.rebuild_index_blocking(&palace_id))
            .await
    }
}

/// Credential manager for external memory backends (Qdrant, Section 6.6). Each palace's API key
/// lives in its own `0600` secret file under `secrets_dir`, never in SQLite or the keychain: the one
/// approved exception to the single keychain entry (ADR-017; `pnpm check` limits `for_file_backend` callers).
pub struct PalaceSecretStore {
    secrets_dir: PathBuf,
}

impl PalaceSecretStore {
    pub fn new(secrets_dir: impl AsRef<Path>) -> Self {
        Self {
            secrets_dir: secrets_dir.as_ref().to_path_buf(),
        }
    }

    fn backend_for_palace(&self, palace_id: &str) -> AppResult<KeyringSecretStore> {
        let stem = sanitize_palace_file_stem(palace_id)?;
        Ok(KeyringSecretStore::for_file_backend(
            self.secrets_dir
                .join(format!(".noexp_palace_{stem}.secret")),
        ))
    }

    pub fn get_api_key(&self, palace_id: &str) -> AppResult<Option<Secret>> {
        let backend = self.backend_for_palace(palace_id)?;
        Ok(backend
            .get_api_key()?
            .filter(|k| !k.trim().is_empty())
            .map(Secret::new))
    }

    pub fn set_api_key(&self, palace_id: &str, key: &str) -> AppResult<()> {
        let backend = self.backend_for_palace(palace_id)?;
        let trimmed = key.trim();
        if trimmed.is_empty() {
            backend.delete_api_key()
        } else {
            backend.set_api_key(trimmed)
        }
    }

    pub fn delete_api_key(&self, palace_id: &str) -> AppResult<()> {
        let backend = self.backend_for_palace(palace_id)?;
        backend.delete_api_key()
    }
}
