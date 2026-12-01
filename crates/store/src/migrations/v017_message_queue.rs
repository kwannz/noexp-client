//! Schema migration v017: R6 backend-persisted per-conversation message queue.

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS queued_messages (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            content TEXT NOT NULL,
            attachments_json TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL DEFAULT 'pending',
            dispatched_run_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_queued_messages_conv_status_created
            ON queued_messages(conversation_id, status, created_at);
        CREATE INDEX IF NOT EXISTS idx_queued_messages_dispatched_run
            ON queued_messages(dispatched_run_id);
        CREATE TABLE IF NOT EXISTS conversation_queue_state (
            conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
            paused INTEGER NOT NULL DEFAULT 0,
            pause_reason TEXT,
            updated_at TEXT NOT NULL
        );",
    )
    .db()?;
    Ok(())
}
