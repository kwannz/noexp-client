//! SQLite persistence for Plan-First workflow states (`workflow_states`).

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};

use crate::skills::parse_str_list;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, WorkflowPlanStep, WorkflowStage, WorkflowState};

fn workflow_stage_str(stage: WorkflowStage) -> &'static str {
    match stage {
        WorkflowStage::Plan => "plan",
        WorkflowStage::AwaitingApproval => "awaiting_approval",
        WorkflowStage::Execute => "execute",
        WorkflowStage::Verify => "verify",
        WorkflowStage::Completed => "completed",
        WorkflowStage::Cancelled => "cancelled",
    }
}

fn parse_workflow_stage(raw: &str) -> WorkflowStage {
    match raw.trim().to_ascii_lowercase().as_str() {
        "awaiting_approval" => WorkflowStage::AwaitingApproval,
        "execute" => WorkflowStage::Execute,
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
    let steps: Vec<WorkflowPlanStep> = match serde_json::from_str(&steps_raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            tracing::warn!(code = "STO-030", error = %err, "Failed to parse workflow_states.steps_json");
            Vec::new()
        }
    };
    Ok(WorkflowState {
        conversation_id: row.get(0)?,
        stage: parse_workflow_stage(&stage_raw),
        summary: row.get(2)?,
        steps,
        verification: parse_str_list(&verification_raw, "workflow_states.verification_json"),
        open_questions: parse_str_list(&open_questions_raw, "workflow_states.open_questions_json"),
        grounding_warnings: parse_str_list(&warnings_raw, "workflow_states.grounding_warnings_json"),
        read_files: parse_str_list(&read_raw, "workflow_states.read_files_json"),
        verified_commands: parse_str_list(&cmds_raw, "workflow_states.verified_commands_json"),
        updated_at: row.get(7)?,
    })
}
