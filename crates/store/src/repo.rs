//! 职责：提供 `SqliteStore` 通用强类型 CRUD 描述符 `SqliteRepo<T>`、行解码扩展 `RowExt` 与事务/查询辅助函数。
//! 边界与依赖：位于 `crates/store` 内部，仅依赖 `rusqlite`、`chrono`、`uuid` 与 `kernel`。
//! 核心不变量/约束：统一 `AppError::Storage` / `AppError::NotFound` 错误映射，消除手写 `prepare`/`query_map`/中间元组样板且保持 SQL 语义完全等价。

use chrono::Utc;
use kernel::{AppError, AppResult};
use rusqlite::types::FromSql;
use rusqlite::{params, Connection, Params, Row, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;

pub(crate) trait RowExt {
    fn col<T: FromSql>(&self, idx: usize) -> AppResult<T>;
    fn bool_col(&self, idx: usize) -> AppResult<bool>;
    fn u32_col(&self, idx: usize) -> AppResult<u32>;
    fn opt_u32_col(&self, idx: usize) -> AppResult<Option<u32>>;
}

impl RowExt for Row<'_> {
    fn col<T: FromSql>(&self, idx: usize) -> AppResult<T> {
        self.get(idx).db()
    }
    fn bool_col(&self, idx: usize) -> AppResult<bool> {
        Ok(self.get::<_, i64>(idx).db()? != 0)
    }
    fn u32_col(&self, idx: usize) -> AppResult<u32> {
        Ok(u32::try_from(self.get::<_, i64>(idx).db()?.max(0)).unwrap_or(0))
    }
    fn opt_u32_col(&self, idx: usize) -> AppResult<Option<u32>> {
        Ok(self
            .get::<_, Option<i64>>(idx)
            .db()?
            .and_then(|v| u32::try_from(v).ok()))
    }
}

pub(crate) fn query_vec<T, P: Params>(
    conn: &Connection,
    sql: &str,
    params: P,
    mut map: impl FnMut(&Row<'_>) -> AppResult<T>,
) -> AppResult<Vec<T>> {
    let mut stmt = conn.prepare(sql).db()?;
    let mut rows = stmt.query(params).db()?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().db()? {
        out.push(map(row)?);
    }
    Ok(out)
}

pub(crate) fn query_opt<T, P: Params>(
    conn: &Connection,
    sql: &str,
    params: P,
    map: impl FnOnce(&Row<'_>) -> AppResult<T>,
) -> AppResult<Option<T>> {
    let mut stmt = conn.prepare(sql).db()?;
    let mut rows = stmt.query(params).db()?;
    match rows.next().db()? {
        Some(row) => Ok(Some(map(row)?)),
        None => Ok(None),
    }
}

pub(crate) fn query_one<T, P: Params>(
    conn: &Connection,
    sql: &str,
    params: P,
    not_found: impl FnOnce() -> String,
    map: impl FnOnce(&Row<'_>) -> AppResult<T>,
) -> AppResult<T> {
    query_opt(conn, sql, params, map)?.ok_or_else(|| AppError::NotFound(not_found()))
}

pub(crate) fn exec_bool<P: Params>(conn: &Connection, sql: &str, params: P) -> AppResult<bool> {
    Ok(conn.execute(sql, params).db()? > 0)
}

pub(crate) fn exists_by_id(conn: &Connection, table: &str, pk: &str, id: &str) -> AppResult<bool> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {pk} = ?1)");
    conn.query_row(&sql, params![id], |r| r.get(0)).db()
}

pub(crate) fn require_non_empty<'a>(val: &'a str, msg: &str) -> AppResult<&'a str> {
    let t = val.trim();
    if t.is_empty() {
        return Err(AppError::InvalidInput(msg.to_string()));
    }
    Ok(t)
}

pub(crate) fn opt_trimmed(val: Option<&str>) -> Option<&str> {
    val.map(str::trim).filter(|s| !s.is_empty())
}

pub(crate) fn id_or_new(raw: &str, prefix: &str) -> String {
    let t = raw.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    if prefix.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        format!("{prefix}{}", Uuid::new_v4().simple())
    }
}

pub(crate) fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub(crate) fn ts_or_now(raw: &str, now: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        now.to_string()
    } else {
        raw.to_string()
    }
}

pub(crate) struct SqliteRepo<T> {
    pub table: &'static str,
    pub pk: &'static str,
    pub cols: &'static str,
    pub order_by: &'static str,
    pub label: &'static str,
    pub map: fn(&Row<'_>) -> AppResult<T>,
}

impl<T> SqliteRepo<T> {
    pub fn list(&self, conn: &Connection) -> AppResult<Vec<T>> {
        let sql = format!(
            "SELECT {} FROM {} ORDER BY {}",
            self.cols, self.table, self.order_by
        );
        query_vec(conn, &sql, [], self.map)
    }

    pub fn list_where<P: Params>(
        &self,
        conn: &Connection,
        clause: &str,
        params: P,
    ) -> AppResult<Vec<T>> {
        let sql = format!(
            "SELECT {} FROM {} WHERE {clause} ORDER BY {}",
            self.cols, self.table, self.order_by
        );
        query_vec(conn, &sql, params, self.map)
    }

    pub fn get_opt(&self, conn: &Connection, id: &str) -> AppResult<Option<T>> {
        let sql = format!(
            "SELECT {} FROM {} WHERE {} = ?1",
            self.cols, self.table, self.pk
        );
        query_opt(conn, &sql, params![id], self.map)
    }

    pub fn get(&self, conn: &Connection, id: &str) -> AppResult<T> {
        self.get_opt(conn, id)?
            .ok_or_else(|| AppError::NotFound(format!("{} not found: {id}", self.label)))
    }

    pub fn delete(&self, conn: &Connection, id: &str) -> AppResult<bool> {
        let sql = format!("DELETE FROM {} WHERE {} = ?1", self.table, self.pk);
        exec_bool(conn, &sql, params![id])
    }
}

impl SqliteStore {
    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        let conn = self.lock_conn()?;
        f(&conn)
    }

    pub(crate) fn with_read<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        let conn = self.lock_read_conn()?;
        f(&conn)
    }

    pub(crate) fn in_tx<T>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let out = f(&tx)?;
        tx.commit().db()?;
        Ok(out)
    }

    pub(crate) fn in_immediate_tx<T>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let out = f(&tx)?;
        tx.commit().db()?;
        Ok(out)
    }
}
