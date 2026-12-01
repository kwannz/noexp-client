//! Round 3 v0.4.0 SQLite persistence:
//! Per-conversation workspace/permission bindings, Git checkpoints, Plan-First workflow states,
//! and managed local terminal execution history.

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::stage8_state::parse_str_list;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, Conversation, GitCheckpoint, PermissionMode, TerminalExecResult,
    WorkflowPlanStep, WorkflowStage, WorkflowState,
};

pub(crate) fn permission_mode_str(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Plan => "plan",
        PermissionMode::Supervised => "supervised",
        PermissionMode::AutoEdit => "auto_edit",
        PermissionMode::Auto => "auto",
    }
}

pub(crate) fn parse_permission_mode(raw: &str) -> PermissionMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plan" => PermissionMode::Plan,
        "auto_edit" | "autoedit" => PermissionMode::AutoEdit,
        "auto" => PermissionMode::Auto,
        _ => PermissionMode::Supervised,
    }
}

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
    pub fn update_conversation_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
        worktree_path: Option<&str>,
        worktree_branch: Option<&str>,
    ) -> AppResult<Conversation> {
        let root = workspace_root.map(str::trim).filter(|s| !s.is_empty());
        let wt_path = worktree_path.map(str::trim).filter(|s| !s.is_empty());
        let wt_branch = worktree_branch.map(str::trim).filter(|s| !s.is_empty());
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE conversations
                 SET workspace_root = ?1, worktree_path = ?2, worktree_branch = ?3, updated_at = ?4
                 WHERE id = ?5",
                params![root, wt_path, wt_branch, now, conversation_id],
            )
            .db()?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn update_conversation_permission(
        &self,
        conversation_id: &str,
        mode: PermissionMode,
    ) -> AppResult<Conversation> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE conversations SET permission_mode = ?1, updated_at = ?2 WHERE id = ?3",
                params![permission_mode_str(mode), now, conversation_id],
            )
            .db()?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn list_git_checkpoints(&self, conversation_id: &str) -> AppResult<Vec<GitCheckpoint>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, conversation_id, label, snapshot_ref, files_changed, created_at
                 FROM git_checkpoints
                 WHERE conversation_id = ?1
                 ORDER BY created_at DESC, id DESC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], row_to_checkpoint)
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn save_git_checkpoint(&self, cp: &GitCheckpoint) -> AppResult<GitCheckpoint> {
        let conv_id = cp.conversation_id.trim();
        let snapshot_ref = cp.snapshot_ref.trim();
        if conv_id.is_empty() || snapshot_ref.is_empty() {
            return Err(AppError::InvalidInput(
                "Git checkpoint conversation_id and snapshot_ref cannot be empty".to_string(),
            ));
        }
        let id = if cp.id.trim().is_empty() {
            format!("cp-{}", Uuid::new_v4().simple())
        } else {
            cp.id.trim().to_string()
        };
        let label = if cp.label.trim().is_empty() {
            "Turn checkpoint".to_string()
        } else {
            cp.label.trim().to_string()
        };
        let created_at = if cp.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            cp.created_at.trim().to_string()
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO git_checkpoints (id, conversation_id, label, snapshot_ref, files_changed, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                snapshot_ref = excluded.snapshot_ref,
                files_changed = excluded.files_changed",
            params![
                id,
                conv_id,
                label,
                snapshot_ref,
                i64::from(cp.files_changed),
                created_at
            ],
        )
        .db()?;
        Ok(GitCheckpoint {
            id,
            conversation_id: conv_id.to_string(),
            label,
            snapshot_ref: snapshot_ref.to_string(),
            files_changed: cp.files_changed,
            created_at,
        })
    }

    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<Option<WorkflowState>> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT conversation_id, stage, summary, steps_json, grounding_warnings_json,
                    read_files_json, verified_commands_json, updated_at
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

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO workflow_states (
                conversation_id, stage, summary, steps_json, grounding_warnings_json,
                read_files_json, verified_commands_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(conversation_id) DO UPDATE SET
                stage = excluded.stage,
                summary = excluded.summary,
                steps_json = excluded.steps_json,
                grounding_warnings_json = excluded.grounding_warnings_json,
                read_files_json = excluded.read_files_json,
                verified_commands_json = excluded.verified_commands_json,
                updated_at = excluded.updated_at",
            params![
                conv_id,
                workflow_stage_str(state.stage),
                state.summary,
                steps_json,
                warnings_json,
                read_files_json,
                verified_cmds_json,
                now
            ],
        )
        .db()?;
        let mut saved = state.clone();
        saved.conversation_id = conv_id.to_string();
        saved.updated_at = now;
        Ok(saved)
    }

    pub fn save_terminal_history(
        &self,
        conversation_id: Option<&str>,
        res: &TerminalExecResult,
    ) -> AppResult<()> {
        let exec_id = if res.exec_id.trim().is_empty() {
            format!("term-{}", Uuid::new_v4().simple())
        } else {
            res.exec_id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO terminal_history (
                exec_id, conversation_id, cwd, command, exit_code, stdout, stderr,
                offloaded_ref_id, duration_ms, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(exec_id) DO UPDATE SET
                exit_code = excluded.exit_code,
                stdout = excluded.stdout,
                stderr = excluded.stderr,
                offloaded_ref_id = excluded.offloaded_ref_id,
                duration_ms = excluded.duration_ms",
            params![
                exec_id,
                conversation_id.map(str::trim).filter(|s| !s.is_empty()),
                res.cwd,
                res.command,
                res.exit_code,
                res.stdout,
                res.stderr,
                res.offloaded_ref_id.as_deref(),
                i64::from(res.duration_ms),
                now,
            ],
        )
        .db()?;
        Ok(())
    }

    pub fn list_terminal_history(
        &self,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<TerminalExecResult>> {
        let cap = limit.clamp(1, 200) as i64;
        let conv = conversation_id.map(str::trim).filter(|s| !s.is_empty());
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT exec_id, cwd, command, exit_code, stdout, stderr, offloaded_ref_id, duration_ms
                 FROM terminal_history
                 WHERE (?1 IS NULL OR conversation_id = ?1)
                 ORDER BY created_at DESC
                 LIMIT ?2",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conv, cap], |r| {
                let dur: i64 = r.get(7)?;
                Ok(TerminalExecResult {
                    exec_id: r.get(0)?,
                    cwd: r.get(1)?,
                    command: r.get(2)?,
                    exit_code: r.get(3)?,
                    stdout: r.get(4)?,
                    stderr: r.get(5)?,
                    offloaded_ref_id: r.get(6)?,
                    duration_ms: u32::try_from(dur.max(0)).unwrap_or(0),
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }
}

fn row_to_checkpoint(row: &Row<'_>) -> rusqlite::Result<GitCheckpoint> {
    let files_i: i64 = row.get(4)?;
    Ok(GitCheckpoint {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        label: row.get(2)?,
        snapshot_ref: row.get(3)?,
        files_changed: u32::try_from(files_i.max(0)).unwrap_or(0),
        created_at: row.get(5)?,
    })
}

fn row_to_workflow_state(row: &Row<'_>) -> rusqlite::Result<WorkflowState> {
    let stage_raw: String = row.get(1)?;
    let steps_raw: String = row.get(3)?;
    let warnings_raw: String = row.get(4)?;
    let read_raw: String = row.get(5)?;
    let cmds_raw: String = row.get(6)?;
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
        grounding_warnings: parse_str_list(&warnings_raw, "workflow_states.grounding_warnings_json"),
        read_files: parse_str_list(&read_raw, "workflow_states.read_files_json"),
        verified_commands: parse_str_list(&cmds_raw, "workflow_states.verified_commands_json"),
        updated_at: row.get(7)?,
    })
}
