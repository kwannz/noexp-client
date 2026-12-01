use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

/// Migration v010 (Card 1.7 / M18 R5): durable `runs` lifecycle table for startup crash
/// recovery, in-progress tool tracking, and interrupted-run resume state.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS runs (
            run_id TEXT PRIMARY KEY,
            parent_run_id TEXT,
            conversation_id TEXT NOT NULL,
            assistant_message_id TEXT NOT NULL,
            model_id TEXT NOT NULL,
            phase TEXT NOT NULL,
            last_tool_name TEXT,
            last_tool_status TEXT,
            started_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            ended_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_runs_phase ON runs(phase);
        CREATE INDEX IF NOT EXISTS idx_runs_conv_phase ON runs(conversation_id, phase);",
    )
    .db()?;
    Ok(())
}
