//! SQLite persistence for per-conversation workspace/permission bindings,
//! Git checkpoints, and managed local terminal execution history.

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, Conversation, GitCheckpoint, PermissionMode, TerminalExecResult,
    WorkspaceProvisionStep,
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

fn record_workspace_visit(tx: &Transaction<'_>, path: &str) -> AppResult<()> {
    tx.execute(
        "INSERT OR REPLACE INTO recent_workspaces (path) VALUES (?1)",
        [path],
    )
    .db()?;
    Ok(())
}

fn workspace_owner(conn: &Connection, id: &str) -> AppResult<String> {
    conn.query_row(
        "SELECT COALESCE(workspace_owner_id, id) FROM conversations WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .optional()
    .db()?
    .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {id}")))
}

fn finish_workspace_receipt(
    conn: &mut Connection,
    id: &str,
    create: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
) -> AppResult<Option<String>> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .db()?;
    let published: Option<(String, String, [u8; 16])> = tx.query_row(
        "SELECT w.id, w.workspace_root, w.workspace_creation_token FROM conversations c
         JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id)
         WHERE c.id = ?1 AND w.workspace_creation_pending = 0 AND w.workspace_creation_token IS NOT NULL",
        [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional().db()?;
    let Some((owner, path, token)) = published else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE conversations SET workspace_creation_token = NULL, updated_at = ?2 WHERE id = ?1",
        params![owner, Utc::now().to_rfc3339()],
    )
    .db()?;
    create(&path, WorkspaceProvisionStep::RemoveReceipt(token))?;
    record_workspace_visit(&tx, &path)?;
    tx.commit().db()?;
    Ok(Some(path))
}

fn discard_workspace_receipt(
    conn: &mut Connection,
    path: &str,
    token: [u8; 16],
    apply: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
) -> AppResult<()> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .db()?;
    if tx
        .execute(
            "DELETE FROM abandoned_workspace_receipts WHERE token = ?1",
            [token],
        )
        .db()?
        != 0
    {
        apply(path, WorkspaceProvisionStep::Discard(token))?;
    }
    tx.commit().db()
}

fn retain_abandoned_receipt(tx: &Transaction<'_>, owner: &str) -> AppResult<()> {
    tx.execute(
        "INSERT INTO abandoned_workspace_receipts(token, path)
         SELECT workspace_creation_token, workspace_root FROM conversations
         WHERE id = ?1 AND workspace_creation_token IS NOT NULL",
        [owner],
    )
    .db()?;
    Ok(())
}

/// Keep one binding owner when deleting a parent; related chat history and files survive.
pub(crate) fn preserve_related_workspace(tx: &Transaction<'_>, id: &str) -> AppResult<()> {
    let successor: Option<String> = tx.query_row(
        "SELECT id FROM conversations WHERE workspace_owner_id = ?1 ORDER BY created_at, id LIMIT 1",
        [id], |row| row.get(0),
    ).optional().db()?;
    if let Some(successor) = successor {
        tx.execute(
            "UPDATE conversations SET workspace_owner_id = NULL,
             workspace_root = (SELECT workspace_root FROM conversations WHERE id = ?1),
             workspace_creation_pending = (SELECT workspace_creation_pending FROM conversations WHERE id = ?1),
             workspace_creation_token = (SELECT workspace_creation_token FROM conversations WHERE id = ?1)
             WHERE id = ?2", params![id, successor],
        ).db()?;
        tx.execute(
            "UPDATE conversations SET workspace_owner_id = ?2 WHERE workspace_owner_id = ?1",
            params![id, successor],
        )
        .db()?;
    } else {
        retain_abandoned_receipt(tx, id)?;
    }
    Ok(())
}

/// The one binding path: sets the owner's folder, resets stale worktrees, retires a pending
/// receipt and records the folder as recently visited. Creation-with-folder and rebinding share it.
pub(crate) fn bind_conversation_workspace(
    tx: &Transaction<'_>,
    conversation_id: &str,
    workspace_root: Option<&str>,
    worktree_path: Option<&str>,
    worktree_branch: Option<&str>,
) -> AppResult<()> {
    let root = workspace_root.map(str::trim).filter(|s| !s.is_empty());
    let wt_path = worktree_path.map(str::trim).filter(|s| !s.is_empty());
    let wt_branch = worktree_branch.map(str::trim).filter(|s| !s.is_empty());
    let now = Utc::now().to_rfc3339();
    let owner = workspace_owner(tx, conversation_id)?;
    let previous_root: Option<String> = tx
        .query_row(
            "SELECT workspace_root FROM conversations WHERE id = ?1",
            [&owner],
            |row| row.get(0),
        )
        .db()?;
    if wt_path.is_some() && (root.is_none() || previous_root.as_deref() != root) {
        return Err(AppError::coded(
            "WKS-033", kernel::ErrorClass::UserFixable,
            "The workspace binding changed while creating the worktree. The current folder was kept; retry from that folder.",
        ));
    }
    if previous_root.as_deref() != root || wt_path.is_none() {
        tx.execute(
            "UPDATE conversations SET worktree_path = NULL, worktree_branch = NULL, updated_at = ?2
             WHERE id = ?1 OR workspace_owner_id = ?1",
            params![owner, now],
        )
        .db()?;
    }
    retain_abandoned_receipt(tx, &owner)?;
    tx.execute(
        "UPDATE conversations SET workspace_creation_pending = 0, workspace_creation_token = NULL, workspace_root = ?1, updated_at = ?2 WHERE id = ?3",
        params![root, now, owner],
    ).db()?;
    let affected = tx.execute(
        "UPDATE conversations SET worktree_path = ?1, worktree_branch = ?2, updated_at = ?3 WHERE id = ?4",
        params![wt_path, wt_branch, now, conversation_id],
    ).db()?;
    if affected == 0 {
        return Err(AppError::NotFound(format!(
            "Conversation not found: {conversation_id}"
        )));
    }
    if let Some(path) = root {
        record_workspace_visit(tx, path)?;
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
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        bind_conversation_workspace(
            &tx,
            conversation_id,
            workspace_root,
            worktree_path,
            worktree_branch,
        )?;
        tx.commit().db()?;
        drop(conn);
        self.get_conversation(conversation_id)
    }

    /// Binds the local folder the user chose. Choosing a folder also moves the conversation off
    /// its SSH server in the same transaction, so a failure leaves both bindings as they were.
    pub fn bind_local_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
    ) -> AppResult<Conversation> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        bind_conversation_workspace(&tx, conversation_id, workspace_root, None, None)?;
        if workspace_root.is_some() {
            tx.execute(
                "UPDATE conversations SET ssh_profile_id = NULL WHERE id = ?1",
                [conversation_id],
            )
            .db()?;
        }
        tx.commit().db()?;
        drop(conn);
        self.get_conversation(conversation_id)
    }

    pub(crate) fn pending_workspace_destination(&self, id: &str) -> AppResult<Option<String>> {
        self.lock_read_conn()?.query_row(
            "SELECT w.workspace_root FROM conversations c JOIN conversations w ON w.id = COALESCE(c.workspace_owner_id, c.id) WHERE c.id = ?1 AND (w.workspace_creation_pending = 1 OR w.workspace_creation_token IS NOT NULL)",
            [id], |row| row.get(0),
        ).optional().db()
    }

    /// Record the target and its nonce before touching the filesystem. Keep the nonce after
    /// publication until the user can receive an empty directory without its temporary receipt.
    pub(crate) fn provision_workspace_root(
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
        let (root, pending, token): (Option<String>, bool, Option<[u8; 16]>) = reservation.query_row(
            "SELECT workspace_root, workspace_creation_pending, workspace_creation_token FROM conversations WHERE id = ?1",
            [&owner], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).db()?;
        if root.is_some() && !pending && token.is_none() {
            return Ok(None);
        }
        if token.is_none() {
            // A pre-v024 pending destination keeps its path; an existing unmarked leaf is foreign.
            reservation
                .execute(
                    "UPDATE conversations SET workspace_root = COALESCE(workspace_root, ?2),
                 workspace_creation_pending = 1, workspace_creation_token = ?3 WHERE id = ?1",
                    params![owner, proposed, Uuid::new_v4().into_bytes()],
                )
                .db()?;
        }
        reservation.commit().db()?;

        let publish = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        // Between transactions a related chat may have inherited the reservation.
        let owner = workspace_owner(&publish, id)?;
        let pending: Option<(String, [u8; 16])> = publish
            .query_row(
                "SELECT workspace_root, workspace_creation_token FROM conversations
             WHERE id = ?1 AND workspace_creation_pending = 1",
                [&owner],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .db()?;
        if let Some((path, token)) = pending {
            create(&path, WorkspaceProvisionStep::Publish(token))?;
            publish
                .execute(
                    "UPDATE conversations SET workspace_creation_pending = 0 WHERE id = ?1",
                    [&owner],
                )
                .db()?;
        }
        publish.commit().db()?;
        finish_workspace_receipt(&mut conn, id, create)
    }

    /// A previously committed publication needs only its receipt removed. Never create a
    /// directory at startup. Unavailable media remain pending and can be retried from the chat.
    pub fn recover_published_workspaces(
        &self,
        create: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let ids = {
            let mut query = conn
                .prepare(
                    "SELECT id FROM conversations WHERE
                workspace_creation_pending = 0 AND workspace_creation_token IS NOT NULL",
                )
                .db()?;
            let rows = query.query_map([], |row| row.get::<_, String>(0)).db()?;
            rows.collect::<Result<Vec<_>, _>>().db()?
        };
        for id in ids {
            if let Err(error) = finish_workspace_receipt(&mut conn, &id, create) {
                tracing::warn!(conversation_id = %id, code = %error.code(), %error,
                    "The workspace receipt still needs cleanup; opening the workspace will retry");
            }
        }
        drop(conn);
        self.discard_workspace_receipts(None, create)
    }

    /// Rows have no conversation foreign key: deletion and release of the filesystem receipt
    /// are separate commits. Delete each row transactionally with its own idempotent cleanup.
    pub fn discard_workspace_receipts(
        &self,
        report_path: Option<&str>,
        apply: &dyn Fn(&str, WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let abandoned = {
            let mut query = conn
                .prepare("SELECT path, token FROM abandoned_workspace_receipts")
                .db()?;
            let rows = query
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, [u8; 16]>(1)?))
                })
                .db()?;
            rows.collect::<Result<Vec<_>, _>>().db()?
        };
        let mut pending_error = None;
        for (path, token) in abandoned {
            if let Err(error) = discard_workspace_receipt(&mut conn, &path, token, apply) {
                tracing::warn!(code = %error.code(), %path, %error, "Abandoned workspace receipt cleanup is pending");
                if report_path == Some(path.as_str()) {
                    pending_error = Some(AppError::coded("WKS-035", kernel::ErrorClass::UserFixable,
                        "The conversation change was saved. Cleanup of its previous workspace receipt will retry.")
                        .with_cause(error.to_string()));
                }
            }
        }
        match pending_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn recent_workspace_roots(&self, limit: u32) -> AppResult<Vec<String>> {
        let conn = self.lock_conn()?;
        let mut statement = conn
            .prepare("SELECT path FROM recent_workspaces ORDER BY visit_id DESC LIMIT ?1")
            .db()?;
        let paths = statement.query_map([limit], |row| row.get(0)).db()?;
        paths.collect::<rusqlite::Result<Vec<_>>>().db()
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
                params![mode.as_str(), now, conversation_id],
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
                res.stored_output_id.as_deref(),
                i64::from(res.duration_ms),
                now,
            ],
        )
        .db()?;
        Ok(())
    }

    // integration-test-hook: crates/core/tests/permissions_terminal.rs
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
                    stored_output_id: r.get(6)?,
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

    pub fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>> {
        let key = workspace_root.trim();
        if key.is_empty() {
            return Ok(None);
        }
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT config_sha256 FROM hook_approvals WHERE workspace_root = ?1")
            .db()?;
        let mut rows = stmt.query(params![key]).db()?;
        match rows.next().db()? {
            Some(row) => Ok(Some(row.get(0).db()?)),
            None => Ok(None),
        }
    }

    pub fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()> {
        let key = workspace_root.trim();
        let sha = config_sha256.trim();
        if key.is_empty() || sha.is_empty() {
            return Err(AppError::InvalidInput(
                "Hook approval workspace_root and config_sha256 cannot be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO hook_approvals (workspace_root, config_sha256, approved_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(workspace_root) DO UPDATE SET
                config_sha256 = excluded.config_sha256,
                approved_at = excluded.approved_at",
            params![key, sha, now],
        )
        .db()?;
        Ok(())
    }

    pub fn has_conversation_file_edit_grant(&self, conversation_id: &str) -> AppResult<bool> {
        let cid = conversation_id.trim();
        if cid.is_empty() {
            return Ok(false);
        }
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT 1 FROM conversation_file_edit_grants WHERE conversation_id = ?1")
            .db()?;
        let mut rows = stmt.query(params![cid]).db()?;
        Ok(rows.next().db()?.is_some())
    }

    pub fn grant_conversation_file_edit(&self, conversation_id: &str) -> AppResult<()> {
        let cid = conversation_id.trim();
        if cid.is_empty() {
            return Err(AppError::InvalidInput(
                "conversation_id cannot be empty for file-edit grant".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO conversation_file_edit_grants (conversation_id, granted_at)
             VALUES (?1, ?2)
             ON CONFLICT(conversation_id) DO UPDATE SET granted_at = excluded.granted_at",
            params![cid, now],
        )
        .db()?;
        Ok(())
    }

    pub fn get_skill_approval(
        &self,
        workspace_root: &str,
        skill_name: &str,
    ) -> AppResult<Option<String>> {
        let root = workspace_root.trim();
        let name = skill_name.trim().to_ascii_lowercase();
        if root.is_empty() || name.is_empty() {
            return Ok(None);
        }
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT skill_sha256 FROM workspace_skill_approvals
                 WHERE workspace_root = ?1 AND skill_name = ?2",
            )
            .db()?;
        let mut rows = stmt.query(params![root, name]).db()?;
        match rows.next().db()? {
            Some(row) => Ok(Some(row.get(0).db()?)),
            None => Ok(None),
        }
    }

    pub fn save_skill_approval(
        &self,
        workspace_root: &str,
        skill_name: &str,
        skill_sha256: &str,
    ) -> AppResult<()> {
        let root = workspace_root.trim();
        let name = skill_name.trim().to_ascii_lowercase();
        let sha = skill_sha256.trim();
        if root.is_empty() || name.is_empty() || sha.is_empty() {
            return Err(AppError::InvalidInput(
                "Skill approval workspace_root, skill_name, and skill_sha256 cannot be empty"
                    .to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO workspace_skill_approvals (workspace_root, skill_name, skill_sha256, approved_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(workspace_root, skill_name) DO UPDATE SET
                skill_sha256 = excluded.skill_sha256,
                approved_at = excluded.approved_at",
            params![root, name, sha, now],
        )
        .db()?;
        Ok(())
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
