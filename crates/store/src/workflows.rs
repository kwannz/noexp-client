//! 职责：管理对话级计划优先工作流状态（`workflow_states`）与乐观并发阶段跃迁（`CREAO-12`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::json_column::decode_or` 与 `kernel::WorkflowState`。
//! 核心不变量/约束：`transition_reviewed_workflow` 必须原子比对 `stage` 与 `updated_at` 防并发双审批覆盖。

use kernel::{AppError, AppResult, WorkflowStage, WorkflowState};
use rusqlite::{params, Row};

use crate::json_column::decode_or;
use crate::repo::{now_iso, require_non_empty, RowExt, SqliteRepo};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const REPO: SqliteRepo<WorkflowState> = SqliteRepo {
    table: "workflow_states",
    pk: "conversation_id",
    cols: "conversation_id, stage, summary, steps_json, grounding_warnings_json, read_files_json, verified_commands_json, updated_at, verification_json, open_questions_json",
    order_by: "updated_at DESC",
    label: "Workflow state",
    map: map_workflow_state,
};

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

fn dec_vec<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    idx: usize,
    name: &str,
) -> AppResult<Vec<T>> {
    Ok(decode_or(&row.col::<String>(idx)?, name, Vec::new))
}

fn map_workflow_state(row: &Row<'_>) -> AppResult<WorkflowState> {
    Ok(WorkflowState {
        conversation_id: row.col(0)?,
        stage: parse_workflow_stage(&row.col::<String>(1)?),
        summary: row.col(2)?,
        steps: dec_vec(row, 3, "workflow_states.steps_json")?,
        grounding_warnings: dec_vec(row, 4, "workflow_states.grounding_warnings_json")?,
        read_files: dec_vec(row, 5, "workflow_states.read_files_json")?,
        verified_commands: dec_vec(row, 6, "workflow_states.verified_commands_json")?,
        updated_at: row.col(7)?,
        verification: dec_vec(row, 8, "workflow_states.verification_json")?,
        open_questions: dec_vec(row, 9, "workflow_states.open_questions_json")?,
    })
}

impl SqliteStore {
    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<Option<WorkflowState>> {
        self.with_conn(|c| REPO.get_opt(c, conversation_id))
    }

    pub fn transition_reviewed_workflow(
        &self,
        state: &WorkflowState,
        next: WorkflowStage,
    ) -> AppResult<WorkflowState> {
        let now = now_iso();
        let changed = self.with_conn(|c| {
            c.execute(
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
            .db()
        })?;
        if changed == 0 {
            return Err(AppError::InvalidInput(
                "This plan changed or was already started. Refresh it and review it again.".into(),
            ));
        }
        Ok(WorkflowState {
            stage: next,
            updated_at: now,
            ..state.clone()
        })
    }

    pub fn save_workflow_state(&self, state: &WorkflowState) -> AppResult<WorkflowState> {
        let conv_id = require_non_empty(
            &state.conversation_id,
            "WorkflowState conversation_id cannot be empty",
        )?;
        let now = now_iso();
        let js = |v: &dyn erased_json::JsonEnc| v.enc();
        let (steps, warn, read, cmds, ver, oq) = (
            js(&state.steps)?,
            js(&state.grounding_warnings)?,
            js(&state.read_files)?,
            js(&state.verified_commands)?,
            js(&state.verification)?,
            js(&state.open_questions)?,
        );
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO workflow_states (
                    conversation_id, stage, summary, steps_json, grounding_warnings_json,
                    read_files_json, verified_commands_json, updated_at, verification_json, open_questions_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(conversation_id) DO UPDATE SET
                    stage = excluded.stage, summary = excluded.summary, steps_json = excluded.steps_json,
                    grounding_warnings_json = excluded.grounding_warnings_json, read_files_json = excluded.read_files_json,
                    verified_commands_json = excluded.verified_commands_json, updated_at = excluded.updated_at,
                    verification_json = excluded.verification_json, open_questions_json = excluded.open_questions_json",
                params![conv_id, workflow_stage_str(state.stage), state.summary, steps, warn, read, cmds, now, ver, oq],
            )
            .db()
        })?;
        Ok(WorkflowState {
            conversation_id: conv_id.to_string(),
            updated_at: now,
            ..state.clone()
        })
    }
}

mod erased_json {
    pub(super) trait JsonEnc {
        fn enc(&self) -> serde_json::Result<String>;
    }
    impl<T: serde::Serialize> JsonEnc for T {
        fn enc(&self) -> serde_json::Result<String> {
            serde_json::to_string(self)
        }
    }
}
