// 职责：管理单基线 SQLite Schema 初始化、确定性 `SchemaFingerprint` 校验与不兼容旧库的无损 `.bak.<ts>` 归档重建。
// 边界与依赖：仅依赖 `rusqlite`、`chrono` 与 `kernel`（复用 `kernel::sha256_hex`），向上供 `SqliteStore` 打开与校验调用。
// 核心不变量/约束：指纹仅由排序后的表、列、外键、索引及视图/触发器 DDL 决定（忽略 `sqlite_%` 内部表）；幂等重开零写操作；归档绝不越出 `db_path.parent()` 且绝不静默丢弃旧库数据。

mod baseline;

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::DbResultExt;
use kernel::{sha256_hex, AppError, AppResult};

pub const BASELINE_SCHEMA_VERSION: u32 = 1;

/// Deterministic SHA-256 fingerprint over sorted table, column, foreign-key, index, view, and
/// trigger DDL metadata (`sqlite_%` internal objects excluded so `AUTOINCREMENT` writes into
/// `sqlite_sequence` never mutate a valid database's fingerprint).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaFingerprint(String);

impl SchemaFingerprint {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn canonical() -> &'static SchemaFingerprint {
        static CANONICAL: OnceLock<SchemaFingerprint> = OnceLock::new();
        CANONICAL.get_or_init(|| {
            let conn = Connection::open_in_memory()
                .expect("in-memory SQLite must open to compute canonical SchemaFingerprint");
            conn.execute_batch(baseline::BASELINE_DDL)
                .expect("canonical BASELINE_DDL must execute cleanly");
            Self::compute(&conn)
                .expect("canonical SchemaFingerprint computation must succeed on BASELINE_DDL")
        })
    }

    pub fn compute(conn: &Connection) -> AppResult<Self> {
        let mut transcript = String::with_capacity(8192);

        let tables: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT name, COALESCE(sql, '')
                     FROM sqlite_master
                     WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                     ORDER BY name ASC",
                )
                .db()?;
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .db()?;
            rows.collect::<Result<Vec<_>, _>>().db()?
        };

        for (table, create_sql) in &tables {
            let quoted_table = quote_ident(table);
            transcript.push_str("TABLE:");
            transcript.push_str(table);
            transcript.push('|');
            transcript.push_str(&normalize_sql(create_sql));
            transcript.push('\n');

            let mut col_stmt = conn
                .prepare(&format!("PRAGMA table_info({quoted_table})"))
                .db()?;
            let cols = col_stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .db()?;
            for col in cols {
                let (cid, name, col_type, notnull, dflt, pk) = col.db()?;
                transcript.push_str(&format!(
                    "COL:{table}:{cid}:{name}:{}:{notnull}:{}:{pk}\n",
                    col_type.trim().to_ascii_uppercase(),
                    dflt.as_deref()
                        .map(normalize_sql)
                        .unwrap_or_else(String::new)
                ));
            }

            let mut fk_stmt = conn
                .prepare(&format!("PRAGMA foreign_key_list({quoted_table})"))
                .db()?;
            let mut fks: Vec<String> = fk_stmt
                .query_map([], |row| {
                    let target: String = row.get(2)?;
                    let from: String = row.get(3)?;
                    let to: Option<String> = row.get(4)?;
                    let on_update: String = row.get(5)?;
                    let on_delete: String = row.get(6)?;
                    Ok(format!(
                        "FK:{table}:{from}->{target}({}):{}:{}\n",
                        to.as_deref().unwrap_or(""),
                        on_update.to_ascii_uppercase(),
                        on_delete.to_ascii_uppercase()
                    ))
                })
                .db()?
                .collect::<Result<Vec<_>, _>>()
                .db()?;
            fks.sort();
            for fk in fks {
                transcript.push_str(&fk);
            }

            let indexes: Vec<(String, String)> = {
                let mut idx_stmt = conn
                    .prepare(
                        "SELECT name, sql
                         FROM sqlite_master
                         WHERE type = 'index' AND tbl_name = ?1 AND sql IS NOT NULL
                         ORDER BY name ASC",
                    )
                    .db()?;
                let rows = idx_stmt
                    .query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))
                    .db()?;
                rows.collect::<Result<Vec<_>, _>>().db()?
            };
            for (idx_name, idx_sql) in indexes {
                let quoted_idx = quote_ident(&idx_name);
                let mut info_stmt = conn
                    .prepare(&format!("PRAGMA index_info({quoted_idx})"))
                    .db()?;
                let idx_cols: Vec<String> = info_stmt
                    .query_map([], |row| {
                        Ok(row.get::<_, Option<String>>(2)?.unwrap_or_else(String::new))
                    })
                    .db()?
                    .collect::<Result<Vec<_>, _>>()
                    .db()?;
                transcript.push_str(&format!(
                    "INDEX:{table}:{idx_name}:{}|{}:{}\n",
                    idx_cols.join(","),
                    idx_cols.len(),
                    normalize_sql(&idx_sql)
                ));
            }
        }

        let extras: Vec<(String, String, String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT type, name, tbl_name, COALESCE(sql, '')
                     FROM sqlite_master
                     WHERE type IN ('view', 'trigger') AND name NOT LIKE 'sqlite_%'
                     ORDER BY type ASC, name ASC",
                )
                .db()?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .db()?;
            rows.collect::<Result<Vec<_>, _>>().db()?
        };
        for (kind, name, tbl, sql) in extras {
            transcript.push_str(&format!(
                "EXTRA:{kind}:{name}:{tbl}:{}\n",
                normalize_sql(&sql)
            ));
        }

        Ok(Self(sha256_hex(transcript.as_bytes())))
    }
}

impl fmt::Display for SchemaFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Receipt emitted when an incompatible or drifted SQLite database is archived to `<db>.bak.<ts>`
/// before rebuilding the canonical baseline. Also serves as the Phase 3 conversation export hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyArchiveNotice {
    pub backup_path: PathBuf,
    pub actual_fingerprint: SchemaFingerprint,
    pub expected_fingerprint: SchemaFingerprint,
    pub legacy_conversation_count: usize,
}

pub(crate) fn is_empty_database(conn: &Connection) -> AppResult<bool> {
    let has_objects: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name NOT LIKE 'sqlite_%')",
            [],
            |row| row.get(0),
        )
        .db()?;
    Ok(!has_objects)
}

pub(crate) fn apply_baseline(conn: &mut Connection) -> AppResult<()> {
    let expected = SchemaFingerprint::canonical();
    let tx = conn.transaction().db()?;
    tx.execute_batch(baseline::BASELINE_DDL).db()?;
    tx.execute(
        "INSERT INTO schema_baseline (id, version, fingerprint, initialized_at)
         VALUES (1, ?1, ?2, ?3)",
        params![
            BASELINE_SCHEMA_VERSION,
            expected.as_str(),
            Utc::now().to_rfc3339()
        ],
    )
    .db()?;
    tx.commit().db()?;
    let actual = SchemaFingerprint::compute(conn)?;
    if actual != *expected {
        return Err(AppError::Storage(format!(
            "Canonical baseline fingerprint mismatch after initialization: expected {expected}, got {actual}"
        )));
    }
    Ok(())
}

pub(crate) fn ensure_canonical_in_place(conn: &mut Connection) -> AppResult<()> {
    if is_empty_database(conn)? {
        return apply_baseline(conn);
    }
    let expected = SchemaFingerprint::canonical();
    let actual = SchemaFingerprint::compute(conn)?;
    if actual != *expected || !recorded_baseline_matches(conn, expected)? {
        return Err(AppError::Storage(format!(
            "In-place SQLite schema fingerprint {actual} does not match canonical baseline {expected}"
        )));
    }
    Ok(())
}

/// Opens `path`, initializing the canonical baseline if empty, returning immediately with zero
/// schema writes if its `SchemaFingerprint` already matches the canonical baseline, or archiving
/// any incompatible/drifted database to `<db>.bak.<ts>` inside `path.parent()` before rebuilding.
pub(crate) fn open_or_archive_canonical(
    path: &Path,
) -> AppResult<(Connection, Option<LegacyArchiveNotice>)> {
    let mut conn = Connection::open(path).db()?;
    if is_empty_database(&conn)? {
        apply_baseline(&mut conn)?;
        return Ok((conn, None));
    }

    let expected = SchemaFingerprint::canonical().clone();
    let actual = SchemaFingerprint::compute(&conn)?;
    if actual == expected && recorded_baseline_matches(&conn, &expected)? {
        return Ok((conn, None));
    }

    let legacy_conversation_count = count_legacy_conversations(&conn)?;
    checkpoint_before_archive(&conn);
    drop(conn);

    let backup_path = archive_database_files(path)?;
    tracing::warn!(
        target: "noexp::migrations",
        code = "STO-044",
        db = %path.display(),
        backup = %backup_path.display(),
        actual_fingerprint = %actual.as_str(),
        expected_fingerprint = %expected.as_str(),
        legacy_conversations = legacy_conversation_count,
        "Incompatible SQLite schema archived to backup before initializing canonical baseline"
    );

    let mut fresh = Connection::open(path).db()?;
    apply_baseline(&mut fresh)?;
    let notice = LegacyArchiveNotice {
        backup_path,
        actual_fingerprint: actual,
        expected_fingerprint: expected,
        legacy_conversation_count,
    };
    Ok((fresh, Some(notice)))
}

fn recorded_baseline_matches(conn: &Connection, expected: &SchemaFingerprint) -> AppResult<bool> {
    let recorded: Option<(u32, String)> = conn
        .query_row(
            "SELECT version, fingerprint FROM schema_baseline WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .db()?;
    Ok(matches!(
        recorded,
        Some((version, fp)) if version == BASELINE_SCHEMA_VERSION && fp == expected.as_str()
    ))
}

fn count_legacy_conversations(conn: &Connection) -> AppResult<usize> {
    let has_conversations: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'conversations')",
            [],
            |row| row.get(0),
        )
        .db()?;
    if !has_conversations {
        return Ok(0);
    }
    match conn.query_row("SELECT COUNT(*) FROM conversations", [], |row| {
        row.get::<_, i64>(0)
    }) {
        Ok(count) => Ok(usize::try_from(count.max(0)).unwrap_or(0)),
        Err(err) => {
            tracing::debug!(
                target: "noexp::migrations",
                error = %err,
                "Could not count rows in legacy conversations table prior to archival"
            );
            Ok(0)
        }
    }
}

fn checkpoint_before_archive(conn: &Connection) {
    if let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        tracing::debug!(
            target: "noexp::migrations",
            error = %err,
            "WAL checkpoint prior to legacy database archival skipped"
        );
    }
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut raw = OsString::from(base.as_os_str());
    raw.push(suffix);
    PathBuf::from(raw)
}

fn next_available_backup_path(path: &Path) -> AppResult<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| AppError::InvalidInput("SQLite database path must name a file".into()))?
        .to_string_lossy();
    let ts_ms = Utc::now().timestamp_millis().max(0);
    let first = parent.join(format!("{file_name}.bak.{ts_ms}"));
    if !first.exists() {
        return Ok(first);
    }
    for seq in 1..=10_000_u32 {
        let candidate = parent.join(format!("{file_name}.bak.{ts_ms}-{seq}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(AppError::Storage(format!(
        "Exhausted backup filenames for '{}'",
        path.display()
    )))
}

fn archive_database_files(path: &Path) -> AppResult<PathBuf> {
    let backup_path = next_available_backup_path(path)?;
    fs::rename(path, &backup_path)?;

    let wal_path = sidecar_path(path, "-wal");
    if wal_path.exists() {
        let wal_len = fs::metadata(&wal_path)?.len();
        if wal_len > 0 {
            let backup_wal = sidecar_path(&backup_path, "-wal");
            fs::rename(&wal_path, backup_wal)?;
        } else {
            fs::remove_file(&wal_path)?;
        }
    }

    let shm_path = sidecar_path(path, "-shm");
    if shm_path.exists() {
        fs::remove_file(&shm_path)?;
    }

    Ok(backup_path)
}

fn quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn is_bare_sql_ident(ident: &str) -> bool {
    let mut bytes = ident.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Collapses ASCII whitespace outside single/double-quoted tokens, strips optional spaces around
/// `(`, `)`, `,`, and `;`, canonicalizes double-quoted bare SQLite identifiers (`"message_nodes"`
/// -> `MESSAGE_NODES`) so `ALTER TABLE ... RENAME` round-trips preserve the canonical fingerprint,
/// and preserves single-quoted string literals and non-bare quoted identifiers verbatim.
fn normalize_sql(sql: &str) -> String {
    let bytes = sql.trim().trim_end_matches(';').trim().as_bytes();
    let mut tokens: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if i + 1 < bytes.len() && bytes[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            if quote == b'"' && i - start >= 2 && bytes[i - 1] == b'"' {
                let unescaped = sql[start + 1..i - 1].replace("\"\"", "\"");
                if is_bare_sql_ident(&unescaped) {
                    tokens.push(unescaped.to_ascii_uppercase());
                    continue;
                }
            }
            tokens.push(sql[start..i].to_string());
            continue;
        }
        if matches!(b, b'(' | b')' | b',') {
            tokens.push((b as char).to_string());
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'\'' | b'"' | b'(' | b')' | b',')
        {
            i += 1;
        }
        tokens.push(sql[start..i].to_ascii_uppercase());
    }

    let mut out = String::with_capacity(sql.len());
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev = tokens[idx - 1].as_str();
            let no_space = prev == "(" || tok == ")" || tok == "," || tok == "(" && prev == "CHECK";
            if !no_space {
                out.push(' ');
            }
        }
        out.push_str(tok);
    }
    out
}

#[cfg(test)]
pub(crate) fn table_has_column(
    conn: &Connection,
    table: &str,
    column_name: &str,
) -> AppResult<bool> {
    let sql = format!("PRAGMA table_info({})", quote_ident(table));
    let mut stmt = conn.prepare(&sql).db()?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1)).db()?;
    for col in cols {
        if col.db()? == column_name {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
