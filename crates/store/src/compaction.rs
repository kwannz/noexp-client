use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, CompactionLevel, CompactionSegment, ModelCalibration};

fn compaction_level_to_str(level: CompactionLevel) -> &'static str {
    match level {
        CompactionLevel::ToolOutputTrim => "tool_output_trim",
        CompactionLevel::SegmentSummary => "segment_summary",
        CompactionLevel::DeepSummary => "deep_summary",
    }
}

fn parse_compaction_level(raw: &str) -> AppResult<CompactionLevel> {
    match raw {
        "tool_output_trim" => Ok(CompactionLevel::ToolOutputTrim),
        "segment_summary" => Ok(CompactionLevel::SegmentSummary),
        "deep_summary" => Ok(CompactionLevel::DeepSummary),
        other => Err(AppError::Storage(format!(
            "Unknown compaction level: {other}"
        ))),
    }
}

struct RawCompactionSegmentRow {
    id: String,
    conversation_id: String,
    level: String,
    start_message_id: String,
    end_message_id: String,
    message_count: i64,
    original_tokens: i64,
    compacted_tokens: i64,
    saved_tokens: i64,
    summary_text: String,
    restored: i64,
    created_at: String,
}

fn row_to_raw_segment(row: &Row<'_>) -> rusqlite::Result<RawCompactionSegmentRow> {
    Ok(RawCompactionSegmentRow {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        level: row.get(2)?,
        start_message_id: row.get(3)?,
        end_message_id: row.get(4)?,
        message_count: row.get(5)?,
        original_tokens: row.get(6)?,
        compacted_tokens: row.get(7)?,
        saved_tokens: row.get(8)?,
        summary_text: row.get(9)?,
        restored: row.get(10)?,
        created_at: row.get(11)?,
    })
}

fn raw_to_segment(raw: RawCompactionSegmentRow) -> AppResult<CompactionSegment> {
    Ok(CompactionSegment {
        id: raw.id,
        conversation_id: raw.conversation_id,
        level: parse_compaction_level(&raw.level)?,
        start_message_id: raw.start_message_id,
        end_message_id: raw.end_message_id,
        message_count: raw.message_count.max(0) as u32,
        original_tokens: raw.original_tokens.max(0) as u32,
        compacted_tokens: raw.compacted_tokens.max(0) as u32,
        saved_tokens: raw.saved_tokens.max(0) as u32,
        summary_text: raw.summary_text,
        restored: raw.restored != 0,
        created_at: raw.created_at,
    })
}

impl SqliteStore {
    pub fn list_compaction_segments(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<CompactionSegment>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, conversation_id, level, start_message_id, end_message_id,
                        message_count, original_tokens, compacted_tokens, saved_tokens,
                        summary_text, restored, created_at
                 FROM compaction_segments
                 WHERE conversation_id = ?1
                 ORDER BY created_at ASC, rowid ASC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], row_to_raw_segment)
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(raw_to_segment(row.db()?)?);
        }
        Ok(out)
    }

    pub fn save_compaction_segment(
        &self,
        segment: &CompactionSegment,
    ) -> AppResult<CompactionSegment> {
        let id = if segment.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            segment.id.trim().to_string()
        };
        let created_at = if segment.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            segment.created_at.clone()
        };
        let saved_tokens = if segment.saved_tokens > 0 {
            segment.saved_tokens
        } else {
            segment
                .original_tokens
                .saturating_sub(segment.compacted_tokens)
        };
        let saved = CompactionSegment {
            id,
            conversation_id: segment.conversation_id.clone(),
            level: segment.level,
            start_message_id: segment.start_message_id.clone(),
            end_message_id: segment.end_message_id.clone(),
            message_count: segment.message_count,
            original_tokens: segment.original_tokens,
            compacted_tokens: segment.compacted_tokens,
            saved_tokens,
            summary_text: segment.summary_text.clone(),
            restored: segment.restored,
            created_at,
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO compaction_segments (
                id, conversation_id, level, start_message_id, end_message_id,
                message_count, original_tokens, compacted_tokens, saved_tokens,
                summary_text, restored, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                saved.id,
                saved.conversation_id,
                compaction_level_to_str(saved.level),
                saved.start_message_id,
                saved.end_message_id,
                i64::from(saved.message_count),
                i64::from(saved.original_tokens),
                i64::from(saved.compacted_tokens),
                i64::from(saved.saved_tokens),
                saved.summary_text,
                if saved.restored { 1_i64 } else { 0_i64 },
                saved.created_at,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn set_compaction_segment_restored(
        &self,
        conversation_id: &str,
        segment_id: &str,
        restored: bool,
    ) -> AppResult<CompactionSegment> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE compaction_segments
                 SET restored = ?1
                 WHERE id = ?2 AND conversation_id = ?3",
                params![
                    if restored { 1_i64 } else { 0_i64 },
                    segment_id,
                    conversation_id
                ],
            )
            .db()?;
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Compaction segment not found: {segment_id}"
            )));
        }
        let raw = conn
            .query_row(
                "SELECT id, conversation_id, level, start_message_id, end_message_id,
                        message_count, original_tokens, compacted_tokens, saved_tokens,
                        summary_text, restored, created_at
                 FROM compaction_segments
                 WHERE id = ?1 AND conversation_id = ?2",
                params![segment_id, conversation_id],
                row_to_raw_segment,
            )
            .db()?;
        raw_to_segment(raw)
    }

    pub fn get_model_calibration(&self, model_id: &str) -> AppResult<Option<ModelCalibration>> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT model_id, factor, sample_count, updated_at
             FROM model_calibration
             WHERE model_id = ?1",
            params![model_id],
            |row| {
                let samples: i64 = row.get(2)?;
                Ok(ModelCalibration {
                    model_id: row.get(0)?,
                    factor: row.get(1)?,
                    sample_count: samples.max(0) as u32,
                    updated_at: row.get(3)?,
                })
            },
        )
        .optional()
        .db()
    }

    pub fn upsert_model_calibration(
        &self,
        calibration: &ModelCalibration,
    ) -> AppResult<ModelCalibration> {
        let model_id = calibration.model_id.trim();
        if model_id.is_empty() {
            return Err(AppError::InvalidInput(
                "Model ID for calibration cannot be empty".to_string(),
            ));
        }
        let factor = if calibration.factor.is_finite() && calibration.factor > 0.0 {
            calibration.factor.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let saved = ModelCalibration {
            model_id: model_id.to_string(),
            factor,
            sample_count: calibration.sample_count,
            updated_at: if calibration.updated_at.trim().is_empty() {
                Utc::now().to_rfc3339()
            } else {
                calibration.updated_at.clone()
            },
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO model_calibration (model_id, factor, sample_count, updated_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                saved.model_id,
                saved.factor,
                i64::from(saved.sample_count),
                saved.updated_at,
            ],
        )
        .db()?;
        Ok(saved)
    }
}
