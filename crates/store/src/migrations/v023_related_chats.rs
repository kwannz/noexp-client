use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "ALTER TABLE conversations ADD COLUMN parent_conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL;
         ALTER TABLE conversations ADD COLUMN fork_message_id TEXT;
         ALTER TABLE conversations ADD COLUMN context_end_message_id TEXT;
         ALTER TABLE conversations ADD COLUMN workspace_owner_id TEXT REFERENCES conversations(id) ON DELETE RESTRICT;
         CREATE INDEX conversations_parent ON conversations(parent_conversation_id);
         CREATE INDEX conversations_workspace_owner ON conversations(workspace_owner_id);",
    ).db()
}
