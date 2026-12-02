use kernel::AppResult;
use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;

/// CTX-DEAD-01 (ADR-018 defect #3): `conversations.rolling_summary` had no writer in the product,
/// so it is dropped. `compaction_segments.level` narrows to the single level `summary` (ADR-018):
/// `segment_summary` and `deep_summary` rows were both model summaries and are kept under it;
/// `tool_output_trim` rows never changed the original message, so deleting them returns that
/// message to context.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if table_has_column(tx, "conversations", "rolling_summary")? {
        tx.execute_batch("ALTER TABLE conversations DROP COLUMN rolling_summary;")
            .db()?;
    }
    let folded = tx
        .execute(
            "UPDATE compaction_segments SET level = 'summary' WHERE level IN ('segment_summary', 'deep_summary')",
            [],
        )
        .db()?;
    let dropped = tx
        .execute(
            "DELETE FROM compaction_segments WHERE level <> 'summary'",
            [],
        )
        .db()?;
    tx.execute_batch(
        "CREATE TABLE compaction_segments_v044 (
             id TEXT PRIMARY KEY,
             conversation_id TEXT NOT NULL,
             level TEXT NOT NULL CHECK (level = 'summary'),
             start_message_id TEXT NOT NULL,
             end_message_id TEXT NOT NULL,
             message_count INTEGER NOT NULL DEFAULT 0,
             original_tokens INTEGER NOT NULL DEFAULT 0,
             compacted_tokens INTEGER NOT NULL DEFAULT 0,
             saved_tokens INTEGER NOT NULL DEFAULT 0,
             summary_text TEXT NOT NULL,
             restored INTEGER NOT NULL DEFAULT 0,
             created_at TEXT NOT NULL
         );
         INSERT INTO compaction_segments_v044
             SELECT id, conversation_id, level, start_message_id, end_message_id, message_count,
                    original_tokens, compacted_tokens, saved_tokens, summary_text, restored, created_at
             FROM compaction_segments;
         DROP TABLE compaction_segments;
         ALTER TABLE compaction_segments_v044 RENAME TO compaction_segments;
         CREATE INDEX IF NOT EXISTS idx_compaction_segments_conv
             ON compaction_segments(conversation_id, created_at);",
    )
    .db()?;
    // Only an upgraded profile with old rows has something to report; a fresh profile stays
    // quiet so the server's first stdout line is still its address banner.
    if folded > 0 || dropped > 0 {
        tracing::info!(
            target: "noexp::migrations",
            summary_rows_kept = folded,
            tool_output_trim_rows_removed = dropped,
            "v044 dropped conversations.rolling_summary and narrowed compaction_segments.level"
        );
    }
    Ok(())
}
