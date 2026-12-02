use kernel::{error::DRAFT_REVISION_CONFLICT, AppError, AppResult, ErrorClass, StoredChatDraft};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use crate::{DbResultExt, SqliteStore};

fn read_draft(conn: &Connection, conversation_id: &str) -> AppResult<StoredChatDraft> {
    conn.query_row(
        "SELECT COALESCE(d.text, ''), COALESCE(d.revision, 0)
         FROM conversations c LEFT JOIN conversation_drafts d ON d.conversation_id = c.id
         WHERE c.id = ?1",
        [conversation_id],
        |row| {
            Ok(StoredChatDraft {
                text: row.get(0)?,
                revision: row.get(1)?,
            })
        },
    )
    .optional()
    .db()?
    .ok_or_else(|| AppError::NotFound(format!("Conversation {conversation_id}")))
}

impl SqliteStore {
    pub(crate) fn conversation_draft(&self, conversation_id: &str) -> AppResult<StoredChatDraft> {
        let conn = self.lock_read_conn()?;
        read_draft(&conn, conversation_id)
    }

    pub fn save_conversation_draft(
        &self,
        conversation_id: &str,
        text: &str,
        expected_revision: u32,
    ) -> AppResult<StoredChatDraft> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let current = read_draft(&tx, conversation_id)?;
        if current.text == text {
            return Ok(current);
        }
        if current.revision != expected_revision {
            return Err(AppError::coded(
                DRAFT_REVISION_CONFLICT,
                ErrorClass::UserFixable,
                format!(
                    "Draft revision changed from {expected_revision} to {}.",
                    current.revision
                ),
            ));
        }
        let revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| AppError::Storage("Draft revision limit reached".into()))?;
        tx.execute(
            "INSERT INTO conversation_drafts (conversation_id, text, revision) VALUES (?1, ?2, ?3)
             ON CONFLICT(conversation_id) DO UPDATE SET text = excluded.text, revision = excluded.revision",
            params![conversation_id, text, revision],
        ).db()?;
        tx.commit().db()?;
        Ok(StoredChatDraft {
            text: text.to_owned(),
            revision,
        })
    }
}
