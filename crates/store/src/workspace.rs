//! 职责：管理对话级工作区与权限绑定、两阶段原子目录预置回执、Git 检查点（`git_checkpoints`）与终端历史（`terminal_history`）持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo` 与 `kernel::{Conversation, GitCheckpoint, PermissionMode, TerminalExecResult, WorkspaceProvisionStep}`。
//! 核心不变量/约束：工作区预置遵循两阶段提交与 `abandoned_workspace_receipts` 幂等清理；删除父对话时保持唯一共享工作区所有者。

use kernel::{
    AppError, AppResult, Conversation, ErrorClass, GitCheckpoint, PermissionMode,
    TerminalExecResult, WorkspaceProvisionStep,
};
use rusqlite::{params, Connection, Row, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::repo::{
    exec_bool, id_or_new, now_iso, opt_trimmed, query_one, query_opt, query_vec, require_non_empty,
    ts_or_now, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const CHECKPOINT_REPO: SqliteRepo<GitCheckpoint> = SqliteRepo {
    table: "git_checkpoints",
    pk: "id",
    cols: "id, conversation_id, label, snapshot_ref, files_changed, created_at",
    order_by: "created_at DESC, id DESC",
    label: "Git checkpoint",
    map: map_checkpoint,
};

pub(crate) fn parse_permission_mode(raw: &str) -> PermissionMode {
    PermissionMode::parse(raw).unwrap_or_else(|| {
        tracing::warn!(
            code = "STO-040",
            raw_mode = raw,
            "Unknown persisted permission_mode; defaulting to Collaborate"
        );
        PermissionMode::Collaborate
    })
}

fn map_checkpoint(row: &Row<'_>) -> AppResult<GitCheckpoint> {
    Ok(GitCheckpoint {
        id: row.col(0)?,
        conversation_id: row.col(1)?,
        label: row.col(2)?,
        snapshot_ref: row.col(3)?,
        files_changed: row.u32_col(4)?,
        created_at: row.col(5)?,
    })
}

fn workspace_owner(conn: &Connection, id: &str) -> AppResult<String> {
    query_one(
        conn,
        "SELECT COALESCE(workspace_owner_id, id) FROM conversations WHERE id = ?1",
        [id],
        || format!("Conversation not found: {id}"),
        |r| r.col(0),
    )
}

fn retain_abandoned_receipt(tx: &Transaction<'_>, owner: &str) -> AppResult<()> {
    tx.execute(
        "INSERT INTO abandoned_workspace_receipts(token, path)
         SELECT workspace_creation_token, workspace_root FROM conversations
         WHERE id = ?1 AND workspace_creation_token IS NOT NULL",
        [owner],
    )
    .db()
    .map(|_| ())
}

fn finish_workspace_receipt(
    conn: &mut Connection,
    id: &str,
    create: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
) -> AppResult<Option<String>> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .db()?;
    let Some((owner, path, token)) = query_opt(
        &tx,
        "SELECT w.id, w.workspace_root, w.workspace_creation_token FROM conversations c
         JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)
         WHERE c.id = ?1 AND w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NOT NULL",
        [id],
        |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?, r.col::<[u8; 16]>(2)?)),
    )?
    else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE conversations SET workspace_creation_token = NULL, updated_at = ?2 WHERE id = ?1",
        params![owner, now_iso()],
    )
    .db()?;
    create(&path, WorkspaceProvisionStep::RemoveReceipt(token))?;
    tx.execute(
        "INSERT OR REPLACE INTO recent_workspaces (path) VALUES (?1)",
        [&path],
    )
    .db()?;
    crate::conversations::sync_conv_search_fts(&tx, &owner)?;
    tx.commit().db()?;
    Ok(Some(path))
}

pub(crate) fn preserve_related_workspace(tx: &Transaction<'_>, id: &str) -> AppResult<()> {
    if let Some(successor) = query_opt(
        tx,
        "SELECT id FROM conversations WHERE workspace_owner_id = ?1 ORDER BY created_at, id LIMIT 1",
        [id],
        |r| r.col::<String>(0),
    )? {
        tx.execute(
            "UPDATE conversations SET workspace_owner_id = NULL,
             workspace_root = (SELECT workspace_root FROM conversations WHERE id = ?1),
             workspace_creation_pending = (SELECT workspace_creation_pending FROM conversations WHERE id = ?1),
             workspace_creation_token = (SELECT workspace_creation_token FROM conversations WHERE id = ?1)
             WHERE id = ?2",
            params![id, successor],
        )
        .db()?;
        tx.execute(
            "UPDATE conversations SET workspace_owner_id = ?2 WHERE workspace_owner_id = ?1",
            params![id, successor],
        )
        .db()?;
        crate::conversations::sync_conv_search_fts(tx, &successor)?;
    } else {
        retain_abandoned_receipt(tx, id)?;
    }
    Ok(())
}

pub(crate) fn bind_conversation_workspace(
    tx: &Transaction<'_>,
    conversation_id: &str,
    workspace_root: Option<&str>,
    worktree_path: Option<&str>,
    worktree_branch: Option<&str>,
) -> AppResult<()> {
    let (root, wt_path, wt_branch) = (
        opt_trimmed(workspace_root),
        opt_trimmed(worktree_path),
        opt_trimmed(worktree_branch),
    );
    let (now, owner) = (now_iso(), workspace_owner(tx, conversation_id)?);
    let prev_root: Option<String> = tx
        .query_row(
            "SELECT workspace_root FROM conversations WHERE id = ?1",
            [&owner],
            |r| r.get(0),
        )
        .db()?;
    if wt_path.is_some() && (root.is_none() || prev_root.as_deref() != root) {
        return Err(AppError::coded(
            "WKS-033",
            ErrorClass::UserFixable,
            "The workspace binding changed while creating the worktree. The current folder was kept; retry from that folder.",
        ));
    }
    let cleared_siblings = if prev_root.as_deref() != root || wt_path.is_none() {
        let sibs = query_vec(
            tx,
            "SELECT id FROM conversations WHERE id = ?1 OR workspace_owner_id = ?1",
            params![owner],
            |r| r.col::<String>(0),
        )?;
        tx.execute(
            "UPDATE conversations SET worktree_path = NULL, worktree_branch = NULL, updated_at = ?2 WHERE id = ?1 OR workspace_owner_id = ?1",
            params![owner, now],
        )
        .db()?;
        sibs
    } else {
        Vec::new()
    };
    retain_abandoned_receipt(tx, &owner)?;
    tx.execute(
        "UPDATE conversations SET workspace_creation_pending = 0, workspace_creation_token = NULL, workspace_root = ?1, updated_at = ?2 WHERE id = ?3",
        params![root, now, owner],
    )
    .db()?;
    if !exec_bool(
        tx,
        "UPDATE conversations SET worktree_path = ?1, worktree_branch = ?2, updated_at = ?3 WHERE id = ?4",
        params![wt_path, wt_branch, now, conversation_id],
    )? {
        return Err(AppError::NotFound(format!("Conversation not found: {conversation_id}")));
    }
    for sid in &cleared_siblings {
        crate::conversations::sync_conv_search_fts(tx, sid)?;
    }
    crate::conversations::sync_conv_search_fts(tx, &owner)?;
    if owner != conversation_id {
        crate::conversations::sync_conv_search_fts(tx, conversation_id)?;
    }
    if let Some(path) = root {
        tx.execute(
            "INSERT OR REPLACE INTO recent_workspaces (path) VALUES (?1)",
            [path],
        )
        .db()?;
    }
    Ok(())
}

impl SqliteStore {
    pub fn update_conversation_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
        worktree_path: Option<&str>,
        worktree_branch: Option<&str>,
    ) -> AppResult<Conversation> {
        self.in_tx(|tx| {
            bind_conversation_workspace(
                tx,
                conversation_id,
                workspace_root,
                worktree_path,
                worktree_branch,
            )
        })?;
        self.get_conversation(conversation_id)
    }

    pub fn bind_local_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
    ) -> AppResult<Conversation> {
        self.in_tx(|tx| {
            bind_conversation_workspace(tx, conversation_id, workspace_root, None, None)?;
            if workspace_root.is_some() {
                tx.execute(
                    "UPDATE conversations SET ssh_profile_id = NULL WHERE id = ?1",
                    [conversation_id],
                )
                .db()?;
            }
            Ok(())
        })?;
        self.get_conversation(conversation_id)
    }

    pub fn pending_workspace_root(&self, id: &str) -> AppResult<Option<String>> {
        self.with_read(|c| {
            query_opt(
                c,
                "SELECT w.workspace_root FROM conversations c JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)
                 WHERE c.id = ?1 AND (w.workspace_creation_pending = 1 OR w.workspace_creation_token IS NOT NULL)",
                [id],
                |r| r.col::<Option<String>>(0),
            )
            .map(Option::flatten)
        })
    }

    pub fn provision_workspace(
        &self,
        id: &str,
        proposed: &str,
        create: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<Option<String>> {
        let mut conn = self.lock_conn()?;
        let reservation = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let owner = workspace_owner(&reservation, id)?;
        let (root, pending, token): (Option<String>, bool, Option<[u8; 16]>) = reservation
            .query_row(
                "SELECT workspace_root, workspace_creation_pending, workspace_creation_token FROM conversations WHERE id = ?1",
                [&owner],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .db()?;
        if root.is_some() && !pending && token.is_none() {
            return Ok(None);
        }
        if token.is_none() {
            reservation
                .execute(
                    "UPDATE conversations SET workspace_root = COALESCE(workspace_root, ?2), workspace_creation_pending = 1, workspace_creation_token = ?3 WHERE id = ?1",
                    params![owner, proposed, Uuid::new_v4().into_bytes()],
                )
                .db()?;
        }
        reservation.commit().db()?;

        let publish = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let owner = workspace_owner(&publish, id)?;
        if let Some((path, tok)) = query_opt(
            &publish,
            "SELECT workspace_root, workspace_creation_token FROM conversations WHERE id = ?1 AND workspace_creation_pending = 1",
            [&owner],
            |r| Ok((r.col::<String>(0)?, r.col::<[u8; 16]>(1)?)),
        )? {
            create(&path, WorkspaceProvisionStep::Publish(tok))?;
            publish.execute("UPDATE conversations SET workspace_creation_pending = 0 WHERE id = ?1", [&owner]).db()?;
        }
        publish.commit().db()?;
        finish_workspace_receipt(&mut conn, id, create)
    }

    pub fn recover_published_workspaces(
        &self,
        create: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<()> {
        {
            let mut conn = self.lock_conn()?;
            let ids = query_vec(
                &conn,
                "SELECT id FROM conversations WHERE workspace_creation_pending = 0 AND workspace_creation_token IS NOT NULL",
                [],
                |r| r.col::<String>(0),
            )?;
            for id in ids {
                if let Err(err) = finish_workspace_receipt(&mut conn, &id, create) {
                    tracing::warn!(conversation_id = %id, code = %err.code(), %err, "The workspace receipt still needs cleanup; opening the workspace will retry");
                }
            }
        }
        self.discard_workspace_receipts(None, create)
    }

    pub fn discard_workspace_receipts(
        &self,
        report_path: Option<&str>,
        apply: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let abandoned = query_vec(
            &conn,
            "SELECT path, token FROM abandoned_workspace_receipts",
            [],
            |r| Ok((r.col::<String>(0)?, r.col::<[u8; 16]>(1)?)),
        )?;
        let mut pending_error = None;
        for (path, token) in abandoned {
            let step = (|| -> AppResult<()> {
                let tx = conn
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .db()?;
                if exec_bool(
                    &tx,
                    "DELETE FROM abandoned_workspace_receipts WHERE token = ?1",
                    [token],
                )? {
                    apply(&path, WorkspaceProvisionStep::Discard(token))?;
                }
                tx.commit().db()
            })();
            if let Err(err) = step {
                tracing::warn!(code = %err.code(), %path, %err, "Abandoned workspace receipt cleanup is pending");
                if report_path == Some(path.as_str()) {
                    pending_error = Some(
                        AppError::coded(
                            "WKS-035",
                            ErrorClass::UserFixable,
                            "The conversation change was saved. Cleanup of its previous workspace receipt will retry.",
                        )
                        .with_cause(err.to_string()),
                    );
                }
            }
        }
        pending_error.map_or(Ok(()), Err)
    }

    pub fn recent_workspace_roots(&self, limit: u32) -> AppResult<Vec<String>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT path FROM recent_workspaces ORDER BY visit_id DESC LIMIT ?1",
                [limit],
                |r| r.col(0),
            )
        })
    }

    pub fn update_conversation_permission(
        &self,
        conversation_id: &str,
        mode: PermissionMode,
    ) -> AppResult<Conversation> {
        let ok = self.with_conn(|c| {
            exec_bool(
                c,
                "UPDATE conversations SET permission_mode = ?1, updated_at = ?2 WHERE id = ?3",
                params![mode.as_str(), now_iso(), conversation_id],
            )
        })?;
        if !ok {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    pub fn list_git_checkpoints(&self, conversation_id: &str) -> AppResult<Vec<GitCheckpoint>> {
        self.with_read(|c| {
            CHECKPOINT_REPO.list_where(c, "conversation_id = ?1", params![conversation_id])
        })
    }

    pub fn save_git_checkpoint(&self, cp: &GitCheckpoint) -> AppResult<GitCheckpoint> {
        let (conv_id, snapshot_ref) = (cp.conversation_id.trim(), cp.snapshot_ref.trim());
        if conv_id.is_empty() || snapshot_ref.is_empty() {
            return Err(AppError::InvalidInput(
                "Git checkpoint conversation_id and snapshot_ref cannot be empty".into(),
            ));
        }
        let now = now_iso();
        let saved = GitCheckpoint {
            id: id_or_new(&cp.id, "cp-"),
            conversation_id: conv_id.to_string(),
            label: opt_trimmed(Some(&cp.label))
                .unwrap_or("Turn checkpoint")
                .to_string(),
            snapshot_ref: snapshot_ref.to_string(),
            files_changed: cp.files_changed,
            created_at: ts_or_now(&cp.created_at, &now),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO git_checkpoints (id, conversation_id, label, snapshot_ref, files_changed, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET label = excluded.label, snapshot_ref = excluded.snapshot_ref, files_changed = excluded.files_changed",
                params![saved.id, saved.conversation_id, saved.label, saved.snapshot_ref, i64::from(saved.files_changed), saved.created_at],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn save_terminal_history(
        &self,
        conversation_id: Option<&str>,
        res: &TerminalExecResult,
    ) -> AppResult<()> {
        let exec_id = id_or_new(&res.exec_id, "term-");
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO terminal_history (exec_id, conversation_id, cwd, command, exit_code, stdout, stderr, offloaded_ref_id, duration_ms, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(exec_id) DO UPDATE SET
                    exit_code = excluded.exit_code, stdout = excluded.stdout, stderr = excluded.stderr,
                    offloaded_ref_id = excluded.offloaded_ref_id, duration_ms = excluded.duration_ms",
                params![
                    exec_id, opt_trimmed(conversation_id), res.cwd, res.command, res.exit_code,
                    res.stdout, res.stderr, res.stored_output_id.as_deref(), i64::from(res.duration_ms), now_iso(),
                ],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>> {
        let Some(key) = opt_trimmed(Some(workspace_root)) else {
            return Ok(None);
        };
        self.with_read(|c| {
            query_opt(
                c,
                "SELECT config_sha256 FROM hook_approvals WHERE workspace_root = ?1",
                params![key],
                |r| r.col(0),
            )
        })
    }

    pub fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()> {
        let (key, sha) = (workspace_root.trim(), config_sha256.trim());
        if key.is_empty() || sha.is_empty() {
            return Err(AppError::InvalidInput(
                "Hook approval workspace_root and config_sha256 cannot be empty".into(),
            ));
        }
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO hook_approvals (workspace_root, config_sha256, approved_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(workspace_root) DO UPDATE SET config_sha256 = excluded.config_sha256, approved_at = excluded.approved_at",
                params![key, sha, now_iso()],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn has_conversation_file_edit_grant(&self, conversation_id: &str) -> AppResult<bool> {
        let Some(cid) = opt_trimmed(Some(conversation_id)) else {
            return Ok(false);
        };
        self.with_read(|c| {
            crate::repo::exists_by_id(c, "conversation_file_edit_grants", "conversation_id", cid)
        })
    }

    pub fn grant_conversation_file_edit(&self, conversation_id: &str) -> AppResult<()> {
        let cid = require_non_empty(
            conversation_id,
            "conversation_id cannot be empty for file-edit grant",
        )?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO conversation_file_edit_grants (conversation_id, granted_at) VALUES (?1, ?2)
                 ON CONFLICT(conversation_id) DO UPDATE SET granted_at = excluded.granted_at",
                params![cid, now_iso()],
            )
            .db()
            .map(|_| ())
        })
    }
}
