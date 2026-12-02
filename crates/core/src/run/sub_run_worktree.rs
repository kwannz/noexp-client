//! R2 per-sub-run Git worktree setup, merge-back, and guaranteed cleanup
//! (`crates/core/src/run/sub_run_worktree.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::{
    AppResult, EventSink, RunPhase, Store, WorkspaceHost, WorktreeMergeOutcome,
};

use crate::guard::mode_policy::{mode_allows, ModeCapability};
use crate::run::concurrency::KeyedResourceLocks;
use crate::run::sub_run_resources::{emit_sub_phase, RunResourceRegistry};
use crate::run::workspace_hooks::resolve_active_workspace_dir;
use crate::tools::delegate::BuiltInRole;

/// Non-copyable ownership handle for a sub-run's isolated Git worktree (`<data_dir>/worktrees/<run_id>`).
#[derive(Debug)]
pub struct OwnedWorktreeHandle {
    run_id: String,
    parent_root: String,
    worktree_path: PathBuf,
    branch_name: String,
}

impl OwnedWorktreeHandle {
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn worktree_path(&self) -> &Path {
        &self.worktree_path
    }

    pub fn worktree_path_str(&self) -> String {
        self.worktree_path.to_string_lossy().into_owned()
    }
}

/// Returns true ONLY when the delegated role can mutate workspace files or run terminal commands.
/// Read-only roles (`Verifier`, `Researcher`, `ResearchScientist`) never create Git worktrees (R2).
pub fn role_needs_write_worktree(
    role: BuiltInRole,
    custom_allowlist: Option<&[String]>,
) -> bool {
    if let Some(list) = custom_allowlist {
        return list.iter().any(|t| {
            matches!(
                t.as_str(),
                "workspace_write_file" | "workspace_edit_file" | "workspace_terminal_exec"
            )
        });
    }
    matches!(
        role,
        BuiltInRole::Builder
            | BuiltInRole::SoftwareEngineer
            | BuiltInRole::General
            | BuiltInRole::Operator
            | BuiltInRole::OperationsSpecialist
    )
}

/// Sets up an isolated `<data_dir>/worktrees/<run_id>` worktree (branch `noexp/<run_id>`)
/// for write-capable sub-runs when the bound conversation workspace is a Git repo (R2 / U11 / U16).
///
/// - Read-only roles and modes without `ModeCapability::FileWrite` (Plan) return `Ok(None)`.
/// - Non-Git workspaces fall back to serial writes with an explicit user-facing notice + warning log.
/// - Parent uncommitted changes are captured via existing Round-3 `create_checkpoint` (U16).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare_sub_run_worktree(
    store: &dyn Store,
    workspace_host: Option<&dyn WorkspaceHost>,
    data_dir: Option<&Path>,
    resource_locks: &Arc<KeyedResourceLocks>,
    resources: &RunResourceRegistry,
    run_id: &str,
    conversation_id: &str,
    role: BuiltInRole,
    custom_allowlist: Option<&[String]>,
    sink: &dyn EventSink,
) -> AppResult<Option<OwnedWorktreeHandle>> {
    if !role_needs_write_worktree(role, custom_allowlist) {
        return Ok(None);
    }
    let Some(host) = workspace_host else {
        return Ok(None);
    };
    let conv = match store.get_conversation(conversation_id) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };
    if !mode_allows(conv.permission_mode, ModeCapability::FileWrite) {
        return Ok(None);
    }
    let Some(active_dir) = resolve_active_workspace_dir(&conv) else {
        return Ok(None);
    };
    let active_str = active_dir.to_string_lossy().into_owned();
    let base_root_str = match conv
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(r) => r.to_string(),
        None => active_str.clone(),
    };

    let status = host
        .inspect_workspace(&base_root_str, conv.worktree_path.as_deref())
        .await?;
    if !status.is_git_repo {
        tracing::warn!(
            module = "WKS",
            code = "WKS-041",
            run_id = %run_id,
            workspace = %active_str,
            "Workspace is not a Git repository; sub-run falling back to serial workspace writes"
        );
        emit_sub_phase(
            sink,
            run_id,
            conversation_id,
            RunPhase::CompilingPrompt,
            Some(
                "Workspace is not a Git repository; parallel worktree isolation unavailable, falling back to serial writes."
                    .to_string(),
            ),
        );
        return Ok(None);
    }

    // Serialize parent Git repo worktree creation & checkpoint snapshot to avoid .git/index.lock races.
    let repo_lock_key = format!("git:merge:{active_str}");
    let _repo_guard = resource_locks.lock_key(&repo_lock_key).await;

    // U16: Capture parent uncommitted changes via Round-3 create_checkpoint so sub-run starts from it.
    let base_ref = if status.dirty_count > 0 {
        let cp = host
            .create_checkpoint(conversation_id, &active_str, &format!("sub-run-{run_id}"))
            .await?;
        Some(cp.snapshot_ref)
    } else {
        None
    };

    let wt_parent = match data_dir {
        Some(d) => d.join("worktrees"),
        None => std::env::temp_dir().join("noexp-worktrees"),
    };
    let wt_parent_str = wt_parent.to_string_lossy().into_owned();
    let branch_name = format!("noexp/{run_id}");

    let (wt_path, validated_branch) = host
        .create_worktree_in(
            &active_str,
            &branch_name,
            Some(&wt_parent_str),
            base_ref.as_deref(),
        )
        .await?;

    resources.register_worktree(run_id, &active_str, &wt_path, &validated_branch);

    Ok(Some(OwnedWorktreeHandle {
        run_id: run_id.to_string(),
        parent_root: active_str,
        worktree_path: PathBuf::from(wt_path),
        branch_name: validated_branch,
    }))
}

/// Merges a sub-run's worktree branch back into the parent workspace when `accepted == true`,
/// then unconditionally removes the worktree and branch on every exit path (R2).
/// Serializes merge+removal per parent repository to prevent `.git/index.lock` races.
pub(crate) async fn finalize_sub_run_worktree(
    handle: OwnedWorktreeHandle,
    accepted: bool,
    workspace_host: Option<&dyn WorkspaceHost>,
    resource_locks: &Arc<KeyedResourceLocks>,
    resources: &RunResourceRegistry,
) -> Option<WorktreeMergeOutcome> {
    let Some(host) = workspace_host else {
        resources.unregister_worktree(&handle.run_id, &handle.worktree_path_str());
        return None;
    };

    let merge_key = format!("git:merge:{}", handle.parent_root);
    let _merge_guard = resource_locks.lock_key(&merge_key).await;

    let merge_outcome = if accepted {
        match host
            .merge_worktree_branch(&handle.parent_root, &handle.branch_name)
            .await
        {
            Ok(outcome) => Some(outcome),
            Err(err) => {
                tracing::warn!(
                    module = "WKS",
                    code = "WKS-042",
                    run_id = %handle.run_id,
                    branch = %handle.branch_name,
                    error = %err,
                    "Worktree merge back to parent failed"
                );
                Some(WorktreeMergeOutcome::Failed {
                    reason: err.to_string(),
                })
            }
        }
    } else {
        None
    };

    let wt_str = handle.worktree_path_str();
    if let Err(err) = host
        .remove_worktree(&handle.parent_root, &wt_str, Some(&handle.branch_name))
        .await
    {
        tracing::warn!(
            module = "WKS",
            code = "WKS-043",
            run_id = %handle.run_id,
            worktree = %wt_str,
            branch = %handle.branch_name,
            error = %err,
            "Failed removing sub-run worktree on exit"
        );
    }
    resources.unregister_worktree(&handle.run_id, &wt_str);
    merge_outcome
}

/// Applies an explicit `WorktreeMergeOutcome` (exhaustive match, no default fallback) onto
/// a completed sub-run's content and conflict list (R2).
pub(crate) fn apply_worktree_merge_outcome(
    outcome: WorktreeMergeOutcome,
    content: &mut String,
    merge_conflict_files: &mut Vec<String>,
) {
    match outcome {
        WorktreeMergeOutcome::Merged => {}
        WorktreeMergeOutcome::Conflict { files } => {
            *merge_conflict_files = files.clone();
            let note = format!(
                "\n\n[Worktree Merge Conflict] Changes were NOT auto-resolved. Conflicting files: {}",
                files.join(", ")
            );
            content.push_str(&note);
        }
        WorktreeMergeOutcome::Failed { reason } => {
            let note = format!("\n\n[Worktree Merge Failed] {reason}");
            content.push_str(&note);
        }
    }
}

impl crate::run::runner::RunEngine {
    /// Finalizes a deferred sub-run worktree (merging only when `accepted == true`, always removing
    /// the worktree & branch) and enforces `owned_resources(run_id) == 0` (R2).
    pub(crate) async fn finalize_deferred_sub_run_worktree(
        &self,
        handle: OwnedWorktreeHandle,
        accepted: bool,
    ) -> Option<WorktreeMergeOutcome> {
        let run_id = handle.run_id().to_string();
        let outcome = finalize_sub_run_worktree(
            handle,
            accepted,
            self.workspace_host.as_deref(),
            &self.resource_locks,
            &self.resources,
        )
        .await;
        let _leaked = self
            .resources
            .assert_and_cleanup_run_resources(
                &run_id,
                self.browser.as_ref(),
                self.workspace_host.as_deref(),
            )
            .await;
        outcome
    }
}
