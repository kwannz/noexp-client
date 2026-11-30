use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::secrets::{KeyringProvider, KeyringSecretStore, SecretBackend, KEYRING_SERVICE};
use crate::DbResultExt;
use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};

const RRF_K: f32 = 60.0;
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

/// Encodes a float32 embedding slice into little-endian bytes with zero `unsafe`.
pub fn encode_embedding_le(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for &val in vec {
        bytes.extend_from_slice(&val.to_le_bytes());
    }
    bytes
}

/// Decodes little-endian float32 embedding bytes with zero `unsafe`.
pub fn decode_embedding_le(bytes: &[u8]) -> AppResult<Vec<f32>> {
    if bytes.len() % 4 != 0 {
        return Err(AppError::Storage(format!(
            "Corrupt embedding blob length: {} bytes (must be multiple of 4)",
            bytes.len()
        )));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        let arr: [u8; 4] = [chunk[0], chunk[1], chunk[2], chunk[3]];
        out.push(f32::from_le_bytes(arr));
    }
    Ok(out)
}

/// Computes cosine similarity clamped to `[0.0, 1.0]`.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut norm_a = 0.0_f32;
    let mut norm_b = 0.0_f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom <= 1e-8 || !denom.is_finite() {
        0.0
    } else {
        (dot / denom).clamp(0.0, 1.0)
    }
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
             created_at TEXT NOT NULL,
             embedding BLOB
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
pub struct EmbeddedSqliteMemoryStore {
    palaces_dir: PathBuf,
    conns: Mutex<HashMap<String, Arc<Mutex<Connection>>>>,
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
            palaces_dir: dir,
            conns: Mutex::new(HashMap::new()),
        })
    }

    pub fn palace_db_path(&self, palace_id: &str) -> AppResult<PathBuf> {
        let stem = sanitize_palace_file_stem(palace_id)?;
        Ok(self.palaces_dir.join(format!("{stem}.db")))
    }

    pub fn remove_palace_db(&self, palace_id: &str) -> AppResult<bool> {
        let path = self.palace_db_path(palace_id)?;
        {
            let mut map = self
                .conns
                .lock()
                .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?;
            map.remove(palace_id);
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

    fn open_palace_conn(&self, palace_id: &str) -> AppResult<Arc<Mutex<Connection>>> {
        let path = self.palace_db_path(palace_id)?;
        let mut map = self
            .conns
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace map lock poisoned: {e}")))?;
        if let Some(existing) = map.get(palace_id) {
            return Ok(Arc::clone(existing));
        }
        let conn = Connection::open(&path).db()?;
        init_palace_schema(&conn)?;
        let shared = Arc::new(Mutex::new(conn));
        map.insert(palace_id.to_string(), Arc::clone(&shared));
        Ok(shared)
    }

    fn discover_all_palace_db_paths(&self) -> AppResult<Vec<PathBuf>> {
        let mut paths = Vec::new();
        if !self.palaces_dir.exists() {
            return Ok(paths);
        }
        let entries = fs::read_dir(&self.palaces_dir).map_err(|e| {
            AppError::Storage(format!(
                "Failed to read palaces directory '{}': {e}",
                self.palaces_dir.display()
            ))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| AppError::Storage(e.to_string()))?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("db") {
                paths.push(path);
            }
        }
        Ok(paths)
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
                        m.conversation_id, m.message_id, m.created_at, m.embedding,
                        bm25(memories_fts) AS rank_score
                 FROM memories_fts
                 JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1 AND m.room = ?2
                 ORDER BY rank_score ASC
                 LIMIT ?3"
            } else {
                "SELECT m.id, m.palace_id, m.room, m.content, m.source,
                        m.conversation_id, m.message_id, m.created_at, m.embedding,
                        bm25(memories_fts) AS rank_score
                 FROM memories_fts
                 JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1
                 ORDER BY rank_score ASC
                 LIMIT ?2"
            };
            let mut stmt = conn.prepare(sql).db()?;
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(MemoryEntry, Option<Vec<u8>>, f64)> {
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
                let emb: Option<Vec<u8>> = row.get(8)?;
                let bm25_val: f64 = row.get(9)?;
                Ok((entry, emb, bm25_val))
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
            for (entry, emb_bytes, bm25_val) in rows {
                if seen.insert(entry.id.clone()) {
                    let vec = match emb_bytes {
                        Some(ref b) if !b.is_empty() => decode_embedding_le(b)?,
                        _ => Vec::new(),
                    };
                    let tokens = estimate_tokens(&entry.content) as usize;
                    // BM25 in SQLite FTS5 is lower-is-better (often negative); invert into positive relevance
                    let score = 1.0_f32 / (1.0_f32 + (bm25_val.abs() as f32));
                    hits.push(MemorySearchHit {
                        entry,
                        score,
                        tokens,
                        vec,
                    });
                }
            }
        }

        // 2. CJK / substring fallback when FTS5 unicode61 token boundaries do not split CJK phrases
        if hits.len() < limit {
            let remaining = limit - hits.len();
            let like_pattern = format!("%{}%", clean_query);
            let sql = if clean_room.is_some() {
                "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
                 FROM memories
                 WHERE room = ?1 AND (content LIKE ?2 OR room LIKE ?2)
                 ORDER BY created_at DESC
                 LIMIT ?3"
            } else {
                "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
                 FROM memories
                 WHERE content LIKE ?1 OR room LIKE ?1
                 ORDER BY created_at DESC
                 LIMIT ?2"
            };
            let mut stmt = conn.prepare(sql).db()?;
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(MemoryEntry, Option<Vec<u8>>)> {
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
                let emb: Option<Vec<u8>> = row.get(8)?;
                Ok((entry, emb))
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
            for (entry, emb_bytes) in rows {
                if seen.insert(entry.id.clone()) {
                    let vec = match emb_bytes {
                        Some(ref b) if !b.is_empty() => decode_embedding_le(b)?,
                        _ => Vec::new(),
                    };
                    let tokens = estimate_tokens(&entry.content) as usize;
                    hits.push(MemorySearchHit {
                        entry,
                        score: 0.4,
                        tokens,
                        vec,
                    });
                }
            }
        }

        Ok(hits)
    }

    fn vector_search_sync(
        conn: &Connection,
        query_vec: &[f32],
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        if query_vec.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let clean_room = room.map(str::trim).filter(|r| !r.is_empty());
        let sql = if clean_room.is_some() {
            "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
             FROM memories
             WHERE embedding IS NOT NULL AND length(embedding) > 0 AND room = ?1"
        } else {
            "SELECT id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
             FROM memories
             WHERE embedding IS NOT NULL AND length(embedding) > 0"
        };
        let mut stmt = conn.prepare(sql).db()?;
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(MemoryEntry, Vec<u8>)> {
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
            let emb: Vec<u8> = row.get(8)?;
            Ok((entry, emb))
        };
        let rows = if let Some(r) = clean_room {
            stmt.query_map(params![r], map_row)
                .db()?
                .collect::<Result<Vec<_>, _>>()
                .db()?
        } else {
            stmt.query_map([], map_row)
                .db()?
                .collect::<Result<Vec<_>, _>>()
                .db()?
        };

        let mut scored = Vec::new();
        for (entry, emb_bytes) in rows {
            let vec = decode_embedding_le(&emb_bytes)?;
            let sim = cosine_similarity(query_vec, &vec);
            if sim > 0.0 {
                let tokens = estimate_tokens(&entry.content) as usize;
                scored.push(MemorySearchHit {
                    entry,
                    score: sim,
                    tokens,
                    vec,
                });
            }
        }
        scored.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        scored.truncate(limit);
        Ok(scored)
    }

    fn fuse_rrf_local(
        keyword_hits: Vec<MemorySearchHit>,
        vector_hits: Vec<MemorySearchHit>,
        limit: usize,
    ) -> Vec<MemorySearchHit> {
        if vector_hits.is_empty() {
            let mut out = keyword_hits;
            out.truncate(limit);
            return out;
        }
        if keyword_hits.is_empty() {
            let mut out = vector_hits;
            out.truncate(limit);
            return out;
        }
        let mut combined: HashMap<String, (MemorySearchHit, f32)> = HashMap::new();
        for list in [keyword_hits, vector_hits] {
            for (idx, hit) in list.into_iter().enumerate() {
                let contrib = 1.0_f32 / (RRF_K + (idx as f32) + 1.0_f32);
                combined
                    .entry(hit.entry.id.clone())
                    .and_modify(|(existing, total)| {
                        *total += contrib;
                        if existing.vec.is_empty() && !hit.vec.is_empty() {
                            existing.vec = hit.vec.clone();
                        }
                    })
                    .or_insert((hit, contrib));
            }
        }
        let mut ranked: Vec<MemorySearchHit> = combined
            .into_values()
            .map(|(mut hit, score)| {
                hit.score = score;
                hit
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        ranked.truncate(limit);
        ranked
    }
}

#[async_trait]
impl MemoryStore for EmbeddedSqliteMemoryStore {
    async fn save(
        &self,
        entry: &MemoryEntry,
        embedding: Option<&[f32]>,
    ) -> AppResult<MemoryEntry> {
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
        let emb_blob = embedding
            .filter(|v| !v.is_empty())
            .map(encode_embedding_le);

        let conn_arc = self.open_palace_conn(palace_id)?;
        let mut conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT OR REPLACE INTO memories (
                id, palace_id, room, content, source, conversation_id, message_id, created_at, embedding
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                saved.id,
                saved.palace_id,
                saved.room,
                saved.content,
                source_to_str(saved.source),
                saved.conversation_id,
                saved.message_id,
                saved.created_at,
                emb_blob,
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
        Ok(saved)
    }

    async fn search(
        &self,
        palace_id: &str,
        query: &str,
        query_vec: Option<&[f32]>,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let db_path = self.palace_db_path(palace_id)?;
        if !db_path.exists() {
            return Ok(Vec::new());
        }
        let conn_arc = self.open_palace_conn(palace_id)?;
        let conn = conn_arc
            .lock()
            .map_err(|e| AppError::Storage(format!("Palace DB lock poisoned: {e}")))?;
        let fetch_limit = limit.saturating_mul(2).max(limit);
        let keyword_hits = Self::keyword_search_sync(&conn, query, room, fetch_limit)?;
        let vector_hits = match query_vec {
            Some(v) if !v.is_empty() => Self::vector_search_sync(&conn, v, room, fetch_limit)?,
            _ => Vec::new(),
        };
        Ok(Self::fuse_rrf_local(keyword_hits, vector_hits, limit))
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
        let db_path = self.palace_db_path(palace_id)?;
        if !db_path.exists() {
            return Ok(Vec::new());
        }
        let conn_arc = self.open_palace_conn(palace_id)?;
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

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let db_path = self.palace_db_path(palace_id)?;
        if !db_path.exists() {
            return Ok(false);
        }
        let conn_arc = self.open_palace_conn(palace_id)?;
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
    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let conv_id = conversation_id.trim();
        if conv_id.is_empty() {
            return Ok(0);
        }
        let mut total_deleted = 0usize;
        let db_paths = self.discover_all_palace_db_paths()?;
        for path in db_paths {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let conn_arc = self.open_palace_conn(stem)?;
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
            let _saved = self.save(&normalized, None).await?;
            imported += 1;
        }
        Ok(imported)
    }

    async fn rebuild_index(&self, palace_id: &str) -> AppResult<usize> {
        let db_path = self.palace_db_path(palace_id)?;
        if !db_path.exists() {
            return Ok(0);
        }
        let conn_arc = self.open_palace_conn(palace_id)?;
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

/// Keychain-backed credential manager for external memory backends (Qdrant, Section 6.6).
/// Reuses `KeyringSecretStore` so API keys are never persisted in SQLite.
pub struct PalaceSecretStore {
    secrets_dir: PathBuf,
    provider: Option<Arc<dyn KeyringProvider>>,
}

impl PalaceSecretStore {
    pub fn new(secrets_dir: impl AsRef<Path>) -> Self {
        Self {
            secrets_dir: secrets_dir.as_ref().to_path_buf(),
            provider: None,
        }
    }

    pub fn with_provider(
        secrets_dir: impl AsRef<Path>,
        provider: Arc<dyn KeyringProvider>,
    ) -> Self {
        Self {
            secrets_dir: secrets_dir.as_ref().to_path_buf(),
            provider: Some(provider),
        }
    }

    fn backend_for_palace(&self, palace_id: &str) -> AppResult<KeyringSecretStore> {
        let stem = sanitize_palace_file_stem(palace_id)?;
        let account = format!("palace_api_key_{stem}");
        let fallback_path = self.secrets_dir.join(format!(".noexp_palace_{stem}.secret"));
        if let Some(ref provider) = self.provider {
            Ok(KeyringSecretStore::with_provider(
                KEYRING_SERVICE,
                account,
                fallback_path,
                Arc::clone(provider),
            ))
        } else {
            Ok(KeyringSecretStore::for_db_path(&fallback_path))
        }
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
