//! 职责：实现内嵌按宫殿物理隔离 SQLite 记忆库（`EmbeddedSqliteMemoryStore`，含 FTS5 BM25 + CJK 回退检索）与外部宫殿 `0600` 密钥存储（`PalaceSecretStore`）。
//! 边界与依赖：位于 `crates/store/src/memory`，复用 `crate::repo`、`crate::secrets::KeyringSecretStore` 与 `kernel::MemoryStore`。
//! 核心不变量/约束：每个宫殿独占物理 `.db` 文件；异步排队 `admission` 确保超时可取消且不阻塞工作线程；删除对话仅级联清理 `auto_distill` 记忆。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};
use rusqlite::{params, params_from_iter, types::Value as SqlVal, Connection, OpenFlags, Row};

use super::palace_files::PalaceFiles;
use crate::repo::{
    exec_bool, id_or_new, now_iso, opt_trimmed, query_vec, require_non_empty, ts_or_now, RowExt,
};
use crate::secrets::KeyringSecretStore;
use crate::DbResultExt;

const DEFAULT_ROOM: &str = "general";
const ENTRY_COLS: &str =
    "id, palace_id, room, content, source, conversation_id, message_id, created_at";

pub fn sanitize_palace_file_stem(palace_id: &str) -> AppResult<String> {
    let trimmed = require_non_empty(palace_id, "Palace ID cannot be empty")?;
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

fn source_str(source: MemorySource) -> &'static str {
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

fn map_entry(row: &Row<'_>) -> AppResult<MemoryEntry> {
    Ok(MemoryEntry {
        id: row.col(0)?,
        palace_id: row.col(1)?,
        room: row.col(2)?,
        content: row.col(3)?,
        source: parse_source(&row.col::<String>(4)?),
        conversation_id: row.col(5)?,
        message_id: row.col(6)?,
        created_at: row.col(7)?,
    })
}

fn build_fts5_match_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    (!tokens.is_empty()).then(|| tokens.join(" OR "))
}

fn init_palace_schema(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS memories (
             id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL, content TEXT NOT NULL,
             source TEXT NOT NULL, conversation_id TEXT, message_id TEXT, created_at TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_memories_room ON memories(room);
         CREATE INDEX IF NOT EXISTS idx_memories_conv_source ON memories(conversation_id, source);
         CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(id UNINDEXED, room, content, tokenize = 'unicode61');",
    )
    .db()
}

fn lock_palace_conn(arc: &Mutex<Connection>) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
    arc.lock()
        .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))
}

#[derive(Clone)]
pub struct EmbeddedSqliteMemoryStore {
    files: Arc<PalaceFiles>,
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
        self.conns
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?
            .remove(&path);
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
                removed |= candidate == path;
            }
        }
        Ok(removed)
    }

    fn existing_connection(&self, palace_id: &str) -> AppResult<Option<Arc<Mutex<Connection>>>> {
        let Some(path) = self.files.existing_path(palace_id)?.filter(|p| p.exists()) else {
            return Ok(None);
        };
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

    async fn on_blocking_worker<T, F>(&self, op: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Self) -> AppResult<T> + Send + 'static,
    {
        let admission = Arc::clone(&self.admission).lock_owned().await;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let res = op(&store);
            drop(admission);
            res
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory task failed: {err}")))?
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
        let clean_room = opt_trimmed(room);
        let (mut hits, mut seen) = (Vec::new(), HashSet::new());

        if let Some(fts_query) = build_fts5_match_query(clean_query) {
            let rows = query_vec(
                conn,
                "SELECT m.id, m.palace_id, m.room, m.content, m.source, m.conversation_id, m.message_id, m.created_at,
                        bm25(memories_fts) AS rank_score
                 FROM memories_fts JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.room = ?2)
                 ORDER BY rank_score ASC LIMIT ?3",
                params![fts_query, clean_room, limit as i64],
                |r| Ok((map_entry(r)?, r.col::<f64>(8)?)),
            )?;
            for (entry, bm25_val) in rows {
                if seen.insert(entry.id.clone()) {
                    let tokens = estimate_tokens(&entry.content) as usize;
                    let score = 1.0_f32 / (1.0_f32 + (bm25_val.abs() as f32));
                    hits.push(MemorySearchHit {
                        entry,
                        score,
                        tokens,
                    });
                }
            }
        }

        if hits.len() < limit {
            let (remaining, pat) = ((limit - hits.len()) as i64, format!("%{clean_query}%"));
            let sql = format!(
                "SELECT {ENTRY_COLS} FROM memories
                 WHERE (?1 IS NULL OR room = ?1) AND (content LIKE ?2 OR room LIKE ?2)
                 ORDER BY created_at DESC LIMIT ?3"
            );
            for entry in query_vec(conn, &sql, params![clean_room, pat, remaining], map_entry)? {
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

    fn write_entry_blocking(&self, saved: &MemoryEntry) -> AppResult<()> {
        let path = self.palace_db_path(&saved.palace_id)?;
        let conn_arc = self.connection_at(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        let mut conn = lock_palace_conn(&conn_arc)?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT INTO memories (id, palace_id, room, content, source, conversation_id, message_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET palace_id=excluded.palace_id, room=excluded.room,
                 content=excluded.content, source=excluded.source, conversation_id=excluded.conversation_id,
                 message_id=excluded.message_id, created_at=excluded.created_at",
            params![saved.id, saved.palace_id, saved.room, saved.content, source_str(saved.source), saved.conversation_id, saved.message_id, saved.created_at],
        )
        .db()?;
        tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![saved.id])
            .db()?;
        tx.execute(
            "INSERT INTO memories_fts (id, room, content) VALUES (?1, ?2, ?3)",
            params![saved.id, saved.room, saved.content],
        )
        .db()?;
        tx.commit().db()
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
        let conn = lock_palace_conn(&conn_arc)?;
        let mut sql = format!("SELECT {ENTRY_COLS} FROM memories WHERE 1 = 1");
        let mut binds: Vec<SqlVal> = Vec::new();
        if let Some(r) = opt_trimmed(room) {
            sql.push_str(" AND room = ?");
            binds.push(SqlVal::Text(r.to_string()));
        }
        if let Some(q) = opt_trimmed(query) {
            sql.push_str(" AND (content LIKE ? OR room LIKE ?)");
            let pat = format!("%{q}%");
            binds.push(SqlVal::Text(pat.clone()));
            binds.push(SqlVal::Text(pat));
        }
        sql.push_str(" ORDER BY created_at DESC LIMIT ?");
        binds.push(SqlVal::Integer(limit as i64));
        query_vec(&conn, &sql, params_from_iter(binds), map_entry)
    }

    fn delete_blocking(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let Some(conn_arc) = self.existing_connection(palace_id)? else {
            return Ok(false);
        };
        let mut conn = lock_palace_conn(&conn_arc)?;
        let tx = conn.transaction().db()?;
        let deleted = exec_bool(&tx, "DELETE FROM memories WHERE id = ?1", params![entry_id])?;
        tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![entry_id])
            .db()?;
        tx.commit().db()?;
        Ok(deleted)
    }

    fn delete_auto_for_conversation_blocking(&self, conversation_id: &str) -> AppResult<usize> {
        let Some(conv_id) = opt_trimmed(Some(conversation_id)) else {
            return Ok(0);
        };
        let mut total_deleted = 0_usize;
        for palace_id in self.files.existing_palace_ids()? {
            let Some(conn_arc) = self.existing_connection(&palace_id)? else {
                continue;
            };
            let mut conn = lock_palace_conn(&conn_arc)?;
            let tx = conn.transaction().db()?;
            let ids = query_vec(
                &tx,
                "SELECT id FROM memories WHERE conversation_id = ?1 AND source = 'auto_distill'",
                params![conv_id],
                |r| r.col::<String>(0),
            )?;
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
        let mut conn = lock_palace_conn(&conn_arc)?;
        let tx = conn.transaction().db()?;
        tx.execute("DELETE FROM memories_fts", []).db()?;
        let inserted = tx.execute("INSERT INTO memories_fts (id, room, content) SELECT id, room, content FROM memories", []).db()?;
        tx.commit().db()?;
        Ok(inserted)
    }
}

#[async_trait]
impl MemoryStore for EmbeddedSqliteMemoryStore {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        let palace_id =
            require_non_empty(&entry.palace_id, "MemoryEntry.palace_id cannot be empty")?;
        let content = require_non_empty(&entry.content, "Memory content cannot be empty")?;
        let now = now_iso();
        let saved = MemoryEntry {
            id: id_or_new(&entry.id, ""),
            palace_id: palace_id.to_string(),
            room: opt_trimmed(Some(&entry.room))
                .unwrap_or(DEFAULT_ROOM)
                .to_string(),
            content: content.to_string(),
            source: entry.source,
            conversation_id: opt_trimmed(entry.conversation_id.as_deref()).map(str::to_owned),
            message_id: opt_trimmed(entry.message_id.as_deref()).map(str::to_owned),
            created_at: ts_or_now(&entry.created_at, &now),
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
        let (palace_id, query, room) = (
            palace_id.to_owned(),
            query.to_owned(),
            room.map(str::to_owned),
        );
        self.on_blocking_worker(move |store| {
            let Some(conn_arc) = store.existing_connection(&palace_id)? else {
                return Ok(Vec::new());
            };
            let conn = lock_palace_conn(&conn_arc)?;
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
        let (palace_id, room, query) = (
            palace_id.to_owned(),
            room.map(str::to_owned),
            query.map(str::to_owned),
        );
        self.on_blocking_worker(move |store| {
            store.list_blocking(&palace_id, room.as_deref(), query.as_deref(), limit)
        })
        .await
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let (palace_id, entry_id) = (palace_id.to_owned(), entry_id.to_owned());
        self.on_blocking_worker(move |store| store.delete_blocking(&palace_id, &entry_id))
            .await
    }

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
        let mut imported = 0_usize;
        for item in entries.iter().filter(|e| !e.content.trim().is_empty()) {
            let mut normalized = item.clone();
            normalized.palace_id = palace_id.to_string();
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
        Ok(self
            .backend_for_palace(palace_id)?
            .get_api_key()?
            .filter(|k| !k.trim().is_empty())
            .map(Secret::new))
    }

    pub fn set_api_key(&self, palace_id: &str, key: &str) -> AppResult<()> {
        let (backend, trimmed) = (self.backend_for_palace(palace_id)?, key.trim());
        if trimmed.is_empty() {
            backend.delete_api_key()
        } else {
            backend.set_api_key(trimmed)
        }
    }

    pub fn delete_api_key(&self, palace_id: &str) -> AppResult<()> {
        self.backend_for_palace(palace_id)?.delete_api_key()
    }
}
