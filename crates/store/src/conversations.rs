use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use kernel::{AppError, AppResult, BrowserControlState, Conversation, ReasoningEffort};
use crate::palaces_permissions::parse_control_state;
use crate::sqlite::SqliteStore;
use crate::workspace::{parse_permission_mode, permission_mode_str};
use crate::DbResultExt;

pub(crate) fn reasoning_effort_str(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::Default => "default",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::Max => "max",
    }
}

pub(crate) fn parse_reasoning_effort(raw: &str) -> ReasoningEffort {
    match raw.trim().to_ascii_lowercase().as_str() {
        "default" | "" => ReasoningEffort::Default,
        "low" => ReasoningEffort::Low,
        "medium" => ReasoningEffort::Medium,
        "high" => ReasoningEffort::High,
        "max" => ReasoningEffort::Max,
        other => {
            tracing::warn!(
                code = "STO-024",
                value = other,
                "Unknown reasoning_effort column value; defaulting to default"
            );
            ReasoningEffort::Default
        }
    }
}

impl SqliteStore {
    pub fn create_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation> {
        let config = self.get_config()?;
        let preset = match preset_id.as_deref() {
            Some(pid) if !pid.trim().is_empty() => self.get_skill(pid)?,
            _ => None,
        };

        let resolved_title = title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                preset
                    .as_ref()
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "New Conversation".to_string())
            });

        let resolved_model = active_model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .or_else(|| preset.as_ref().map(|p| p.default_model.clone()))
            .unwrap_or(config.default_model);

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
            browser_profile_id: None,
            browser_control_state: BrowserControlState::Idle,
            browser_space_id: None,
            tags: Vec::new(),
            permission_mode: default_perm,
            reasoning_effort: default_effort,
            workspace_root: None,
            worktree_path: None,
            worktree_branch: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO conversations (
                id, title, active_model, preset_id, root_message_id,
                rolling_summary, browser_profile_id, browser_control_state,
                browser_space_id, tags_json, permission_mode, reasoning_effort, workspace_root,
                worktree_path, worktree_branch, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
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
                permission_mode_str(conversation.permission_mode),
                reasoning_effort_str(conversation.reasoning_effort),
                conversation.workspace_root,
                conversation.worktree_path,
                conversation.worktree_branch,
                conversation.created_at,
                conversation.updated_at,
            ],
        ).db()?;
        Ok(conversation)
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        let conn = self.lock_read_conn()?;
        let trimmed = query.map(str::trim).filter(|q| !q.is_empty());

        let mut conversations = Vec::new();
        if let Some(q) = trimmed {
            let pattern = format!("%{}%", q.to_lowercase());
            let mut stmt = conn.prepare(
                "SELECT DISTINCT c.id, c.title, c.active_model, c.preset_id,
                        c.root_message_id, c.rolling_summary,
                        c.browser_profile_id, c.browser_control_state,
                        c.tags_json, c.permission_mode, c.reasoning_effort,
                        c.workspace_root, c.worktree_path, c.worktree_branch,
                        c.created_at, c.updated_at, c.browser_space_id
                 FROM conversations c
                 LEFT JOIN message_nodes m ON m.conversation_id = c.id
                 WHERE LOWER(c.title) LIKE ?1
                    OR LOWER(COALESCE(m.content, '')) LIKE ?1
                    OR LOWER(COALESCE(c.tags_json, '[]')) LIKE ?1
                 ORDER BY c.updated_at DESC, c.created_at DESC",
            ).db()?;
            let rows = stmt.query_map(params![pattern], row_to_conversation).db()?;
            for row in rows {
                conversations.push(row.db()?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, title, active_model, preset_id,
                        root_message_id, rolling_summary,
                        browser_profile_id, browser_control_state,
                        tags_json, permission_mode, reasoning_effort,
                        workspace_root, worktree_path, worktree_branch,
                        created_at, updated_at, browser_space_id
                 FROM conversations
                 ORDER BY updated_at DESC, created_at DESC",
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
        conn.query_row(
            "SELECT id, title, active_model, preset_id,
                    root_message_id, rolling_summary,
                    browser_profile_id, browser_control_state,
                    tags_json, permission_mode, reasoning_effort,
                    workspace_root, worktree_path, worktree_branch,
                    created_at, updated_at, browser_space_id
             FROM conversations WHERE id = ?1",
            params![conversation_id],
            row_to_conversation,
        )
        .optional().db()?
        .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {conversation_id}")))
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
        ).db()?;
        Ok(conv)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Conversation title cannot be empty".to_string(),
            ));
        }
        self.update_conversation_meta(conversation_id, Some(clean), None, None, None)
    }

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        let clean = model.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Model ID cannot be empty".to_string(),
            ));
        }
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

    pub fn update_conversation_rolling_summary(
        &self,
        conversation_id: &str,
        summary: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = summary.map(str::trim).filter(|s| !s.is_empty());
        self.update_conversation_meta(conversation_id, None, None, None, Some(normalized))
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
                params![reasoning_effort_str(effort), now, conversation_id],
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

    pub fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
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
    let effort_raw: String = row.get(10)?;
    let tags: Vec<String> = match serde_json::from_str(&tags_raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            tracing::warn!(code = "STO-022", error = %err, "Failed to parse conversations.tags_json");
            Vec::new()
        }
    };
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
        tags,
        permission_mode: parse_permission_mode(&perm_raw),
        reasoning_effort: parse_reasoning_effort(&effort_raw),
        workspace_root: row.get(11)?,
        worktree_path: row.get(12)?,
        worktree_branch: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}
