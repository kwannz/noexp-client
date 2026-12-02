//! SQLite persistence for Plan-First workflow states (`workflow_states`).

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};

use crate::json_column::decode_or;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, WorkflowPlanStep, WorkflowStage, WorkflowState};

fn workflow_stage_str(stage: WorkflowStage) -> &'static str {
    match stage {
        WorkflowStage::Plan => "plan",
        WorkflowStage::AwaitingApproval => "awaiting_approval",
        WorkflowStage::Execute => "execute",
        WorkflowStage::Dispatched => "dispatched",
        WorkflowStage::Verify => "verify",
        WorkflowStage::Completed => "completed",
        WorkflowStage::Cancelled => "cancelled",
    }
}

fn parse_workflow_stage(raw: &str) -> WorkflowStage {
    match raw.trim().to_ascii_lowercase().as_str() {
        "awaiting_approval" => WorkflowStage::AwaitingApproval,
        "execute" => WorkflowStage::Execute,
        "dispatched" => WorkflowStage::Dispatched,
        "verify" => WorkflowStage::Verify,
        "completed" => WorkflowStage::Completed,
        "cancelled" => WorkflowStage::Cancelled,
        _ => WorkflowStage::Plan,
    }
}

impl SqliteStore {
    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<Option<WorkflowState>> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT conversation_id, stage, summary, steps_json, grounding_warnings_json,
                    read_files_json, verified_commands_json, updated_at,
                    verification_json, open_questions_json
             FROM workflow_states WHERE conversation_id = ?1",
            params![conversation_id],
            row_to_workflow_state,
        )
        .optional()
        .db()
    }

    /// CREAO-12: moves the plan to `next` only if it is still at the stage and revision the
    /// caller reviewed. Two simultaneous requests for the same revision: one wins, the other is
    /// refused.
    pub fn transition_reviewed_workflow(
        &self,
        state: &WorkflowState,
        next: WorkflowStage,
    ) -> AppResult<WorkflowState> {
        let now = Utc::now().to_rfc3339();
        let changed = self
            .lock_conn()?
            .execute(
                "UPDATE workflow_states SET stage = ?1, updated_at = ?2
                 WHERE conversation_id = ?3 AND stage = ?4 AND updated_at = ?5",
                params![
                    workflow_stage_str(next),
                    now,
                    state.conversation_id,
                    workflow_stage_str(state.stage),
                    state.updated_at
                ],
            )
            .db()?;
        if changed == 0 {
            return Err(AppError::InvalidInput(
                "This plan changed or was already started. Refresh it and review it again."
                    .to_string(),
            ));
        }
        Ok(WorkflowState {
            stage: next,
            updated_at: now,
            ..state.clone()
        })
    }

    /// CREAO-12: grounding evidence from a run. Writes only the evidence columns, so a copy of
    /// the plan read before the run never rewrites the stage, steps or revision reviewed since.
    pub fn save_workflow_evidence(&self, state: &WorkflowState) -> AppResult<()> {
        let conv_id = state.conversation_id.trim();
        if conv_id.is_empty() {
            return Err(AppError::InvalidInput(
                "WorkflowState conversation_id cannot be empty".to_string(),
            ));
        }
        let warnings_json = serde_json::to_string(&state.grounding_warnings)?;
        let read_files_json = serde_json::to_string(&state.read_files)?;
        let verified_cmds_json = serde_json::to_string(&state.verified_commands)?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO workflow_states (
                conversation_id, stage, summary, steps_json, grounding_warnings_json,
                read_files_json, verified_commands_json, updated_at,
                verification_json, open_questions_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(conversation_id) DO UPDATE SET
                grounding_warnings_json = excluded.grounding_warnings_json,
                read_files_json = excluded.read_files_json,
                verified_commands_json = excluded.verified_commands_json",
            params![
                conv_id,
                workflow_stage_str(state.stage),
                state.summary,
                serde_json::to_string(&state.steps)?,
                warnings_json,
                read_files_json,
                verified_cmds_json,
                Utc::now().to_rfc3339(),
                serde_json::to_string(&state.verification)?,
                serde_json::to_string(&state.open_questions)?,
            ],
        )
        .db()?;
        Ok(())
    }

    pub fn save_workflow_state(&self, state: &WorkflowState) -> AppResult<WorkflowState> {
        let conv_id = state.conversation_id.trim();
        if conv_id.is_empty() {
            return Err(AppError::InvalidInput(
                "WorkflowState conversation_id cannot be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let steps_json = serde_json::to_string(&state.steps)?;
        let warnings_json = serde_json::to_string(&state.grounding_warnings)?;
        let read_files_json = serde_json::to_string(&state.read_files)?;
        let verified_cmds_json = serde_json::to_string(&state.verified_commands)?;
        let verification_json = serde_json::to_string(&state.verification)?;
        let open_questions_json = serde_json::to_string(&state.open_questions)?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO workflow_states (
                conversation_id, stage, summary, steps_json, grounding_warnings_json,
                read_files_json, verified_commands_json, updated_at,
                verification_json, open_questions_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(conversation_id) DO UPDATE SET
                stage = excluded.stage,
                summary = excluded.summary,
                steps_json = excluded.steps_json,
                grounding_warnings_json = excluded.grounding_warnings_json,
                read_files_json = excluded.read_files_json,
                verified_commands_json = excluded.verified_commands_json,
                updated_at = excluded.updated_at,
                verification_json = excluded.verification_json,
                open_questions_json = excluded.open_questions_json",
            params![
                conv_id,
                workflow_stage_str(state.stage),
                state.summary,
                steps_json,
                warnings_json,
                read_files_json,
                verified_cmds_json,
                now,
                verification_json,
                open_questions_json,
            ],
        )
        .db()?;
        let mut saved = state.clone();
        saved.conversation_id = conv_id.to_string();
        saved.updated_at = now;
        Ok(saved)
    }
}

fn row_to_workflow_state(row: &Row<'_>) -> rusqlite::Result<WorkflowState> {
    let stage_raw: String = row.get(1)?;
    let steps_raw: String = row.get(3)?;
    let warnings_raw: String = row.get(4)?;
    let read_raw: String = row.get(5)?;
    let cmds_raw: String = row.get(6)?;
    let verification_raw: String = row.get(8)?;
    let open_questions_raw: String = row.get(9)?;
    let steps: Vec<WorkflowPlanStep> =
        decode_or(&steps_raw, "workflow_states.steps_json", Vec::new);
    Ok(WorkflowState {
        conversation_id: row.get(0)?,
        stage: parse_workflow_stage(&stage_raw),
        summary: row.get(2)?,
        steps,
        verification: decode_or(
            &verification_raw,
            "workflow_states.verification_json",
            Vec::new,
        ),
        open_questions: decode_or(
            &open_questions_raw,
            "workflow_states.open_questions_json",
            Vec::new,
        ),
        grounding_warnings: decode_or(
            &warnings_raw,
            "workflow_states.grounding_warnings_json",
            Vec::new,
        ),
        read_files: decode_or(&read_raw, "workflow_states.read_files_json", Vec::new),
        verified_commands: decode_or(
            &cmds_raw,
            "workflow_states.verified_commands_json",
            Vec::new,
        ),
        updated_at: row.get(7)?,
    })
}
