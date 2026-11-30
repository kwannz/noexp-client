use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS run_trace (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL,
            parent_run_id TEXT,
            conversation_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            ts TEXT NOT NULL,
            phase TEXT NOT NULL,
            turn INTEGER NOT NULL DEFAULT 0,
            attempt INTEGER NOT NULL DEFAULT 0,
            step INTEGER NOT NULL DEFAULT 0,
            role TEXT,
            event TEXT NOT NULL,
            error_code TEXT,
            summary TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_run_trace_run_id
            ON run_trace(run_id, seq);

        CREATE INDEX IF NOT EXISTS idx_run_trace_conversation_id
            ON run_trace(conversation_id, id DESC);

        CREATE INDEX IF NOT EXISTS idx_run_trace_ts
            ON run_trace(ts);
        ",
    )
    .db()?;
    Ok(())
}
