//! GW-MODELS: the set of chat models the product accepts is the last successful live NOEXP
//! directory sync, never a static list. Before the first sync only `kernel::DEFAULT_MODEL_ID`
//! is accepted, and every other model is refused with an instruction to sync.
use chrono::Utc;
use kernel::{AppError, AppResult, ErrorClass};
use rusqlite::{params, Connection};

use crate::{DbResultExt, SqliteStore};

/// The model directory has not been synced on this device yet.
const NOT_SYNCED: &str = "MDL-001";
/// The last synced directory does not offer this chat model.
const NOT_OFFERED: &str = "MDL-002";

pub(crate) fn require_offered(conn: &Connection, model_id: &str) -> AppResult<()> {
    let id = model_id.trim();
    let synced: i64 = conn
        .query_row("SELECT COUNT(*) FROM model_directory", [], |row| row.get(0))
        .db()?;
    if synced == 0 {
        if id == kernel::DEFAULT_MODEL_ID {
            return Ok(());
        }
        return Err(AppError::coded(NOT_SYNCED, ErrorClass::UserFixable, format!(
            "Model {id} cannot be checked because the NOEXP model list has not been synced yet. \
             Test the connection or sync models in Settings → Gateway, then try again; nothing was saved."
        )));
    }
    let offered: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM model_directory WHERE model_id = ?1",
            [id],
            |row| row.get(0),
        )
        .db()?;
    if offered == 1 {
        return Ok(());
    }
    Err(AppError::coded(
        NOT_OFFERED,
        ErrorClass::UserFixable,
        format!(
            "Model {id} is not a chat model in the last synced NOEXP model list. \
         Choose a listed model or sync models in Settings → Gateway; nothing was saved."
        ),
    ))
}

impl SqliteStore {
    /// Replaces the synced directory with the chat models of a successful live sync.
    pub fn record_model_directory(&self, model_ids: &[String]) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        tx.execute("DELETE FROM model_directory", []).db()?;
        let now = Utc::now().to_rfc3339();
        for id in model_ids {
            tx.execute(
                "INSERT OR IGNORE INTO model_directory (model_id, synced_at) VALUES (?1, ?2)",
                params![id, now],
            )
            .db()?;
        }
        tx.commit().db()
    }

    pub fn require_offered_model(&self, model_id: &str) -> AppResult<()> {
        let conn = self.lock_read_conn()?;
        require_offered(&conn, model_id)
    }
}
