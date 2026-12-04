//! 职责：实现内嵌按宫殿物理隔离 SQLite 记忆库（`EmbeddedSqliteMemoryStore`，FTS5 `trigram` + `<3` 字回退 + 独立读写并发）与宫殿 `0600` 密钥库。
//! 边界与依赖：位于 `crates/store/src/memory`，复用 `crate::repo`、`crate::sqlite::ReadConnPool`、`crate::secrets::KeyringSecretStore` 与 `kernel::MemoryStore`。
//! 核心不变量/约束：每宫殿独占随机 UUID `.db`、独立写信号与只读池；删除对话仅级联清理 `auto_distill` 记忆。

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
    Row, Transaction, TransactionBehavior,
};
use uuid::Uuid;

use crate::conversations::fts5_trigram_phrase;
use crate::repo::{
    id_or_new, now_iso, opt_trimmed, query_vec, require_non_empty, str_enum, ts_or_now, RowExt,
};
use crate::secrets::KeyringSecretStore;
use crate::sqlite::ReadConnPool;
use crate::DbResultExt;

const DEFAULT_ROOM: &str = "general";
const ENTRY_COLS: &str =
    "id, palace_id, room, content, source, conversation_id, message_id, created_at";
const PALACE_READ_PRAGMAS: &str = "PRAGMA query_only = ON; PRAGMA busy_timeout = 5000; PRAGMA cache_size = -8000; PRAGMA mmap_size = 67108864; PRAGMA temp_store = MEMORY;";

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
        index
            .query_row(
                "SELECT storage_id FROM palace_files WHERE palace_id = ?1",
                params![palace_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .db()?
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
        let mut ids = Vec::new();
        for (pid, sid) in query_vec(
            &index,
            "SELECT palace_id, storage_id FROM palace_files",
            [],
            |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
        )? {
            let parsed = Uuid::parse_str(&sid)
                .map_err(|e| AppError::Storage(format!("Invalid palace storage ID: {e}")))?;
            if self.dir.join(format!("{parsed}.db")).exists() {
                ids.push(pid);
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

str_enum!(source_str, parse_source, MemorySource, default = MemorySource::ExplicitUser;
    MemorySource::AutoDistill => "auto_distill" => MemorySource::AutoDistill,
    MemorySource::ExplicitUser => "explicit_user" => MemorySource::ExplicitUser,
    MemorySource::ExplicitModel => "explicit_model" => MemorySource::ExplicitModel,
    MemorySource::ToolArtifact => "tool_artifact" => MemorySource::ToolArtifact,
);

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

fn normalize_entry(item: &MemoryEntry, palace_id: &str, content: &str, now: &str) -> MemoryEntry {
    MemoryEntry {
        id: id_or_new(&item.id, ""),
        palace_id: palace_id.to_string(),
        room: opt_trimmed(Some(&item.room))
            .unwrap_or(DEFAULT_ROOM)
            .to_string(),
        content: content.to_string(),
        source: item.source,
        conversation_id: opt_trimmed(item.conversation_id.as_deref()).map(str::to_owned),
        message_id: opt_trimmed(item.message_id.as_deref()).map(str::to_owned),
        created_at: ts_or_now(&item.created_at, now),
    }
}

fn build_trigram_fts_query(raw: &str) -> (Option<String>, Vec<String>) {
    if raw.contains('\0') {
        return (None, vec![raw.to_lowercase()]);
    }
    let (mut fts_terms, mut short_terms) = (Vec::new(), Vec::new());
    for part in raw.split_whitespace() {
        let clean = part.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '%');
        let tok = if clean.is_empty() { part } else { clean };
        if tok.is_empty() {
            continue;
        }
        let low = tok.to_lowercase();
        if let Some(phrase) = fts5_trigram_phrase(&low) {
            fts_terms.push(phrase);
        } else {
            short_terms.push(low);
        }
    }
    (
        (!fts_terms.is_empty()).then(|| fts_terms.join(" OR ")),
        short_terms,
    )
}

struct PalaceHandle {
    writer: Mutex<Connection>,
    rw_gate: Arc<tokio::sync::RwLock<()>>,
    readers: ReadConnPool,
}

impl PalaceHandle {
    fn open(path: &Path, create: bool) -> AppResult<Self> {
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let conn = Connection::open_with_flags(path, flags).db()?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000; PRAGMA cache_size = -8000; PRAGMA mmap_size = 67108864; PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS memories (id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL, content TEXT NOT NULL, source TEXT NOT NULL, conversation_id TEXT, message_id TEXT, created_at TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS idx_memories_room ON memories(room);
             CREATE INDEX IF NOT EXISTS idx_memories_conv_source ON memories(conversation_id, source);
             CREATE INDEX IF NOT EXISTS idx_memories_created_at ON memories(created_at DESC);",
        )
        .db()?;
        let fts_sql: Option<String> = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'memories_fts'",
                [],
                |r| r.get(0),
            )
            .optional()
            .db()?;
        if !fts_sql
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains("trigram"))
        {
            conn.execute_batch(
                "DROP TABLE IF EXISTS memories_fts;
                 CREATE VIRTUAL TABLE memories_fts USING fts5(id UNINDEXED, room, content, tokenize = 'trigram');
                 INSERT INTO memories_fts (rowid, id, room, content) SELECT rowid, id, room, content FROM memories;",
            )
            .db()?;
        }
        Ok(Self {
            writer: Mutex::new(conn),
            rw_gate: Arc::new(tokio::sync::RwLock::new(())),
            readers: ReadConnPool::open_with_pragmas(path, 4, PALACE_READ_PRAGMAS)?,
        })
    }

    fn lock_writer(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.writer
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))
    }
}

#[derive(Clone)]
pub struct EmbeddedSqliteMemoryStore {
    files: Arc<PalaceFiles>,
    index_gate: Arc<tokio::sync::Mutex<()>>,
    palaces: Arc<Mutex<HashMap<PathBuf, Arc<PalaceHandle>>>>,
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
            index_gate: Arc::new(tokio::sync::Mutex::new(())),
            palaces: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn palace_db_path(&self, palace_id: &str) -> AppResult<PathBuf> {
        self.files.path_for(palace_id)
    }

    pub fn remove_palace_db(&self, palace_id: &str) -> AppResult<bool> {
        let Some(path) = self.files.existing_path(palace_id)? else {
            return Ok(false);
        };
        self.palaces
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?
            .remove(&path);
        let mut removed = false;
        for cand in [
            path.clone(),
            PathBuf::from(format!("{}-wal", path.display())),
            PathBuf::from(format!("{}-shm", path.display())),
        ] {
            if cand.exists() {
                fs::remove_file(&cand).map_err(|e| {
                    AppError::Storage(format!(
                        "Failed to delete palace file '{}': {e}",
                        cand.display()
                    ))
                })?;
                removed |= cand == path;
            }
        }
        Ok(removed)
    }

    fn handle_at(&self, path: &Path, create: bool) -> AppResult<Arc<PalaceHandle>> {
        let mut map = self
            .palaces
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?;
        if let Some(existing) = map.get(path) {
            return Ok(Arc::clone(existing));
        }
        let handle = Arc::new(PalaceHandle::open(path, create)?);
        map.insert(path.to_owned(), Arc::clone(&handle));
        Ok(handle)
    }

    async fn resolve_handle(
        &self,
        palace_id: &str,
        create: bool,
    ) -> AppResult<Option<Arc<PalaceHandle>>> {
        let idx_guard = Arc::clone(&self.index_gate).lock_owned().await;
        let (store, pid) = (self.clone(), palace_id.to_owned());
        tokio::task::spawn_blocking(move || {
            let res = if create {
                let path = store.palace_db_path(&pid)?;
                store.handle_at(&path, true).map(Some)
            } else {
                match store.files.existing_path(&pid)?.filter(|p| p.exists()) {
                    Some(path) => store.handle_at(&path, false).map(Some),
                    None => Ok(None),
                }
            };
            drop(idx_guard);
            res
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory handle failed: {err}")))?
    }

    async fn with_palace_read<T, F>(&self, palace_id: &str, op: F) -> AppResult<Option<T>>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> AppResult<T> + Send + 'static,
    {
        let Some(handle) = self.resolve_handle(palace_id, false).await? else {
            return Ok(None);
        };
        let r_guard = Arc::clone(&handle.rw_gate).read_owned().await;
        tokio::task::spawn_blocking(move || {
            let conn = handle.readers.acquire()?;
            let res = op(conn.conn());
            drop(r_guard);
            res.map(Some)
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory read failed: {err}")))?
    }

    async fn with_palace_write<T, F>(
        &self,
        palace_id: &str,
        create: bool,
        op: F,
    ) -> AppResult<Option<T>>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let Some(handle) = self.resolve_handle(palace_id, create).await? else {
            return Ok(None);
        };
        let w_guard = Arc::clone(&handle.rw_gate).write_owned().await;
        tokio::task::spawn_blocking(move || {
            let mut conn = handle.lock_writer()?;
            let res = op(&mut conn);
            drop(w_guard);
            res.map(Some)
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory write failed: {err}")))?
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
        let (fts_query, short_terms) = build_trigram_fts_query(clean_query);
        if let Some(fts_q) = fts_query {
            for (entry, bm25_val) in query_vec(
                conn,
                "SELECT m.id, m.palace_id, m.room, m.content, m.source, m.conversation_id, m.message_id, m.created_at, bm25(memories_fts) AS rank_score
                 FROM memories_fts JOIN memories m ON m.rowid = memories_fts.rowid
                 WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.room = ?2) ORDER BY rank_score ASC LIMIT ?3",
                params![fts_q, clean_room, limit as i64],
                |r| Ok((map_entry(r)?, r.col::<f64>(8)?)),
            )? {
                if seen.insert(entry.id.clone()) {
                    hits.push(MemorySearchHit {
                        tokens: estimate_tokens(&entry.content) as usize,
                        score: 1.0_f32 / (1.0_f32 + (bm25_val.abs() as f32)),
                        entry,
                    });
                }
            }
        }
        for short_q in &short_terms {
            if hits.len() >= limit {
                break;
            }
            let sql = format!(
                "SELECT {ENTRY_COLS} FROM memories
                 WHERE (?1 IS NULL OR room = ?1) AND (instr(lower(content), ?2) > 0 OR instr(lower(room), ?2) > 0)
                 ORDER BY created_at DESC LIMIT ?3"
            );
            for entry in query_vec(
                conn,
                &sql,
                params![clean_room, short_q, (limit - hits.len()) as i64],
                map_entry,
            )? {
                if seen.insert(entry.id.clone()) {
                    hits.push(MemorySearchHit {
                        tokens: estimate_tokens(&entry.content) as usize,
                        score: 0.4,
                        entry,
                    });
                }
            }
        }
        Ok(hits)
    }

    fn upsert_entry_tx(tx: &Transaction<'_>, saved: &MemoryEntry) -> AppResult<()> {
        let rowid: i64 = tx
            .query_row(
                "INSERT INTO memories (id, palace_id, room, content, source, conversation_id, message_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    palace_id=excluded.palace_id, room=excluded.room, content=excluded.content,
                    source=excluded.source, conversation_id=excluded.conversation_id,
                    message_id=excluded.message_id, created_at=excluded.created_at
                 RETURNING rowid",
                params![saved.id, saved.palace_id, saved.room, saved.content, source_str(saved.source), saved.conversation_id, saved.message_id, saved.created_at],
                |r| r.get(0),
            )
            .db()?;
        tx.execute("DELETE FROM memories_fts WHERE rowid = ?1", params![rowid])
            .db()?;
        tx.execute(
            "INSERT INTO memories_fts (rowid, id, room, content) VALUES (?1, ?2, ?3, ?4)",
            params![rowid, saved.id, saved.room, saved.content],
        )
        .db()
        .map(|_| ())
    }

    fn list_conn(
        conn: &Connection,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (mut sql, mut binds) = (
            format!("SELECT {ENTRY_COLS} FROM memories WHERE 1 = 1"),
            Vec::<SqlVal>::new(),
        );
        if let Some(r) = opt_trimmed(room) {
            sql.push_str(" AND room = ?");
            binds.push(SqlVal::Text(r.to_string()));
        }
        if let Some(q) = opt_trimmed(query) {
            let q_low = q.to_lowercase();
            if let Some(phrase) = fts5_trigram_phrase(&q_low) {
                sql.push_str(
                    " AND rowid IN (SELECT rowid FROM memories_fts WHERE memories_fts MATCH ?)",
                );
                binds.push(SqlVal::Text(phrase));
            }
            sql.push_str(" AND (instr(lower(content), ?) > 0 OR instr(lower(room), ?) > 0)");
            binds.extend([SqlVal::Text(q_low.clone()), SqlVal::Text(q_low)]);
        }
        sql.push_str(" ORDER BY created_at DESC LIMIT ?");
        binds.push(SqlVal::Integer(limit as i64));
        query_vec(conn, &sql, params_from_iter(binds), map_entry)
    }
}

#[async_trait]
impl MemoryStore for EmbeddedSqliteMemoryStore {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        let pid = require_non_empty(&entry.palace_id, "MemoryEntry.palace_id cannot be empty")?;
        let content = require_non_empty(&entry.content, "Memory content cannot be empty")?;
        let saved = normalize_entry(entry, pid, content, &now_iso());
        let copy = saved.clone();
        self.with_palace_write(&saved.palace_id, true, move |conn| {
            let tx = conn.transaction().db()?;
            Self::upsert_entry_tx(&tx, &copy)?;
            tx.commit().db()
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
        let (q, rm) = (query.to_owned(), room.map(str::to_owned));
        Ok(self
            .with_palace_read(palace_id, move |conn| {
                Self::keyword_search_sync(conn, &q, rm.as_deref(), limit)
            })
            .await?
            .unwrap_or_else(Vec::new))
    }

    async fn list(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (rm, q) = (room.map(str::to_owned), query.map(str::to_owned));
        Ok(self
            .with_palace_read(palace_id, move |conn| {
                Self::list_conn(conn, rm.as_deref(), q.as_deref(), limit)
            })
            .await?
            .unwrap_or_else(Vec::new))
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let eid = entry_id.to_owned();
        Ok(self
            .with_palace_write(palace_id, false, move |conn| {
                let tx = conn.transaction().db()?;
                let rowid: Option<i64> = tx
                    .query_row(
                        "DELETE FROM memories WHERE id = ?1 RETURNING rowid",
                        params![eid],
                        |r| r.get(0),
                    )
                    .optional()
                    .db()?;
                if let Some(rid) = rowid {
                    tx.execute("DELETE FROM memories_fts WHERE rowid = ?1", params![rid])
                        .db()?;
                }
                tx.commit().db()?;
                Ok(rowid.is_some())
            })
            .await?
            .unwrap_or(false))
    }

    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let Some(conv_id) = opt_trimmed(Some(conversation_id)).map(str::to_owned) else {
            return Ok(0);
        };
        let idx_guard = Arc::clone(&self.index_gate).lock_owned().await;
        let files = Arc::clone(&self.files);
        let ids = tokio::task::spawn_blocking(move || {
            let res = files.existing_palace_ids();
            drop(idx_guard);
            res
        })
        .await
        .map_err(|err| AppError::Storage(format!("Embedded memory index list failed: {err}")))??;
        let mut total = 0_usize;
        for pid in ids {
            let cid = conv_id.clone();
            if let Some(n) = self
                .with_palace_write(&pid, false, move |conn| {
                    let tx = conn.transaction().db()?;
                    tx.execute(
                        "DELETE FROM memories_fts WHERE rowid IN (SELECT rowid FROM memories WHERE conversation_id = ?1 AND source = 'auto_distill')",
                        params![cid],
                    )
                    .db()?;
                    let deleted = tx
                        .execute(
                            "DELETE FROM memories WHERE conversation_id = ?1 AND source = 'auto_distill'",
                            params![cid],
                        )
                        .db()?;
                    tx.commit().db()?;
                    Ok(deleted)
                })
                .await?
            {
                total += n;
            }
        }
        Ok(total)
    }

    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> {
        self.list(palace_id, None, None, 100_000).await
    }

    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let pid = require_non_empty(palace_id, "Palace ID cannot be empty")?.to_string();
        let now = now_iso();
        let batch: Vec<MemoryEntry> = entries
            .iter()
            .filter_map(|e| {
                let c = e.content.trim();
                (!c.is_empty()).then(|| normalize_entry(e, &pid, c, &now))
            })
            .collect();
        if batch.is_empty() {
            return Ok(0);
        }
        let count = batch.len();
        self.with_palace_write(&pid, true, move |conn| {
            let tx = conn.transaction().db()?;
            for saved in &batch {
                Self::upsert_entry_tx(&tx, saved)?;
            }
            tx.commit().db()
        })
        .await?;
        Ok(count)
    }

    async fn rebuild_index(&self, palace_id: &str) -> AppResult<usize> {
        Ok(self
            .with_palace_write(palace_id, false, |conn| {
                let tx = conn.transaction().db()?;
                tx.execute("DELETE FROM memories_fts", []).db()?;
                let n = tx
                    .execute(
                        "INSERT INTO memories_fts (rowid, id, room, content) SELECT rowid, id, room, content FROM memories",
                        [],
                    )
                    .db()?;
                tx.commit().db()?;
                Ok(n)
            })
            .await?
            .unwrap_or(0))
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
