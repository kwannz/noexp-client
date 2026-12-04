//! 职责：实现内嵌按宫殿物理隔离 SQLite 记忆库（`EmbeddedSqliteMemoryStore`，含 FTS5 BM25 + CJK 回退检索）与外部宫殿 `0600` 密钥存储（`PalaceSecretStore`）。
//! 边界与依赖：位于 `crates/store/src/memory`，复用 `crate::repo`、`crate::secrets::KeyringSecretStore` 与 `kernel::MemoryStore`。
//! 核心不变量/约束：每个宫殿独占随机 UUID `.db` 文件；异步排队 `admission` 确保超时可取消；删除对话仅级联清理 `auto_distill` 记忆。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};
use rusqlite::{
    params, params_from_iter, types::Value as SqlVal, Connection, OpenFlags, OptionalExtension,
    Row, TransactionBehavior,
};
use uuid::Uuid;

use crate::repo::{
    exec_bool, id_or_new, now_iso, opt_trimmed, query_vec, require_non_empty, ts_or_now, RowExt,
};
use crate::secrets::KeyringSecretStore;
use crate::DbResultExt;

const DEFAULT_ROOM: &str = "general";
const ENTRY_COLS: &str =
    "id, palace_id, room, content, source, conversation_id, message_id, created_at";

struct PalaceFiles {
    dir: PathBuf,
    index: Mutex<Connection>,
}

impl PalaceFiles {
    fn open(dir: &Path) -> AppResult<Self> {
        let index = Connection::open(dir.join(".palace-files.sqlite3")).db()?;
        index
            .execute_batch("CREATE TABLE IF NOT EXISTS palace_files (palace_id TEXT PRIMARY KEY, storage_id TEXT UNIQUE NOT NULL);")
            .db()?;
        Ok(Self {
            dir: dir.to_path_buf(),
            index: Mutex::new(index),
        })
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.index
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace index lock poisoned: {e}")))
    }

    fn registered_path(&self, index: &Connection, palace_id: &str) -> AppResult<Option<PathBuf>> {
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput("Palace ID cannot be empty".into()));
        }
        let stored = index
            .query_row(
                "SELECT storage_id FROM palace_files WHERE palace_id = ?1",
                params![palace_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .db()?;
        stored
            .map(|raw| {
                let id = Uuid::parse_str(&raw)
                    .map_err(|e| AppError::Storage(format!("Invalid palace storage ID: {e}")))?;
                Ok(self.dir.join(format!("{id}.db")))
            })
            .transpose()
    }

    fn existing_path(&self, palace_id: &str) -> AppResult<Option<PathBuf>> {
        self.registered_path(&*self.lock()?, palace_id.trim())
    }

    fn path_for(&self, palace_id: &str) -> AppResult<PathBuf> {
        let palace_id = palace_id.trim();
        let mut index = self.lock()?;
        let tx = index
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let path = match self.registered_path(&tx, palace_id)? {
            Some(p) => p,
            None => {
                let id = Uuid::new_v4();
                let path = self.dir.join(format!("{id}.db"));
                if path.exists() {
                    return Err(AppError::Storage(
                        "Generated palace storage ID already exists".into(),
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

    fn existing_palace_ids(&self) -> AppResult<Vec<String>> {
        let index = self.lock()?;
        let rows = query_vec(
            &index,
            "SELECT palace_id, storage_id FROM palace_files",
            [],
            |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
        )?;
        let mut ids = Vec::new();
        for (palace_id, storage_id) in rows {
            let sid = Uuid::parse_str(&storage_id)
                .map_err(|e| AppError::Storage(format!("Invalid palace storage ID: {e}")))?;
            if self.dir.join(format!("{sid}.db")).exists() {
                ids.push(palace_id);
            }
        }
        Ok(ids)
    }
}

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
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS memories (id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL, content TEXT NOT NULL, source TEXT NOT NULL, conversation_id TEXT, message_id TEXT, created_at TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS idx_memories_room ON memories(room);
             CREATE INDEX IF NOT EXISTS idx_memories_conv_source ON memories(conversation_id, source);
             CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(id UNINDEXED, room, content, tokenize = 'unicode61');",
        )
        .db()?;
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
        let (clean_room, mut hits, mut seen) = (opt_trimmed(room), Vec::new(), HashSet::new());
        if let Some(fts_query) = build_fts5_match_query(clean_query) {
            for (entry, bm25_val) in query_vec(
                conn,
                "SELECT m.id, m.palace_id, m.room, m.content, m.source, m.conversation_id, m.message_id, m.created_at, bm25(memories_fts) AS rank_score
                 FROM memories_fts JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.room = ?2) ORDER BY rank_score ASC LIMIT ?3",
                params![fts_query, clean_room, limit as i64],
                |r| Ok((map_entry(r)?, r.col::<f64>(8)?)),
            )? {
                if seen.insert(entry.id.clone()) {
                    let tokens = estimate_tokens(&entry.content) as usize;
                    hits.push(MemorySearchHit {
                        entry,
                        score: 1.0_f32 / (1.0_f32 + (bm25_val.abs() as f32)),
                        tokens,
                    });
                }
            }
        }
        if hits.len() < limit {
            let (remaining, pat) = ((limit - hits.len()) as i64, format!("%{clean_query}%"));
            let sql = format!(
                "SELECT {ENTRY_COLS} FROM memories WHERE (?1 IS NULL OR room = ?1) AND (content LIKE ?2 OR room LIKE ?2) ORDER BY created_at DESC LIMIT ?3"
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
            "INSERT INTO memories (id, palace_id, room, content, source, conversation_id, message_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET palace_id=excluded.palace_id, room=excluded.room, content=excluded.content, source=excluded.source, conversation_id=excluded.conversation_id, message_id=excluded.message_id, created_at=excluded.created_at",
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
        let (mut sql, mut binds) = (
            format!("SELECT {ENTRY_COLS} FROM memories WHERE 1 = 1"),
            Vec::<SqlVal>::new(),
        );
        if let Some(r) = opt_trimmed(room) {
            sql.push_str(" AND room = ?");
            binds.push(SqlVal::Text(r.to_string()));
        }
        if let Some(q) = opt_trimmed(query) {
            sql.push_str(" AND (content LIKE ? OR room LIKE ?)");
            let pat = format!("%{q}%");
            binds.extend([SqlVal::Text(pat.clone()), SqlVal::Text(pat)]);
        }
        sql.push_str(" ORDER BY created_at DESC LIMIT ?");
        binds.push(SqlVal::Integer(limit as i64));
        query_vec(&conn, &sql, params_from_iter(binds), map_entry)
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
        let copy = saved.clone();
        self.on_blocking_worker(move |s| s.write_entry_blocking(&copy))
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
        let (pid, q, rm) = (
            palace_id.to_owned(),
            query.to_owned(),
            room.map(str::to_owned),
        );
        self.on_blocking_worker(move |s| {
            let Some(arc) = s.existing_connection(&pid)? else {
                return Ok(Vec::new());
            };
            let conn = lock_palace_conn(&arc)?;
            Self::keyword_search_sync(&conn, &q, rm.as_deref(), limit)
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
        let (pid, rm, q) = (
            palace_id.to_owned(),
            room.map(str::to_owned),
            query.map(str::to_owned),
        );
        self.on_blocking_worker(move |s| s.list_blocking(&pid, rm.as_deref(), q.as_deref(), limit))
            .await
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let (pid, eid) = (palace_id.to_owned(), entry_id.to_owned());
        self.on_blocking_worker(move |s| {
            let Some(arc) = s.existing_connection(&pid)? else {
                return Ok(false);
            };
            let mut conn = lock_palace_conn(&arc)?;
            let tx = conn.transaction().db()?;
            let deleted = exec_bool(&tx, "DELETE FROM memories WHERE id = ?1", params![eid])?;
            tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![eid])
                .db()?;
            tx.commit().db()?;
            Ok(deleted)
        })
        .await
    }

    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let cid = conversation_id.to_owned();
        self.on_blocking_worker(move |s| {
            let Some(conv_id) = opt_trimmed(Some(&cid)) else {
                return Ok(0);
            };
            let mut total = 0_usize;
            for pid in s.files.existing_palace_ids()? {
                let Some(arc) = s.existing_connection(&pid)? else {
                    continue;
                };
                let mut conn = lock_palace_conn(&arc)?;
                let tx = conn.transaction().db()?;
                let ids = query_vec(
                    &tx,
                    "SELECT id FROM memories WHERE conversation_id = ?1 AND source = 'auto_distill'",
                    params![conv_id],
                    |r| r.col::<String>(0),
                )?;
                for id in &ids {
                    tx.execute("DELETE FROM memories WHERE id = ?1", params![id]).db()?;
                    tx.execute("DELETE FROM memories_fts WHERE id = ?1", params![id]).db()?;
                }
                tx.commit().db()?;
                total += ids.len();
            }
            Ok(total)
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
        let pid = palace_id.to_owned();
        self.on_blocking_worker(move |s| {
            let Some(arc) = s.existing_connection(&pid)? else {
                return Ok(0);
            };
            let mut conn = lock_palace_conn(&arc)?;
            let tx = conn.transaction().db()?;
            tx.execute("DELETE FROM memories_fts", []).db()?;
            let n = tx
                .execute(
                    "INSERT INTO memories_fts (id, room, content) SELECT id, room, content FROM memories",
                    [],
                )
                .db()?;
            tx.commit().db()?;
            Ok(n)
        })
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
