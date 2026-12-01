use rusqlite::Transaction;

use crate::migrations::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

/// Stage 5A migration (v006):
/// 1. `palaces` table storing user-configured memory palaces (EmbeddedSqlite or Qdrant).
/// 2. `conversation_palace_mounts` linking conversations to mounted palaces.
/// 3. `conversation_site_permissions` storing per-conversation approved browser origins (6.7).
/// 4. `conversation_capabilities` storing per-conversation granted capabilities (6.4).
/// 5. `conversations.browser_profile_id` and `conversations.browser_control_state` columns (6.7).
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS palaces (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            backend TEXT NOT NULL DEFAULT 'embedded_sqlite',
            external_url TEXT,
            embedding_model TEXT NOT NULL DEFAULT 'text-embedding-3-small',
            embedding_dim INTEGER NOT NULL DEFAULT 1536,
            chunk_size INTEGER NOT NULL DEFAULT 800,
            chunk_overlap INTEGER NOT NULL DEFAULT 120,
            keyword_only INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS conversation_palace_mounts (
            conversation_id TEXT NOT NULL,
            palace_id TEXT NOT NULL,
            mounted_at TEXT NOT NULL,
            PRIMARY KEY (conversation_id, palace_id),
            FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE,
            FOREIGN KEY (palace_id) REFERENCES palaces(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS conversation_site_permissions (
            conversation_id TEXT NOT NULL,
            origin TEXT NOT NULL,
            granted_at TEXT NOT NULL,
            PRIMARY KEY (conversation_id, origin),
            FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS conversation_capabilities (
            conversation_id TEXT NOT NULL,
            capability TEXT NOT NULL,
            granted_at TEXT NOT NULL,
            PRIMARY KEY (conversation_id, capability),
            FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
        );
        ",
    )
    .db()?;

    if !table_has_column(tx, "conversations", "browser_profile_id")? {
        tx.execute(
            "ALTER TABLE conversations ADD COLUMN browser_profile_id TEXT",
            [],
        )
        .db()?;
    }

    if !table_has_column(tx, "conversations", "browser_control_state")? {
        tx.execute(
            "ALTER TABLE conversations ADD COLUMN browser_control_state TEXT NOT NULL DEFAULT 'idle'",
            [],
        )
        .db()?;
    }

    Ok(())
}
