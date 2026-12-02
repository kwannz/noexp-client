use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// GC-01: group members per conversation and the member that wrote each reply.
/// GC-02: each member's own memory palace.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE conversation_bots (
             conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
             id TEXT NOT NULL,
             name TEXT NOT NULL,
             model_id TEXT NOT NULL,
             role TEXT,
             reasoning_effort TEXT NOT NULL,
             position INTEGER NOT NULL,
             palace_id TEXT,
             PRIMARY KEY (conversation_id, id)
         );
         ALTER TABLE message_nodes ADD COLUMN bot_id TEXT;",
    )
    .db()
}
