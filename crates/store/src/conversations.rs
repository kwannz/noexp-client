use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::json_column::decode_or;
use crate::palaces_permissions::parse_control_state;
use crate::sqlite::SqliteStore;
use crate::workspace::{bind_conversation_workspace, parse_permission_mode};
use crate::DbResultExt;
use kernel::{AppError, AppResult, BrowserControlState, Conversation, ReasoningEffort};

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
        .find(|effort| effort.as_str().eq_ignore_ascii_case(value))
        .ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                "Unsupported reasoning effort in SQLite (STO-024)".into(),
            )
        })
}

const CONVERSATION_COLUMNS: &str = "c.id, c.title, c.active_model, c.preset_id,
    c.root_message_id, c.rolling_summary, c.browser_profile_id, c.browser_control_state,
    c.tags_json, c.permission_mode, c.reasoning_effort,
    CASE WHEN w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NULL THEN w.workspace_root END,
    c.worktree_path, c.worktree_branch, c.created_at, c.updated_at, c.browser_space_id,
    c.parent_conversation_id, c.fork_message_id, c.context_end_message_id, c.workspace_owner_id, c.ssh_profile_id";

impl SqliteStore {
    pub fn create_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation> {
        self.insert_new_conversation(title, active_model, preset_id, None)
    }

    /// Creates a conversation and binds it to `workspace_root` through the same binding path as
    /// rebinding, in one transaction, so it never exists unbound. The caller validates the directory.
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
        let preset = match preset_id.as_deref() {
            Some(pid) if !pid.trim().is_empty() => self.get_skill(pid)?,
            _ => None,
        };

        const MAX_CONVERSATION_TITLE_CHARS: usize = 500;
        if let Some(ref raw_title) = title {
            if raw_title.trim().chars().count() > MAX_CONVERSATION_TITLE_CHARS {
                return Err(AppError::InvalidInput(format!(
                    "Conversation title cannot exceed {MAX_CONVERSATION_TITLE_CHARS} characters"
                )));
            }
        }
        let resolved_title = title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                preset
                    .as_ref()
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "New Conversation".to_string())
            });

        let resolved_model = match active_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
        {
            Some(model) => model.to_string(),
            None => config.default_model.trim().to_string(),
        };
        self.require_offered_model(&resolved_model)?;

        let now = Utc::now().to_rfc3339();
        let default_perm = config.default_permission_mode;
        let default_effort = config.default_reasoning_effort;
        let conversation = Conversation {
            id: Uuid::new_v4().to_string(),
            title: resolved_title,
            active_model: resolved_model,
            skill_id: preset.map(|p| p.id),
            root_message_id: None,
            rolling_summary: None,
            parent_conversation_id: None,
            fork_message_id: None,
            context_end_message_id: None,
            workspace_owner_id: None,
            browser_profile_id: None,
            browser_control_state: BrowserControlState::Idle,
            browser_space_id: None,
            tags: Vec::new(),
            permission_mode: default_perm,
            reasoning_effort: default_effort,
            workspace_root: None,
            worktree_path: None,
            worktree_branch: None,
            ssh_profile_id: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        insert_conversation(&tx, &conversation)?;
        let Some(root) = workspace_root else {
            tx.commit().db()?;
            return Ok(conversation);
        };
        bind_conversation_workspace(&tx, &conversation.id, Some(root), None, None)?;
        tx.commit().db()?;
        drop(conn);
        self.get_conversation(&conversation.id)
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        let conn = self.lock_read_conn()?;
        let trimmed = query.map(str::trim).filter(|q| !q.is_empty());

        let mut conversations = Vec::new();
        if let Some(q) = trimmed {
            // CREAO-01: a literal, case-insensitive substring match (`instr`, so `%` and `_` in a
            // path are plain characters) over the title, tags, message text, the workspace folder
            // the user can see, the worktree path and the worktree branch.
            let needle = q.to_lowercase();
            let mut stmt = conn.prepare(
                &format!("SELECT {CONVERSATION_COLUMNS}
                 FROM conversations c LEFT JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)
                 WHERE instr(lower(c.title), ?1) > 0
                    OR instr(lower(COALESCE(c.tags_json, '[]')), ?1) > 0
                    OR instr(lower(COALESCE(CASE WHEN w.workspace_creation_pending = 0
                        AND w.workspace_creation_token IS NULL THEN w.workspace_root END, '')), ?1) > 0
                    OR instr(lower(COALESCE(c.worktree_path, '')), ?1) > 0
                    OR instr(lower(COALESCE(c.worktree_branch, '')), ?1) > 0
                    OR EXISTS (SELECT 1 FROM message_nodes m WHERE m.conversation_id = c.id
                               AND instr(lower(m.content), ?1) > 0)
                 ORDER BY c.updated_at DESC, c.created_at DESC"),
            ).db()?;
            let rows = stmt.query_map(params![needle], row_to_conversation).db()?;
            for row in rows {
                conversations.push(row.db()?);
            }
        } else {
            let mut stmt = conn.prepare(
                &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations c LEFT JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)
                 ORDER BY c.updated_at DESC, c.created_at DESC"),
            ).db()?;
            let rows = stmt.query_map([], row_to_conversation).db()?;
            for row in rows {
                conversations.push(row.db()?);
            }
        }
        Ok(conversations)
    }

    pub fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation> {
        let conn = self.lock_read_conn()?;
        read_conversation(&conn, conversation_id)
    }

    pub fn update_conversation_meta(
        &self,
        conversation_id: &str,
        title: Option<&str>,
        active_model: Option<&str>,
        preset_id: Option<Option<&str>>,
        rolling_summary: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        let mut conv = self.get_conversation(conversation_id)?;
        if let Some(t) = title {
            let clean = t.trim();
            if !clean.is_empty() {
                conv.title = clean.to_string();
            }
        }
        if let Some(m) = active_model {
            let clean = m.trim();
            if !clean.is_empty() {
                conv.active_model = clean.to_string();
            }
        }
        if let Some(p) = preset_id {
            conv.skill_id = p.map(ToString::to_string);
        }
        if let Some(s) = rolling_summary {
            conv.rolling_summary = s.map(ToString::to_string);
        }
        conv.updated_at = Utc::now().to_rfc3339();

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE conversations
             SET title = ?1,
                 active_model = ?2,
                 preset_id = ?3,
                 rolling_summary = ?4,
                 updated_at = ?5
             WHERE id = ?6",
            params![
                conv.title,
                conv.active_model,
                conv.skill_id,
                conv.rolling_summary,
                conv.updated_at,
                conv.id,
            ],
        )
        .db()?;
        Ok(conv)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        const MAX_CONVERSATION_TITLE_CHARS: usize = 500;
        let clean = title.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Conversation title cannot be empty".to_string(),
            ));
        }
        if clean.chars().count() > MAX_CONVERSATION_TITLE_CHARS {
            return Err(AppError::InvalidInput(format!(
                "Conversation title cannot exceed {MAX_CONVERSATION_TITLE_CHARS} characters"
            )));
        }
        self.update_conversation_meta(conversation_id, Some(clean), None, None, None)
    }

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        let clean = model.trim();
        self.require_offered_model(clean)?;
        self.update_conversation_meta(conversation_id, None, Some(clean), None, None)
    }

    pub fn update_conversation_skill(
        &self,
        conversation_id: &str,
        preset_id: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = preset_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(pid) = normalized {
            if self.get_skill(pid)?.is_none() {
                return Err(AppError::NotFound(format!("Preset not found: {pid}")));
            }
        }
        self.update_conversation_meta(conversation_id, None, None, Some(normalized), None)
    }

    pub fn update_conversation_reasoning_effort(
        &self,
        conversation_id: &str,
        effort: ReasoningEffort,
    ) -> AppResult<Conversation> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE conversations SET reasoning_effort = ?1, updated_at = ?2 WHERE id = ?3",
                params![effort.as_str(), now, conversation_id],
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

    /// Binds the conversation to a saved SSH server, or back to local with `None`.
    pub fn set_conversation_ssh_profile(
        &self,
        conversation_id: &str,
        profile_id: Option<&str>,
    ) -> AppResult<Conversation> {
        let affected = self
            .lock_conn()?
            .execute(
                "UPDATE conversations SET ssh_profile_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![profile_id, Utc::now().to_rfc3339(), conversation_id],
            )
            .db()?;
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        crate::workspace::preserve_related_workspace(&tx, conversation_id)?;
        tx.execute(
            "DELETE FROM offloaded_refs WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        tx.execute(
            "DELETE FROM compaction_segments WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        tx.execute(
            "DELETE FROM git_checkpoints WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        tx.execute(
            "DELETE FROM workflow_states WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        tx.execute(
            "DELETE FROM terminal_history WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        let affected = tx
            .execute(
                "DELETE FROM conversations WHERE id = ?1",
                params![conversation_id],
            )
            .db()?;
        tx.commit().db()?;
        Ok(affected > 0)
    }
}

fn row_to_conversation(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    let state_raw: String = row.get(7)?;
    let tags_raw: String = row.get(8)?;
    let perm_raw: String = row.get(9)?;
    let tags: Vec<String> = decode_or(&tags_raw, "conversations.tags_json", Vec::new);
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        active_model: row.get(2)?,
        skill_id: row.get(3)?,
        root_message_id: row.get(4)?,
        rolling_summary: row.get(5)?,
        browser_profile_id: row.get(6)?,
        browser_control_state: parse_control_state(&state_raw),
        browser_space_id: row.get(16)?,
        parent_conversation_id: row.get(17)?,
        fork_message_id: row.get(18)?,
        context_end_message_id: row.get(19)?,
        workspace_owner_id: row.get(20)?,
        tags,
        permission_mode: parse_permission_mode(&perm_raw),
        reasoning_effort: read_reasoning_effort(row, 10)?,
        workspace_root: row.get(11)?,
        worktree_path: row.get(12)?,
        worktree_branch: row.get(13)?,
        ssh_profile_id: row.get(21)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

pub(crate) fn insert_conversation(
    tx: &Transaction<'_>,
    conversation: &Conversation,
) -> AppResult<()> {
    tx.execute(
        "INSERT INTO conversations (
            id, title, active_model, preset_id, root_message_id,
            rolling_summary, browser_profile_id, browser_control_state,
            browser_space_id, tags_json, permission_mode, reasoning_effort, workspace_root,
            worktree_path, worktree_branch, created_at, updated_at,
            parent_conversation_id, fork_message_id, context_end_message_id, workspace_owner_id, ssh_profile_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
        params![
            conversation.id,
            conversation.title,
            conversation.active_model,
            conversation.skill_id,
            conversation.root_message_id,
            conversation.rolling_summary,
            conversation.browser_profile_id,
            "idle",
            conversation.browser_space_id,
            "[]",
            conversation.permission_mode.as_str(),
            conversation.reasoning_effort.as_str(),
            conversation.workspace_root,
            conversation.worktree_path,
            conversation.worktree_branch,
            conversation.created_at,
            conversation.updated_at,
            conversation.parent_conversation_id,
            conversation.fork_message_id,
            conversation.context_end_message_id,
            conversation.workspace_owner_id,
            conversation.ssh_profile_id,
        ],
    ).db()?;
    Ok(())
}

pub(crate) fn read_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> AppResult<Conversation> {
    conn.query_row(
        &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations c LEFT JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id) WHERE c.id = ?1"),
        params![conversation_id],
        row_to_conversation,
    )
    .optional().db()?
    .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {conversation_id}")))
}
