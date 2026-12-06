//! 职责：管理对话主记录（`conversations`）、草稿乐观锁（`conversation_drafts`）、群聊成员（`conversation_bots`）与 SSH 别名（`ssh_hosts`）持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::workspace` 与 `kernel` 对应契约类型。
//! 核心不变量/约束：创建带目录对话与工作区绑定同事务完成；删除对话前移交共享工作区所有权；SSH 仅存别名，绝不存密码或私钥。

use std::collections::HashSet;
use std::path::Path;

use kernel::{
    error::DRAFT_REVISION_CONFLICT, AppError, AppResult, BrowserControlState, Conversation,
    ErrorClass, GroupBot, MessageNode, MessageRole, ReasoningEffort, SshHostConfig,
    StoredChatDraft,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::palaces_permissions::parse_control_state;
use crate::repo::{
    decode_or, exec_bool, exists_by_id, id_or_new, now_iso, opt_trimmed, query_one, query_vec,
    require_non_empty, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::workspace::{bind_conversation_workspace, parse_permission_mode};
use crate::DbResultExt;

const MAX_TITLE_CHARS: usize = 500;
const MAX_GROUP_MEMBERS: usize = 8;

const COLS: &str = "c.id, c.title, c.active_model, c.preset_id, c.root_message_id, c.browser_profile_id,
    c.browser_control_state, c.tags_json, c.permission_mode, c.reasoning_effort,
    CASE WHEN w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NULL THEN w.workspace_root END,
    c.worktree_path, c.worktree_branch, c.created_at, c.updated_at, c.browser_space_id,
    c.parent_conversation_id, c.fork_message_id, c.context_end_message_id, c.workspace_owner_id, c.ssh_profile_id,
    (SELECT COUNT(*) FROM conversation_bots b WHERE b.conversation_id = c.id)";

const FROM_JOIN: &str =
    "FROM conversations c LEFT JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)";

const SSH_REPO: SqliteRepo<SshHostConfig> = SqliteRepo {
    table: "ssh_hosts",
    pk: "id",
    cols: "id, alias, label, read_only_mode, updated_at, remote_dir",
    order_by: "label ASC, id ASC",
    label: "SSH host",
    map: map_ssh_host,
};

fn map_ssh_host(row: &Row<'_>) -> AppResult<SshHostConfig> {
    Ok(SshHostConfig {
        id: row.col(0)?,
        alias: row.col(1)?,
        label: row.col(2)?,
        read_only_mode: row.bool_col(3)?,
        updated_at: row.col(4)?,
        remote_dir: row.col(5)?,
    })
}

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
        group_bot_count: u32::try_from(row.col::<i64>(21)?.max(0)).unwrap_or(u32::MAX),
    })
}

pub(crate) fn blank_conversation(
    title: String,
    active_model: String,
    permission_mode: kernel::PermissionMode,
    reasoning_effort: ReasoningEffort,
    now: String,
) -> Conversation {
    Conversation {
        id: Uuid::new_v4().to_string(),
        title,
        active_model,
        skill_id: None,
        root_message_id: None,
        parent_conversation_id: None,
        fork_message_id: None,
        context_end_message_id: None,
        workspace_owner_id: None,
        browser_profile_id: None,
        browser_control_state: BrowserControlState::Idle,
        browser_space_id: None,
        tags: Vec::new(),
        permission_mode,
        reasoning_effort,
        workspace_root: None,
        worktree_path: None,
        worktree_branch: None,
        ssh_profile_id: None,
        group_bot_count: 0,
        created_at: now.clone(),
        updated_at: now,
    }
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
    .db()?;
    sync_conv_search_fts(tx, &c.id)
}

pub(crate) fn read_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> AppResult<Conversation> {
    query_one(
        conn,
        &format!("SELECT {COLS} {FROM_JOIN} WHERE c.id = ?1"),
        params![conversation_id],
        || format!("Conversation not found: {conversation_id}"),
        map_conversation,
    )
}

fn read_draft(conn: &Connection, conversation_id: &str) -> AppResult<StoredChatDraft> {
    conn.query_row(
        "SELECT COALESCE(d.text, ''), COALESCE(d.revision, 0)
         FROM conversations c LEFT JOIN conversation_drafts d ON d.conversation_id = c.id WHERE c.id = ?1",
        [conversation_id],
        |r| Ok(StoredChatDraft { text: r.get(0)?, revision: r.get(1)? }),
    )
    .optional()
    .db()?
    .ok_or_else(|| AppError::NotFound(format!("Conversation {conversation_id}")))
}

fn validate_group_bots(bots: &[GroupBot]) -> AppResult<()> {
    if bots.len() > MAX_GROUP_MEMBERS {
        return Err(AppError::InvalidInput(format!(
            "A group can have at most {MAX_GROUP_MEMBERS} members"
        )));
    }
    let (mut ids, mut names, mut palaces) = (HashSet::new(), HashSet::new(), HashSet::new());
    for bot in bots {
        let name = bot.name.trim();
        if bot.id.trim().is_empty() || name.is_empty() || bot.model_id.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Each group member needs an ID, a name and a model".into(),
            ));
        }
        if !ids.insert(bot.id.as_str()) {
            return Err(AppError::InvalidInput(format!(
                "Group member ID {} is used twice",
                bot.id
            )));
        }
        if !names.insert(name.to_lowercase()) {
            return Err(AppError::InvalidInput(format!(
                "Group member name {name} is used twice"
            )));
        }
        if let Some(palace) = opt_trimmed(bot.palace_id.as_deref()) {
            if !palaces.insert(palace) {
                return Err(AppError::InvalidInput(
                    "Two group members cannot share one memory palace".into(),
                ));
            }
        }
    }
    Ok(())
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

        let mut conv = blank_conversation(
            resolved_title,
            resolved_model,
            config.default_permission_mode,
            config.default_reasoning_effort,
            now_iso(),
        );
        conv.skill_id = preset.map(|p| p.id);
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
                let q_low = q.to_lowercase();
                if let Some(fts_phrase) = fts5_trigram_phrase(&q_low) {
                    list_conversations_fts_conn(c, &q_low, &fts_phrase)
                } else {
                    list_conversations_naive_conn(c, &q_low)
                }
            }
            None => query_vec(
                c,
                &format!("SELECT {COLS} {FROM_JOIN} ORDER BY c.updated_at DESC, c.created_at DESC"),
                [],
                map_conversation,
            ),
        })
    }

    // integration-test-hook: crates/store/tests/global_search.rs compares FTS5 trigram results against naive scan.
    pub fn list_conversations_naive_scan(
        &self,
        query: Option<&str>,
    ) -> AppResult<Vec<Conversation>> {
        self.with_read(|c| match opt_trimmed(query) {
            Some(q) => list_conversations_naive_conn(c, &q.to_lowercase()),
            None => query_vec(
                c,
                &format!("SELECT {COLS} {FROM_JOIN} ORDER BY c.updated_at DESC, c.created_at DESC"),
                [],
                map_conversation,
            ),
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
            .db()?;
            sync_conv_search_fts(c, &conv.id)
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
        if !self.with_conn(|c| exec_bool(c, &sql, params![val, now_iso(), conversation_id]))? {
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
            delete_search_fts_conv(tx, conversation_id)?;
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

    pub(crate) fn conversation_draft(&self, conversation_id: &str) -> AppResult<StoredChatDraft> {
        self.with_read(|c| read_draft(c, conversation_id))
    }

    pub fn save_conversation_draft(
        &self,
        conversation_id: &str,
        text: &str,
        expected_revision: u32,
    ) -> AppResult<StoredChatDraft> {
        self.in_immediate_tx(|tx| {
            let current = read_draft(tx, conversation_id)?;
            if current.text == text {
                return Ok(current);
            }
            if current.revision != expected_revision {
                return Err(AppError::coded(
                    DRAFT_REVISION_CONFLICT,
                    ErrorClass::UserFixable,
                    format!("Draft revision changed from {expected_revision} to {}.", current.revision),
                ));
            }
            let revision = current
                .revision
                .checked_add(1)
                .ok_or_else(|| AppError::Storage("Draft revision limit reached".into()))?;
            tx.execute(
                "INSERT INTO conversation_drafts (conversation_id, text, revision) VALUES (?1, ?2, ?3)
                 ON CONFLICT(conversation_id) DO UPDATE SET text = excluded.text, revision = excluded.revision",
                params![conversation_id, text, revision],
            )
            .db()?;
            Ok(StoredChatDraft {
                text: text.to_owned(),
                revision,
            })
        })
    }

    pub fn list_group_bots(&self, conversation_id: &str) -> AppResult<Vec<GroupBot>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT id, name, model_id, role, reasoning_effort, palace_id FROM conversation_bots WHERE conversation_id = ?1 ORDER BY position",
                params![conversation_id],
                |r| {
                    Ok(GroupBot {
                        id: r.col(0)?,
                        name: r.col(1)?,
                        model_id: r.col(2)?,
                        role: r.col(3)?,
                        reasoning_effort: read_reasoning_effort(r, 4).db()?,
                        palace_id: r.col(5)?,
                    })
                },
            )
        })
    }

    pub fn list_all_group_bot_palace_ids(&self) -> AppResult<std::collections::HashSet<String>> {
        let ids = self.with_read(|c| {
            query_vec(
                c,
                "SELECT DISTINCT palace_id FROM conversation_bots WHERE palace_id IS NOT NULL AND TRIM(palace_id) != ''",
                [],
                |r| r.col::<String>(0),
            )
        })?;
        Ok(ids.into_iter().map(|id| id.trim().to_owned()).collect())
    }

    pub fn save_group_bots(&self, conversation_id: &str, bots: &[GroupBot]) -> AppResult<()> {
        validate_group_bots(bots)?;
        self.in_tx(|tx| {
            if !exists_by_id(tx, "conversations", "id", conversation_id)? {
                return Err(AppError::NotFound(format!("Conversation not found: {conversation_id}")));
            }
            tx.execute(
                "DELETE FROM conversation_bots WHERE conversation_id = ?1",
                params![conversation_id],
            )
            .db()?;
            for (pos, bot) in bots.iter().enumerate() {
                let canonical_role = kernel::encode_bot_profile_meta(&bot.profile_meta());
                tx.execute(
                    "INSERT INTO conversation_bots (conversation_id, id, name, model_id, role, reasoning_effort, position, palace_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![conversation_id, bot.id, bot.name.trim(), bot.model_id.trim(), canonical_role, bot.reasoning_effort.as_str(), pos as i64, bot.palace_id],
                )
                .db()?;
            }
            Ok(())
        })
    }

    pub fn add_bot_reply(
        &self,
        conversation_id: &str,
        parent_id: &str,
        bot: &GroupBot,
        content: String,
    ) -> AppResult<MessageNode> {
        let mut n = crate::messages::blank_node(
            Uuid::new_v4().to_string(),
            conversation_id.into(),
            MessageRole::Assistant,
            content,
        );
        (n.parent_id, n.model, n.bot_id, n.created_at) = (
            Some(parent_id.into()),
            Some(bot.model_id.clone()),
            Some(bot.id.clone()),
            now_iso(),
        );
        self.insert_message_node(&n)
    }

    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        self.with_read(|c| SSH_REPO.list(c))
    }
    pub fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig> {
        self.with_read(|c| SSH_REPO.get(c, profile_id))
    }
    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.with_conn(|c| SSH_REPO.delete(c, profile_id))
    }

    pub fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig> {
        let alias = require_non_empty(&profile.alias, "SSH host alias cannot be empty")?;
        if alias.starts_with('-') || alias.chars().any(char::is_whitespace) {
            return Err(AppError::InvalidInput(
                "SSH host alias must not start with '-' or contain whitespace".into(),
            ));
        }
        let saved = SshHostConfig {
            id: id_or_new(&profile.id, ""),
            alias: alias.to_string(),
            label: opt_trimmed(Some(&profile.label))
                .unwrap_or(alias)
                .to_string(),
            read_only_mode: profile.read_only_mode,
            updated_at: now_iso(),
            remote_dir: profile.remote_dir.clone(),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO ssh_hosts (id, alias, label, read_only_mode, updated_at, remote_dir) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![saved.id, saved.alias, saved.label, i64::from(saved.read_only_mode), saved.updated_at, saved.remote_dir],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn session_index_projection(&self) -> SessionIndexProjection<'_> {
        SessionIndexProjection::new(self)
    }

    pub fn rebuild_session_search_fts(&self) -> AppResult<usize> {
        self.in_tx(|tx| {
            tx.execute("DELETE FROM session_search_fts", []).db()?;
            tx.execute(
                "INSERT INTO session_search_fts (rowid, conversation_id, content)
                 SELECT -rowid, id, title || char(31) || COALESCE(tags_json, '[]') || char(31)
                        || COALESCE(workspace_root, '') || char(31) || COALESCE(worktree_path, '')
                        || char(31) || COALESCE(worktree_branch, '')
                 FROM conversations",
                [],
            )
            .db()?;
            tx.execute(
                "INSERT INTO session_search_fts (rowid, conversation_id, content)
                 SELECT rowid, conversation_id, content FROM message_nodes",
                [],
            )
            .db()
        })
    }
}

pub struct SessionIndexProjection<'a>(&'a SqliteStore);

impl<'a> SessionIndexProjection<'a> {
    pub fn new(store: &'a SqliteStore) -> Self {
        Self(store)
    }

    pub fn rebuild_all(&self) -> AppResult<usize> {
        let cursors = self.0.with_read(|c| {
            query_vec(
                c,
                "SELECT conversation_id, jsonl_path FROM pi_projection_cursors ORDER BY updated_at ASC",
                [],
                |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
            )
        })?;
        for (conv_id, raw_path) in cursors {
            let p = Path::new(&raw_path);
            if p.is_file() {
                let _report = self.0.rebuild_pi_session_from_jsonl(&conv_id, p)?;
            }
        }
        self.0.rebuild_session_search_fts()
    }
}

pub(crate) fn fts5_trigram_phrase(q_lower: &str) -> Option<String> {
    if q_lower.chars().count() < 3 || q_lower.contains('\0') || q_lower.contains('\u{1f}') {
        return None;
    }
    Some(format!("\"{}\"", q_lower.replace('"', "\"\"")))
}

fn list_conversations_fts_conn(
    c: &Connection,
    q_low: &str,
    fts_phrase: &str,
) -> AppResult<Vec<Conversation>> {
    // Keep the hit set in SQLite: one prepared query, one bound phrase, no per-hit
    // String clones or variable-count IN list. Only conversation columns are projected.
    let sql = format!(
        "WITH hits AS MATERIALIZED (
            SELECT conversation_id, max(rowid > 0) AS message_hit
            FROM session_search_fts WHERE session_search_fts MATCH ?1
            GROUP BY conversation_id
         )
         SELECT {COLS}, COALESCE(h.message_hit, 0) {FROM_JOIN}
         LEFT JOIN hits h ON h.conversation_id = c.id
         WHERE c.id IN (
            SELECT conversation_id FROM hits
            UNION
            SELECT child.id FROM hits
            CROSS JOIN conversations child ON child.workspace_owner_id = hits.conversation_id
         )
         ORDER BY c.updated_at DESC, c.created_at DESC"
    );
    let rows = query_vec(c, &sql, params![fts_phrase], |r| {
        Ok((map_conversation(r)?, r.bool_col(22)?))
    })?;
    Ok(rows
        .into_iter()
        .filter(|(conv, message_hit)| {
            *message_hit
                || conv.title.to_lowercase().contains(q_low)
                || serde_json::to_string(&conv.tags)
                    .unwrap_or_else(|_| String::new())
                    .to_lowercase()
                    .contains(q_low)
                || [
                    conv.workspace_root.as_deref(),
                    conv.worktree_path.as_deref(),
                    conv.worktree_branch.as_deref(),
                ]
                .into_iter()
                .flatten()
                .any(|s| s.to_lowercase().contains(q_low))
        })
        .map(|(conv, _)| conv)
        .collect())
}

fn list_conversations_naive_conn(c: &Connection, q_low: &str) -> AppResult<Vec<Conversation>> {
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
    query_vec(c, &sql, params![q_low], map_conversation)
}

pub(crate) fn sync_conv_search_fts(conn: &Connection, conv_id: &str) -> AppResult<()> {
    if let Some((neg_rowid, doc)) = crate::repo::query_opt(
        conn,
        "SELECT -rowid, title || char(31) || COALESCE(tags_json, '[]') || char(31)
                || COALESCE(workspace_root, '') || char(31) || COALESCE(worktree_path, '')
                || char(31) || COALESCE(worktree_branch, '')
         FROM conversations WHERE id = ?1",
        params![conv_id],
        |r| Ok((r.col::<i64>(0)?, r.col::<String>(1)?)),
    )? {
        upsert_search_fts(conn, neg_rowid, conv_id, &doc)?;
    }
    Ok(())
}

pub(crate) fn upsert_search_fts(
    conn: &Connection,
    rowid: i64,
    conv_id: &str,
    content: &str,
) -> AppResult<()> {
    conn.execute(
        "DELETE FROM session_search_fts WHERE rowid = ?1",
        params![rowid],
    )
    .db()?;
    conn.execute(
        "INSERT INTO session_search_fts (rowid, conversation_id, content) VALUES (?1, ?2, ?3)",
        params![rowid, conv_id, content],
    )
    .db()
    .map(|_| ())
}

pub(crate) fn delete_search_fts_conv(conn: &Connection, conv_id: &str) -> AppResult<()> {
    conn.execute(
        "DELETE FROM session_search_fts WHERE rowid IN (
            SELECT rowid FROM message_nodes WHERE conversation_id = ?1
            UNION ALL
            SELECT -rowid FROM conversations WHERE id = ?1
         )",
        params![conv_id],
    )
    .db()
    .map(|_| ())
}
