use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    // The table's insertion order also drives the diagnostic timeline. Older producers
    // assigned their own sequences, including zero or duplicate values in the same run.
    tx.execute_batch(
        "WITH ordered AS MATERIALIZED (
             SELECT id, ROW_NUMBER() OVER (PARTITION BY run_id ORDER BY id) AS position
             FROM run_trace
         )
         UPDATE run_trace SET seq = ordered.position
         FROM ordered WHERE run_trace.id = ordered.id AND run_trace.seq <> ordered.position;
         DROP INDEX idx_run_trace_run_id;
         CREATE UNIQUE INDEX idx_run_trace_run_id ON run_trace(run_id, seq);",
    )
    .db()
}
