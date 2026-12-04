//! 职责：管理对话主记录（`conversations`）创建、全文/路径子串检索（`CREAO-01`）、元数据更新与级联删除。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::workspace` 与 `kernel::{Conversation, ReasoningEffort}`。
//! 核心不变量/约束：创建带目录对话与工作区绑定在同一事务内完成；删除对话前必须通过 `preserve_related_workspace` 移交共享工作区所有权。

use kernel::{AppError, AppResult, BrowserControlState, Conversation, ReasoningEffort};
use rusqlite::{params, Connection, Row, Transaction};
use uuid::Uuid;

use crate::json_column::decode_or;
use crate::palaces_permissions::parse_control_state;
use crate::repo::{
    exec_bool, now_iso, opt_trimmed, query_one, query_vec, require_non_empty, RowExt,
};
use crate::sqlite::SqliteStore;
use crate::workspace::{bind_conversation_workspace, parse_permission_mode};
use crate::DbResultExt;

const MAX_TITLE_CHARS: usize = 500;

const COLS: &str = "c.id, c.title, c.active_model, c.preset_id, c.root_message_id, c.browser_profile_id,
    c.browser_control_state, c.tags_json, c.permission_mode, c.reasoning_effort,
    CASE WHEN w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NULL THEN w.workspace_root END,
    c.worktree_path, c.worktree_branch, c.created_at, c.updated_at, c.browser_space_id,
    c.parent_conversation_id, c.fork_message_id, c.context_end_message_id, c.workspace_owner_id, c.ssh_profile_id";

const FROM_JOIN: &str =
    "FROM conversations c LEFT JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)";

pub(crate) fn read_reasoning_effort(
    row: &Row<'_>,
    index: usize,
) -> rusqlite::Result<ReasoningEffort> {
    let raw: String = row.get(index)?;
    let value = raw.trim();
    if value.is_empty() {
        return Ok(ReasoningEffort::Default);
    }
    ReasoningEffort::ALL
        .into_iter()
        .find(|e| e.as_str().eq_ignore_ascii_case(value))
        .ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                "Unsupported reasoning effort in SQLite (STO-024)".into(),
            )
        })
}

fn map_conversation(row: &Row<'_>) -> AppResult<Conversation> {
    Ok(Conversation {
        id: row.col(0)?,
        title: row.col(1)?,
        active_model: row.col(2)?,
        skill_id: row.col(3)?,
        root_message_id: row.col(4)?,
        browser_profile_id: row.col(5)?,
        browser_control_state: parse_control_state(&row.col::<String>(6)?),
        tags: decode_or(&row.col::<String>(7)?, "conversations.tags_json", Vec::new),
        permission_mode: parse_permission_mode(&row.col::<String>(8)?),
        reasoning_effort: read_reasoning_effort(row, 9).db()?,
        workspace_root: row.col(10)?,
        worktree_path: row.col(11)?,
        worktree_branch: row.col(12)?,
        created_at: row.col(13)?,
        updated_at: row.col(14)?,
        browser_space_id: row.col(15)?,
        parent_conversation_id: row.col(16)?,
        fork_message_id: row.col(17)?,
        context_end_message_id: row.col(18)?,
        workspace_owner_id: row.col(19)?,
        ssh_profile_id: row.col(20)?,
    })
}

pub(crate) fn insert_conversation(tx: &Transaction<'_>, c: &Conversation) -> AppResult<()> {
    tx.execute(
        "INSERT INTO conversations (
            id, title, active_model, preset_id, root_message_id, browser_profile_id,
            browser_control_state, browser_space_id, tags_json, permission_mode,
            reasoning_effort, workspace_root, worktree_path, worktree_branch,
            created_at, updated_at, parent_conversation_id, fork_message_id,
            context_end_message_id, workspace_owner_id, ssh_profile_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'idle', ?7, '[]', ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            c.id, c.title, c.active_model, c.skill_id, c.root_message_id, c.browser_profile_id,
            c.browser_space_id, c.permission_mode.as_str(), c.reasoning_effort.as_str(),
            c.workspace_root, c.worktree_path, c.worktree_branch, c.created_at, c.updated_at,
            c.parent_conversation_id, c.fork_message_id, c.context_end_message_id,
            c.workspace_owner_id, c.ssh_profile_id,
        ],
    )
    .db()
    .map(|_| ())
}

pub(crate) fn read_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> AppResult<Conversation> {
    let sql = format!("SELECT {COLS} {FROM_JOIN} WHERE c.id = ?1");
    query_one(
        conn,
        &sql,
        params![conversation_id],
        || format!("Conversation not found: {conversation_id}"),
        map_conversation,
    )
}

impl SqliteStore {
    pub fn create_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation> {
        self.insert_new_conversation(title, active_model, preset_id, None)
    }

    pub fn create_conversation_in_workspace(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
        workspace_root: &str,
    ) -> AppResult<Conversation> {
        self.insert_new_conversation(title, active_model, preset_id, Some(workspace_root))
    }

    fn insert_new_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
        workspace_root: Option<&str>,
    ) -> AppResult<Conversation> {
        let config = self.get_config()?;
        let preset = match opt_trimmed(preset_id.as_deref()) {
            Some(pid) => self.get_skill(pid)?,
            None => None,
        };
        if title
            .as_deref()
            .is_some_and(|t| t.trim().chars().count() > MAX_TITLE_CHARS)
        {
            return Err(AppError::InvalidInput(format!(
                "Conversation title cannot exceed {MAX_TITLE_CHARS} characters"
            )));
        }
        let resolved_title = opt_trimmed(title.as_deref())
            .map(str::to_owned)
            .or_else(|| preset.as_ref().map(|p| p.title.clone()))
            .unwrap_or_else(|| "New Conversation".into());
        let resolved_model = opt_trimmed(active_model.as_deref())
            .unwrap_or_else(|| config.default_model.trim())
            .to_string();
        self.require_offered_model(&resolved_model)?;

        let now = now_iso();
        let conv = Conversation {
            id: Uuid::new_v4().to_string(),
            title: resolved_title,
            active_model: resolved_model,
            skill_id: preset.map(|p| p.id),
            root_message_id: None,
            parent_conversation_id: None,
            fork_message_id: None,
            context_end_message_id: None,
            workspace_owner_id: None,
            browser_profile_id: None,
            browser_control_state: BrowserControlState::Idle,
            browser_space_id: None,
            tags: Vec::new(),
            permission_mode: config.default_permission_mode,
            reasoning_effort: config.default_reasoning_effort,
            workspace_root: None,
            worktree_path: None,
            worktree_branch: None,
            ssh_profile_id: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let Some(root) = workspace_root else {
            return self.in_tx(|tx| {
                insert_conversation(tx, &conv)?;
                Ok(conv)
            });
        };
        self.in_tx(|tx| {
            insert_conversation(tx, &conv)?;
            bind_conversation_workspace(tx, &conv.id, Some(root), None, None)
        })?;
        self.get_conversation(&conv.id)
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        self.with_read(|c| match opt_trimmed(query) {
            Some(q) => {
                let sql = format!(
                    "SELECT {COLS} {FROM_JOIN}
                     WHERE instr(lower(c.title), ?1) > 0
                        OR instr(lower(COALESCE(c.tags_json, '[]')), ?1) > 0
                        OR instr(lower(COALESCE(CASE WHEN w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NULL THEN w.workspace_root END, '')), ?1) > 0
                        OR instr(lower(COALESCE(c.worktree_path, '')), ?1) > 0
                        OR instr(lower(COALESCE(c.worktree_branch, '')), ?1) > 0
                        OR EXISTS (SELECT 1 FROM message_nodes m WHERE m.conversation_id = c.id AND instr(lower(m.content), ?1) > 0)
                     ORDER BY c.updated_at DESC, c.created_at DESC"
                );
                query_vec(c, &sql, params![q.to_lowercase()], map_conversation)
            }
            None => {
                let sql = format!("SELECT {COLS} {FROM_JOIN} ORDER BY c.updated_at DESC, c.created_at DESC");
                query_vec(c, &sql, [], map_conversation)
            }
        })
    }

    pub fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation> {
        self.with_read(|c| read_conversation(c, conversation_id))
    }

    pub fn update_conversation_meta(
        &self,
        conversation_id: &str,
        title: Option<&str>,
        active_model: Option<&str>,
        preset_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        let mut conv = self.get_conversation(conversation_id)?;
        if let Some(t) = opt_trimmed(title) {
            conv.title = t.to_string();
        }
        if let Some(m) = opt_trimmed(active_model) {
            conv.active_model = m.to_string();
        }
        if let Some(p) = preset_id {
            conv.skill_id = p.map(str::to_owned);
        }
        conv.updated_at = now_iso();
        self.with_conn(|c| {
            c.execute(
                "UPDATE conversations SET title = ?1, active_model = ?2, preset_id = ?3, updated_at = ?4 WHERE id = ?5",
                params![conv.title, conv.active_model, conv.skill_id, conv.updated_at, conv.id],
            )
            .db()
        })?;
        Ok(conv)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        let clean = require_non_empty(title, "Conversation title cannot be empty")?;
        if clean.chars().count() > MAX_TITLE_CHARS {
            return Err(AppError::InvalidInput(format!(
                "Conversation title cannot exceed {MAX_TITLE_CHARS} characters"
            )));
        }
        self.update_conversation_meta(conversation_id, Some(clean), None, None)
    }

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        let clean = model.trim();
        self.require_offered_model(clean)?;
        self.update_conversation_meta(conversation_id, None, Some(clean), None)
    }

    pub fn update_conversation_skill(
        &self,
        conversation_id: &str,
        preset_id: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = opt_trimmed(preset_id);
        if let Some(pid) = normalized {
            if self.get_skill(pid)?.is_none() {
                return Err(AppError::NotFound(format!("Preset not found: {pid}")));
            }
        }
        self.update_conversation_meta(conversation_id, None, None, Some(normalized))
    }

    fn update_conv_col(
        &self,
        conversation_id: &str,
        col: &str,
        val: Option<&str>,
    ) -> AppResult<Conversation> {
        let sql = format!("UPDATE conversations SET {col} = ?1, updated_at = ?2 WHERE id = ?3");
        let ok =
            self.with_conn(|c| exec_bool(c, &sql, params![val, now_iso(), conversation_id]))?;
        if !ok {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn update_conversation_reasoning_effort(
        &self,
        conversation_id: &str,
        effort: ReasoningEffort,
    ) -> AppResult<Conversation> {
        self.update_conv_col(conversation_id, "reasoning_effort", Some(effort.as_str()))
    }

    pub fn set_conversation_ssh_profile(
        &self,
        conversation_id: &str,
        profile_id: Option<&str>,
    ) -> AppResult<Conversation> {
        self.update_conv_col(conversation_id, "ssh_profile_id", profile_id)
    }

    pub fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        self.in_tx(|tx| {
            crate::workspace::preserve_related_workspace(tx, conversation_id)?;
            for tbl in [
                "offloaded_refs",
                "compaction_segments",
                "git_checkpoints",
                "workflow_states",
                "terminal_history",
            ] {
                tx.execute(
                    &format!("DELETE FROM {tbl} WHERE conversation_id = ?1"),
                    params![conversation_id],
                )
                .db()?;
            }
            exec_bool(
                tx,
                "DELETE FROM conversations WHERE id = ?1",
                params![conversation_id],
            )
        })
    }
}
