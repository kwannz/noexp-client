use crate::DbResultExt;
use kernel::{AppResult, DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID};
use rusqlite::{params, Transaction};

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch("ALTER TABLE global_config ADD COLUMN gateway_transport TEXT NOT NULL DEFAULT 'websocket' CHECK (gateway_transport IN ('websocket','http'));
        ALTER TABLE global_config ADD COLUMN gateway_migration_notice INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE global_config ADD COLUMN gateway_key_needs_replacement INTEGER NOT NULL DEFAULT 0;").db()?;
    tx.execute(
        "UPDATE global_config SET
        gateway_key_needs_replacement = RTRIM(TRIM(gateway_base_url), '/') <> ?1,
        gateway_migration_notice = RTRIM(TRIM(gateway_base_url), '/') <> ?1 OR default_model <> ?2
            OR COALESCE(auxiliary_model, ?2) <> ?2 OR COALESCE(commit_model, ?2) <> ?2
            OR EXISTS (SELECT 1 FROM conversations WHERE active_model <> ?2)
            OR EXISTS (SELECT 1 FROM scenario_presets WHERE default_model <> ?2),
        gateway_base_url = ?1, default_model = ?2, auxiliary_model = ?2, commit_model = ?2",
        params![DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID],
    )
    .db()?;
    tx.execute(
        "UPDATE conversations SET active_model = ?1 WHERE active_model <> ?1",
        [DEFAULT_MODEL_ID],
    )
    .db()?;
    tx.execute(
        "UPDATE scenario_presets SET default_model = ?1 WHERE default_model <> ?1",
        [DEFAULT_MODEL_ID],
    )
    .db()?;
    Ok(())
}
