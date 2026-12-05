//! 职责：管理技能预设（`scenario_presets`）、工作流状态（`workflow_states`，`CREAO-12`）与扇出对比会话（`fanout_sessions`/`fanout_branches`，`R5`/`R15`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel` 对应契约类型。
//! 核心不变量/约束：工作流审批原子校验 `stage` 与 `updated_at`；扇出重启恢复一律标为 `interrupted` 且绝不自动续跑。

use kernel::{
    AppError, AppResult, Conversation, FanoutBranchSummary, FanoutSessionView, PermissionMode,
    Skill, SkillCategory, TokenUsage, WorkflowStage, WorkflowState, WorktreeMergeOutcome,
};
use rusqlite::{params, Connection, Row, Transaction};

use crate::repo::{
    decode_or, decode_strict, exec_bool, id_or_new, normalize_tags, now_iso, opt_trimmed,
    query_opt, query_vec, require_non_empty, str_enum, ts_or_now, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const SKILL_REPO: SqliteRepo<Skill> = SqliteRepo {
    table: "scenario_presets",
    pk: "id",
    cols: "id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model, category, tags_json, version, recommended_role, allowed_tools_json, checklist_json, usage_count, updated_at",
    order_by: "sort_order ASC, id ASC",
    label: "Skill",
    map: map_skill,
};

const WORKFLOW_REPO: SqliteRepo<WorkflowState> = SqliteRepo {
    table: "workflow_states",
    pk: "conversation_id",
    cols: "conversation_id, stage, summary, steps_json, grounding_warnings_json, read_files_json, verified_commands_json, updated_at, verification_json, open_questions_json",
    order_by: "updated_at DESC",
    label: "Workflow state",
    map: map_workflow_state,
};

str_enum!(category_str, parse_category, SkillCategory, default = SkillCategory::General;
    SkillCategory::General => "general" => SkillCategory::General,
    SkillCategory::Research => "research" => SkillCategory::Research,
    SkillCategory::Development => "development" => SkillCategory::Development,
    SkillCategory::Operations => "operations" => SkillCategory::Operations,
    SkillCategory::Analysis => "analysis" => SkillCategory::Analysis,
    SkillCategory::Custom => "custom" => SkillCategory::Custom,
);

str_enum!(workflow_stage_str, parse_stage_raw, WorkflowStage, default = WorkflowStage::Plan;
    WorkflowStage::Plan => "plan" => WorkflowStage::Plan,
    WorkflowStage::AwaitingApproval => "awaiting_approval" => WorkflowStage::AwaitingApproval,
    WorkflowStage::Execute => "execute" => WorkflowStage::Execute,
    WorkflowStage::Dispatched => "dispatched" => WorkflowStage::Dispatched,
    WorkflowStage::Verify => "verify" => WorkflowStage::Verify,
    WorkflowStage::Completed => "completed" => WorkflowStage::Completed,
    WorkflowStage::Cancelled => "cancelled" => WorkflowStage::Cancelled,
);

fn parse_workflow_stage(raw: &str) -> WorkflowStage {
    parse_stage_raw(&raw.trim().to_ascii_lowercase())
}

fn dec_vec<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    idx: usize,
    name: &str,
) -> AppResult<Vec<T>> {
    Ok(decode_or(&row.col::<String>(idx)?, name, Vec::new))
}

fn map_skill(row: &Row<'_>) -> AppResult<Skill> {
    Ok(Skill {
        id: row.col(0)?,
        title: row.col(1)?,
        subtitle: row.col(2)?,
        icon: row.col(3)?,
        system_prompt: row.col(4)?,
        enabled_tools: dec_vec(row, 5, "scenario_presets.enabled_tools_json")?,
        default_model: row.col(6)?,
        category: parse_category(&row.col::<String>(7)?),
        tags: dec_vec(row, 8, "scenario_presets.tags_json")?,
        version: row.col(9)?,
        recommended_role: row.col(10)?,
        allowed_tools: dec_vec(row, 11, "scenario_presets.allowed_tools_json")?,
        checklist: dec_vec(row, 12, "scenario_presets.checklist_json")?,
        usage_count: row.u32_col(13)?,
        updated_at: row.col(14)?,
    })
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

fn load_fanout_session_by_id(
    conn: &Connection,
    session_id: &str,
) -> AppResult<Option<FanoutSessionView>> {
    query_opt(
        conn,
        "SELECT session_id, conversation_id, workspace_root, prompt, base_checkpoint_id, base_sha, status, merged_branch_id, pre_merge_checkpoint_id, merge_outcome_json, created_at, updated_at
         FROM fanout_sessions WHERE session_id = ?1",
        params![session_id],
        |r| {
            let sid: String = r.col(0)?;
            let merge_outcome: Option<WorktreeMergeOutcome> = match r.col::<Option<String>>(9)? {
                Some(raw) if !raw.trim().is_empty() => Some(decode_strict(
                    &raw,
                    &format!("fanout_sessions.merge_outcome_json for session '{sid}'"),
                )?),
                _ => None,
            };
            let branches = query_vec(
                conn,
                "SELECT branch_id, model_id, branch_name, worktree_path, status, reply, error, verification_status, diff, changed_files_json, reported_usage_json, duration_ms
                 FROM fanout_branches WHERE session_id = ?1 ORDER BY position ASC, branch_id ASC",
                params![&sid],
                |br| {
                    let bid: String = br.col(0)?;
                    let changed_files: Vec<String> = decode_strict(
                        &br.col::<String>(9)?,
                        &format!("fanout_branches.changed_files_json for branch '{bid}'"),
                    )?;
                    let usage: Option<TokenUsage> = br
                        .col::<Option<String>>(10)?
                        .as_deref()
                        .map(|raw| {
                            decode_strict(
                                raw,
                                &format!("fanout_branches.reported_usage_json for branch '{bid}'"),
                            )
                        })
                        .transpose()?;
                    Ok(FanoutBranchSummary {
                        branch_id: bid,
                        model_id: br.col(1)?,
                        branch_name: br.col(2)?,
                        worktree_path: br.col(3)?,
                        status: br.col(4)?,
                        reply: br.col(5)?,
                        error: br.col(6)?,
                        verification_status: br.col(7)?,
                        diff: br.col(8)?,
                        changed_files,
                        prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
                        completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
                        total_tokens: usage.as_ref().and_then(|u| u.total_tokens),
                        duration_ms: u64::try_from(br.col::<i64>(11)?.max(0)).unwrap_or(u64::MAX),
                    })
                },
            )?;
            Ok(FanoutSessionView {
                session_id: sid,
                conversation_id: r.col(1)?,
                workspace_root: r.col(2)?,
                prompt: r.col(3)?,
                base_checkpoint_id: r.col(4)?,
                base_sha: r.col(5)?,
                status: r.col(6)?,
                merged_branch_id: r.col(7)?,
                pre_merge_checkpoint_id: r.col(8)?,
                merge_outcome,
                branches,
                created_at: r.col(10)?,
                updated_at: r.col(11)?,
            })
        },
    )
}

impl SqliteStore {
    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        self.with_read(|c| SKILL_REPO.list(c))
    }
    pub fn get_skill(&self, preset_id: &str) -> AppResult<Option<Skill>> {
        self.with_read(|c| SKILL_REPO.get_opt(c, preset_id))
    }
    pub fn delete_skill(&self, preset_id: &str) -> AppResult<bool> {
        self.with_conn(|c| SKILL_REPO.delete(c, preset_id))
    }

    pub fn save_skill(&self, preset: &Skill) -> AppResult<Skill> {
        let title = require_non_empty(&preset.title, "Skill preset title cannot be empty")?;
        let id = id_or_new(&preset.id, "skill-");
        let icon = opt_trimmed(Some(&preset.icon)).unwrap_or("sparkles");
        let version = opt_trimmed(Some(&preset.version)).unwrap_or("1.0.0");
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO scenario_presets (
                    id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                    sort_order, builtin_version, is_custom, category, tags_json, version,
                    recommended_role, allowed_tools_json, checklist_json, usage_count, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 100, 0, 1, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title, subtitle = excluded.subtitle, icon = excluded.icon,
                    system_prompt = excluded.system_prompt, enabled_tools_json = excluded.enabled_tools_json,
                    default_model = excluded.default_model, is_custom = 1, category = excluded.category,
                    tags_json = excluded.tags_json, version = excluded.version,
                    recommended_role = excluded.recommended_role, allowed_tools_json = excluded.allowed_tools_json,
                    checklist_json = excluded.checklist_json, updated_at = excluded.updated_at",
                params![
                    id,
                    title,
                    preset.subtitle.trim(),
                    icon,
                    preset.system_prompt,
                    serde_json::to_string(&preset.enabled_tools)?,
                    preset.default_model.trim(),
                    category_str(preset.category),
                    serde_json::to_string(&normalize_tags(&preset.tags))?,
                    version,
                    preset.recommended_role.as_deref(),
                    serde_json::to_string(&preset.allowed_tools)?,
                    serde_json::to_string(&preset.checklist)?,
                    i64::from(preset.usage_count),
                    now_iso(),
                ],
            )
            .db()?;
            SKILL_REPO.get(c, &id)
        })
    }

    pub fn increment_skill_usage(&self, preset_id: &str) -> AppResult<()> {
        self.with_conn(|c| {
            c.execute(
                "UPDATE scenario_presets SET usage_count = usage_count + 1, updated_at = ?2 WHERE id = ?1",
                params![preset_id, now_iso()],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        let tags_json = serde_json::to_string(&normalize_tags(tags))?;
        if !self.with_conn(|c| {
            let ok = exec_bool(
                c,
                "UPDATE conversations SET tags_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![tags_json, now_iso(), conversation_id],
            )?;
            if ok {
                crate::conversations::sync_conv_search_fts(c, conversation_id)?;
            }
            Ok(ok)
        })? {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<Option<WorkflowState>> {
        self.with_read(|c| WORKFLOW_REPO.get_opt(c, conversation_id))
    }

    pub fn transition_reviewed_workflow(
        &self,
        state: &WorkflowState,
        next: WorkflowStage,
        permission: Option<PermissionMode>,
    ) -> AppResult<WorkflowState> {
        let now = now_iso();
        self.in_immediate_tx(|c| {
            if !exec_bool(
                c,
                "UPDATE workflow_states SET stage = ?1, updated_at = ?2 WHERE conversation_id = ?3 AND stage = ?4 AND updated_at = ?5",
                params![workflow_stage_str(next), now, state.conversation_id, workflow_stage_str(state.stage), state.updated_at],
            )? {
                return Err(AppError::InvalidInput(
                    "This plan changed or was already started. Refresh it and review it again.".into(),
                ));
            }
            if let Some(permission) = permission {
                c.execute(
                    "UPDATE conversations SET permission_mode = ?1, updated_at = ?2 WHERE id = ?3",
                    params![permission.as_str(), now, state.conversation_id],
                ).db()?;
            }
            Ok(())
        })?;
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
        self.in_immediate_tx(|c| {
            let current = WORKFLOW_REPO.get_opt(c, conv_id)?;
            let revision = current.as_ref().map(|state| state.updated_at.as_str()).unwrap_or("");
            if state.updated_at != revision {
                return Err(AppError::coded(
                    "WFL-013", kernel::ErrorClass::UserFixable,
                    "This plan changed in another window. Your draft was not saved. Load the latest plan, review the differences, and save again.",
                ));
            }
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
                params![
                    conv_id,
                    workflow_stage_str(state.stage),
                    state.summary,
                    serde_json::to_string(&state.steps)?,
                    serde_json::to_string(&state.grounding_warnings)?,
                    serde_json::to_string(&state.read_files)?,
                    serde_json::to_string(&state.verified_commands)?,
                    now,
                    serde_json::to_string(&state.verification)?,
                    serde_json::to_string(&state.open_questions)?,
                ],
            )
            .db()?;
            if matches!(state.stage, WorkflowStage::Plan | WorkflowStage::AwaitingApproval) {
                c.execute(
                    "UPDATE conversations SET permission_mode = 'plan', updated_at = ?2 WHERE id = ?1 AND permission_mode != 'plan'",
                    params![conv_id, now],
                ).db()?;
            }
            Ok(())
        })?;
        Ok(WorkflowState {
            conversation_id: conv_id.to_string(),
            updated_at: now,
            ..state.clone()
        })
    }

    pub fn save_fanout_session(&self, session: &FanoutSessionView) -> AppResult<FanoutSessionView> {
        let now = now_iso();
        let created_at = ts_or_now(&session.created_at, &now);
        let merge_outcome_json = session
            .merge_outcome
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        self.in_tx(|tx| {
            tx.execute(
                "INSERT INTO fanout_sessions (
                    session_id, conversation_id, workspace_root, prompt, base_checkpoint_id,
                    base_sha, status, merged_branch_id, pre_merge_checkpoint_id,
                    merge_outcome_json, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(session_id) DO UPDATE SET
                    conversation_id = excluded.conversation_id, workspace_root = excluded.workspace_root,
                    prompt = excluded.prompt, base_checkpoint_id = excluded.base_checkpoint_id,
                    base_sha = excluded.base_sha, status = excluded.status,
                    merged_branch_id = excluded.merged_branch_id, pre_merge_checkpoint_id = excluded.pre_merge_checkpoint_id,
                    merge_outcome_json = excluded.merge_outcome_json, updated_at = excluded.updated_at",
                params![
                    session.session_id, session.conversation_id, session.workspace_root, session.prompt,
                    session.base_checkpoint_id, session.base_sha, session.status, session.merged_branch_id,
                    session.pre_merge_checkpoint_id, merge_outcome_json, created_at, now,
                ],
            )
            .db()?;
            for (pos, b) in session.branches.iter().enumerate() {
                let usage_json = serde_json::to_string(&TokenUsage {
                    prompt_tokens: b.prompt_tokens,
                    completion_tokens: b.completion_tokens,
                    total_tokens: b.total_tokens,
                    cost_usd: None,
                    cached_tokens: None,
                    reasoning_tokens: None,
                })?;
                tx.execute(
                    "INSERT INTO fanout_branches (
                        branch_id, session_id, position, model_id, branch_name, worktree_path,
                        status, reply, error, verification_status, diff, changed_files_json,
                        reported_usage_json, duration_ms, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                    ON CONFLICT(branch_id) DO UPDATE SET
                        position = excluded.position, model_id = excluded.model_id, branch_name = excluded.branch_name,
                        worktree_path = excluded.worktree_path, status = excluded.status, reply = excluded.reply,
                        error = excluded.error, verification_status = excluded.verification_status, diff = excluded.diff,
                        changed_files_json = excluded.changed_files_json, reported_usage_json = excluded.reported_usage_json,
                        duration_ms = excluded.duration_ms, updated_at = excluded.updated_at",
                    params![
                        b.branch_id,
                        session.session_id,
                        pos as i64,
                        b.model_id,
                        b.branch_name,
                        b.worktree_path,
                        b.status,
                        b.reply,
                        b.error,
                        b.verification_status,
                        b.diff,
                        serde_json::to_string(&b.changed_files)?,
                        usage_json,
                        i64::try_from(b.duration_ms).unwrap_or(i64::MAX),
                        now,
                    ],
                )
                .db()?;
            }
            Ok(())
        })?;
        Ok(FanoutSessionView {
            created_at,
            updated_at: now,
            ..session.clone()
        })
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.with_read(|c| {
            if let Some(sid) = opt_trimmed(session_id) {
                return load_fanout_session_by_id(c, sid);
            }
            let Some(cid) = opt_trimmed(conversation_id) else {
                return Ok(None);
            };
            let Some(sid) = query_opt(
                c,
                "SELECT session_id FROM fanout_sessions WHERE conversation_id = ?1 ORDER BY updated_at DESC, created_at DESC LIMIT 1",
                params![cid],
                |r| r.col::<String>(0),
            )?
            else {
                return Ok(None);
            };
            load_fanout_session_by_id(c, &sid)
        })
    }

    #[cfg(test)]
    pub(crate) fn recover_interrupted_fanouts(&self) -> AppResult<Vec<FanoutSessionView>> {
        self.in_tx(recover_interrupted_fanouts_tx)
    }
}

pub(crate) fn recover_interrupted_fanouts_tx(
    tx: &Transaction<'_>,
) -> AppResult<Vec<FanoutSessionView>> {
    let now = now_iso();
    let session_ids = query_vec(
        tx,
        "SELECT DISTINCT fs.session_id FROM fanout_sessions fs
         LEFT JOIN fanout_branches fb ON fb.session_id = fs.session_id
         WHERE fs.status IN ('pending', 'running') OR fb.status IN ('pending', 'running') ORDER BY fs.created_at ASC",
        [],
        |r| r.col::<String>(0),
    )?;
    let mut recovered = Vec::with_capacity(session_ids.len());
    for sid in &session_ids {
        tx.execute(
            "UPDATE fanout_branches SET status = 'interrupted',
                 verification_status = CASE WHEN verification_status IN ('pending', 'running') THEN 'interrupted' ELSE verification_status END,
                 error = COALESCE(error, 'Interrupted by application restart (R5)'), updated_at = ?2
             WHERE session_id = ?1 AND status IN ('pending', 'running')",
            params![sid, now],
        )
        .db()?;
        tx.execute(
            "UPDATE fanout_sessions SET status = 'interrupted', updated_at = ?2 WHERE session_id = ?1 AND status IN ('pending', 'running')",
            params![sid, now],
        )
        .db()?;
        if let Some(view) = load_fanout_session_by_id(tx, sid)? {
            recovered.push(view);
        }
    }
    Ok(recovered)
}
