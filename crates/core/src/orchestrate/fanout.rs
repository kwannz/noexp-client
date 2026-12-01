//! Layer 3 R15 Prompt Fanout / Multi-Model Parallel Comparison (`crates/core/src/orchestrate/fanout.rs`).
//!
//! Strictly reuses:
//! - Card 4 R2 parameterized worktrees (`WorkspaceHost::create_worktree_in`, `merge_worktree_branch`, `remove_worktree`)
//! - Card 5.5 R3 non-destructive checkpoints (`WorkspaceHost::create_checkpoint`)
//! - `RunEngine::execute_sub_run_with_worktree_control` (independent `RunGroundingLedger` + R1 macOS sandbox per branch)
//! - `AdaptiveConcurrency` (max 3 concurrent branches)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass,
    EventSink, FanoutBranchSummary, FanoutSessionView, RunEvent, WorkspaceHost,
    WorktreeMergeOutcome,
};

use crate::guard::grounding::RunGroundingLedger;
use crate::orchestrate::delegate_runner::parse_worker_v2_output;
use crate::run::runner::RunEngine;
use crate::run::sub_run::SubRunSpec;
use crate::run::workspace_hooks::{register_run_ledger, resolve_active_workspace_dir};
use crate::tools::delegate::{BuiltInRole, DelegateStatus};

const MIN_FANOUT_TARGETS: usize = 2;
const MAX_FANOUT_TARGETS: usize = 4;
const MAX_FANOUT_CONCURRENCY: usize = 3;
const FANOUT_BRANCH_MAX_STEPS: u32 = 12;
const FANOUT_BRANCH_MAX_DURATION: Duration = Duration::from_secs(180);
const DISCARD_CANCEL_WAIT: Duration = Duration::from_secs(5);

struct ActiveFanoutControl {
    cancel_tx: watch::Sender<bool>,
    branch_run_ids: Vec<String>,
    done_rx: watch::Receiver<bool>,
}

/// Manages active R15 Prompt Fanout sessions, cancellation handles, and worktree lifecycles.
#[derive(Clone, Default)]
pub struct FanoutController {
    active: Arc<Mutex<HashMap<String, ActiveFanoutControl>>>,
}

struct ActiveFanoutGuard {
    active: Arc<Mutex<HashMap<String, ActiveFanoutControl>>>,
    session_id: String,
    done_tx: watch::Sender<bool>,
}

impl Drop for ActiveFanoutGuard {
    fn drop(&mut self) {
        let _sent = self.done_tx.send(true);
        let mut guard = match self.active.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.remove(&self.session_id);
    }
}

fn sanitize_model_slug(model_id: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in model_id.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "model".to_string()
    } else {
        trimmed.to_string()
    }
}

fn emit_fanout_task_update(
    sink: &dyn EventSink,
    session: &FanoutSessionView,
    status: BackgroundTaskStatus,
    stage: &str,
    summary: String,
    cancellable: bool,
) {
    let total = session.branches.len();
    let finished = session
        .branches
        .iter()
        .filter(|b| b.status != "pending" && b.status != "running")
        .count();
    let progress_pct = if total == 0 {
        Some(0)
    } else {
        let pct = finished.saturating_mul(100) / total;
        let clamped = if pct > 100 { 100 } else { pct };
        match u8::try_from(clamped) {
            Ok(v) => Some(v),
            Err(_) => Some(100),
        }
    };
    sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
        task_id: format!("fanout:{}", session.session_id),
        kind: BackgroundTaskKind::Workflow,
        title: format!("Prompt Fanout ({} models)", session.branches.len()),
        status,
        conversation_id: Some(session.conversation_id.clone()),
        run_id: Some(session.session_id.clone()),
        progress_pct,
        stage: Some(stage.to_string()),
        log_summary: summary,
        started_at: session.created_at.clone(),
        updated_at: Utc::now().to_rfc3339(),
        cancellable,
    }));
}

fn session_branch_prefix(session_id: &str) -> String {
    format!("noexp/fanout/{session_id}/")
}

async fn remove_all_fanout_worktrees_and_branches(
    host: &dyn WorkspaceHost,
    session: &FanoutSessionView,
) -> AppResult<()> {
    let mut first_err: Option<AppError> = None;

    for branch in &session.branches {
        if let Err(err) = host
            .remove_worktree(
                &session.workspace_root,
                &branch.worktree_path,
                Some(&branch.branch_name),
            )
            .await
        {
            tracing::warn!(
                module = "WKS",
                code = "WKS-044",
                session_id = %session.session_id,
                branch = %branch.branch_name,
                worktree = %branch.worktree_path,
                error = %err,
                "Failed removing fanout branch worktree during cleanup"
            );
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }

    let prefix = session_branch_prefix(&session.session_id);
    let (extra_wts, extra_branches) = host
        .list_worktrees_and_branches(&session.workspace_root, &prefix)
        .await?;
    for wt in extra_wts {
        if let Err(err) = host.remove_worktree(&session.workspace_root, &wt, None).await {
            tracing::warn!(
                module = "WKS",
                code = "WKS-044",
                session_id = %session.session_id,
                worktree = %wt,
                error = %err,
                "Failed removing straggler fanout worktree"
            );
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }
    for br in extra_branches {
        if let Err(err) = host
            .remove_worktree(&session.workspace_root, "", Some(&br))
            .await
        {
            tracing::warn!(
                module = "WKS",
                code = "WKS-044",
                session_id = %session.session_id,
                branch = %br,
                error = %err,
                "Failed deleting straggler fanout branch"
            );
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }

    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

async fn assert_zero_fanout_leftovers(
    host: &dyn WorkspaceHost,
    session: &FanoutSessionView,
) -> AppResult<()> {
    let prefix = session_branch_prefix(&session.session_id);
    let (mut remaining_wts, remaining_branches) = host
        .list_worktrees_and_branches(&session.workspace_root, &prefix)
        .await?;
    for branch in &session.branches {
        if !branch.worktree_path.trim().is_empty() && Path::new(&branch.worktree_path).exists() {
            if !remaining_wts.iter().any(|p| p == &branch.worktree_path) {
                remaining_wts.push(branch.worktree_path.clone());
            }
        }
    }
    if !remaining_wts.is_empty() || !remaining_branches.is_empty() {
        tracing::error!(
            module = "WKS",
            code = "WKS-045",
            session_id = %session.session_id,
            remaining_fanout_worktrees = remaining_wts.len(),
            remaining_fanout_branches = remaining_branches.len(),
            worktrees = ?remaining_wts,
            branches = ?remaining_branches,
            "Prompt fanout cleanup invariant violated: leftover worktrees or branches remain"
        );
        return Err(AppError::coded(
            "WKS-045",
            ErrorClass::Transient,
            format!(
                "Prompt fanout cleanup invariant violated for session '{}': {} worktree(s) and {} branch(es) remain",
                session.session_id,
                remaining_wts.len(),
                remaining_branches.len()
            ),
        ));
    }
    Ok(())
}

impl FanoutController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_fanout_session(
        &self,
        runner: &RunEngine,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        runner.store.get_fanout_session(session_id, conversation_id)
    }

    /// Starts a 2..=4 model parallel comparison on isolated Git worktrees (M21 R15).
    pub async fn start_prompt_fanout(
        &self,
        runner: &RunEngine,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let clean_prompt = prompt.trim();
        if clean_prompt.is_empty() {
            return Err(AppError::InvalidInput(
                "Prompt fanout requires a non-empty prompt.".to_string(),
            ));
        }

        let clean_targets: Vec<String> = targets
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        if !(MIN_FANOUT_TARGETS..=MAX_FANOUT_TARGETS).contains(&clean_targets.len()) {
            return Err(AppError::InvalidInput(format!(
                "Prompt fanout requires between {MIN_FANOUT_TARGETS} and {MAX_FANOUT_TARGETS} target models (received {}).",
                clean_targets.len()
            )));
        }

        let conv = runner.store.get_conversation(conversation_id)?;
        let Some(active_dir) = resolve_active_workspace_dir(&conv) else {
            return Err(AppError::InvalidInput(
                "Conversation has no bound workspace; bind a Git repository before starting Prompt Fanout."
                    .to_string(),
            ));
        };
        let Some(host) = runner.workspace_host.as_deref() else {
            return Err(AppError::Internal(
                "Workspace host is unavailable for Prompt Fanout.".to_string(),
            ));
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

        let ws_status = host
            .inspect_workspace(&base_root_str, conv.worktree_path.as_deref())
            .await?;
        if !ws_status.is_git_repo {
            return Err(AppError::InvalidInput(format!(
                "Bound workspace '{}' is not a Git repository; Prompt Fanout requires Git isolation and will not degrade.",
                active_str
            )));
        }

        let sid = format!("f{}", &Uuid::new_v4().simple().to_string()[..10]);
        let wt_parent = match runner.data_dir.as_deref() {
            Some(d) => d.join("worktrees"),
            None => std::env::temp_dir().join("noexp-worktrees"),
        };
        let wt_parent_str = wt_parent.to_string_lossy().into_owned();

        // Step 1 + 2: Base checkpoint + N isolated worktrees under repo lock to prevent index.lock races.
        let (base_cp, initial_branches) = {
            let lock_key = format!("git:merge:{active_str}");
            let _repo_guard = runner.resource_locks.lock_key(&lock_key).await;

            let base_cp = host
                .create_checkpoint(conversation_id, &active_str, &format!("fanout-base-{sid}"))
                .await?;
            if let Err(err) = runner.store.save_git_checkpoint(&base_cp) {
                tracing::warn!(
                    module = "WKS",
                    code = %err.code(),
                    session_id = %sid,
                    error = %err,
                    "Failed persisting fanout base checkpoint metadata to SQLite"
                );
            }

            let mut allocated: Vec<FanoutBranchSummary> = Vec::with_capacity(clean_targets.len());
            for (idx, model_id) in clean_targets.iter().enumerate() {
                let slug = format!("{idx}-{}", sanitize_model_slug(model_id));
                let branch_name = format!("noexp/fanout/{sid}/{slug}");
                match host
                    .create_worktree_in(
                        &active_str,
                        &branch_name,
                        Some(&wt_parent_str),
                        Some(&base_cp.snapshot_ref),
                    )
                    .await
                {
                    Ok((wt_path, validated_branch)) => {
                        allocated.push(FanoutBranchSummary {
                            branch_id: format!("{sid}-b{idx}"),
                            model_id: model_id.clone(),
                            branch_name: validated_branch,
                            worktree_path: wt_path,
                            status: "pending".to_string(),
                            reply: String::new(),
                            error: None,
                            verification_status: "pending".to_string(),
                            diff: String::new(),
                            changed_files: Vec::new(),
                            prompt_tokens: 0,
                            completion_tokens: 0,
                            duration_ms: 0,
                        });
                    }
                    Err(err) => {
                        for prior in &allocated {
                            if let Err(rm_err) = host
                                .remove_worktree(
                                    &active_str,
                                    &prior.worktree_path,
                                    Some(&prior.branch_name),
                                )
                                .await
                            {
                                tracing::warn!(
                                    module = "WKS",
                                    code = "WKS-044",
                                    worktree = %prior.worktree_path,
                                    error = %rm_err,
                                    "Failed rolling back allocated fanout worktree after setup failure"
                                );
                            }
                        }
                        return Err(err);
                    }
                }
            }
            (base_cp, allocated)
        };

        let now = Utc::now().to_rfc3339();
        let initial_session = FanoutSessionView {
            session_id: sid.clone(),
            conversation_id: conversation_id.to_string(),
            workspace_root: active_str.clone(),
            prompt: clean_prompt.to_string(),
            base_checkpoint_id: base_cp.id.clone(),
            base_sha: base_cp.snapshot_ref.clone(),
            status: "running".to_string(),
            merged_branch_id: None,
            pre_merge_checkpoint_id: None,
            merge_outcome: None,
            branches: initial_branches,
            created_at: now.clone(),
            updated_at: now,
        };
        let persisted = runner.store.save_fanout_session(&initial_session)?;
        emit_fanout_task_update(
            sink.as_ref(),
            &persisted,
            BackgroundTaskStatus::Running,
            "running",
            format!("Running {} parallel model branches", persisted.branches.len()),
            true,
        );

        let branch_run_ids: Vec<String> = (0..persisted.branches.len())
            .map(|idx| format!("fanout-{sid}-{idx}"))
            .collect();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        {
            let mut guard = match self.active.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.insert(
                sid.clone(),
                ActiveFanoutControl {
                    cancel_tx,
                    branch_run_ids: branch_run_ids.clone(),
                    done_rx,
                },
            );
        }
        let _active_guard = ActiveFanoutGuard {
            active: Arc::clone(&self.active),
            session_id: sid.clone(),
            done_tx,
        };

        let config = runner.store.get_config()?;
        let max_conc = runner
            .concurrency
            .current_cap_for_gateway(&config.gateway_base_url)
            .clamp(1, MAX_FANOUT_CONCURRENCY);
        let sem = Arc::new(Semaphore::new(max_conc));
        let shared_session = Arc::new(AsyncMutex::new(persisted));
        let mut join_set: JoinSet<()> = JoinSet::new();

        for (idx, run_id) in branch_run_ids.into_iter().enumerate() {
            let runner_c = runner.clone();
            let sink_c = Arc::clone(&sink);
            let sem_c = Arc::clone(&sem);
            let session_c = Arc::clone(&shared_session);
            let conv_id = conversation_id.to_string();
            let prompt_str = clean_prompt.to_string();
            let base_sha = base_cp.snapshot_ref.clone();
            let repo_root = active_str.clone();
            let sid_c = sid.clone();
            let cancel_rx_c = cancel_rx.clone();

            join_set.spawn(async move {
                let _permit = match sem_c.acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => return,
                };

                let (model_id, branch_name, wt_path) = {
                    let mut sess = session_c.lock().await;
                    if sess.status == "discarded" {
                        return;
                    }
                    let b = &mut sess.branches[idx];
                    b.status = "running".to_string();
                    b.verification_status = "running".to_string();
                    let snapshot = (
                        b.model_id.clone(),
                        b.branch_name.clone(),
                        b.worktree_path.clone(),
                    );
                    if let Err(err) = runner_c.store.save_fanout_session(&sess) {
                        tracing::warn!(
                            module = "WKS",
                            code = %err.code(),
                            session_id = %sid_c,
                            error = %err,
                            "Failed saving fanout branch start status"
                        );
                    }
                    emit_fanout_task_update(
                        sink_c.as_ref(),
                        &sess,
                        BackgroundTaskStatus::Running,
                        "running",
                        format!("Running branch {} ({})", idx + 1, snapshot.0),
                        true,
                    );
                    snapshot
                };

                let branch_started = Instant::now();
                let parent_ledger_id = format!("fanout-parent-{sid_c}-{idx}");
                let branch_ledger = Arc::new(Mutex::new(RunGroundingLedger::new()));
                let ledger_guard = register_run_ledger(
                    &runner_c.run_ledgers,
                    &parent_ledger_id,
                    &branch_ledger,
                );
                let spec = SubRunSpec {
                    run_id: run_id.clone(),
                    // Unique per-branch parent_run_id registered with RAII guard ensures an isolated
                    // RunGroundingLedger per branch and zero entry leaks on any exit path.
                    parent_run_id: parent_ledger_id,
                    conversation_id: conv_id,
                    role: BuiltInRole::Builder,
                    custom_role: None,
                    task_brief: prompt_str,
                    model_id: model_id.clone(),
                    enable_thinking: false,
                    enable_browser: false,
                    parent_tainted_by_untrusted: false,
                    max_steps: FANOUT_BRANCH_MAX_STEPS,
                    max_duration: FANOUT_BRANCH_MAX_DURATION,
                    cancel_rx: cancel_rx_c.clone(),
                };

                let exec_res = runner_c
                    .execute_sub_run_with_worktree_control(
                        spec,
                        Arc::clone(&sink_c),
                        false,
                        Some(PathBuf::from(&wt_path)),
                    )
                    .await;
                drop(ledger_guard);
                let elapsed_ms = branch_started.elapsed().as_millis() as u64;

                let ledger_verification_status = {
                    let guard = match branch_ledger.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if !guard.failed_commands().is_empty() {
                        "failed".to_string()
                    } else if !guard.verified_commands().is_empty() {
                        "passed".to_string()
                    } else {
                        "unverified".to_string()
                    }
                };

                let (status, verification_status, reply, error, prompt_tokens, completion_tokens, duration_ms) =
                    match exec_res {
                        Ok(out) if out.cancelled => (
                            "cancelled".to_string(),
                            "cancelled".to_string(),
                            out.content,
                            None,
                            out.prompt_tokens,
                            out.completion_tokens,
                            out.duration_ms,
                        ),
                        Ok(out) => {
                            let parsed = parse_worker_v2_output(&out.content);
                            match parsed.reported_status {
                                Some(DelegateStatus::Failed) => (
                                    "failed".to_string(),
                                    "failed".to_string(),
                                    parsed.conclusion.clone(),
                                    if parsed.conclusion.is_empty() {
                                        Some("Model reported task failed".to_string())
                                    } else {
                                        Some(parsed.conclusion)
                                    },
                                    out.prompt_tokens,
                                    out.completion_tokens,
                                    out.duration_ms,
                                ),
                                Some(DelegateStatus::Incomplete) => (
                                    "incomplete".to_string(),
                                    ledger_verification_status,
                                    parsed.conclusion,
                                    None,
                                    out.prompt_tokens,
                                    out.completion_tokens,
                                    out.duration_ms,
                                ),
                                Some(DelegateStatus::Cancelled) => (
                                    "cancelled".to_string(),
                                    "cancelled".to_string(),
                                    parsed.conclusion,
                                    None,
                                    out.prompt_tokens,
                                    out.completion_tokens,
                                    out.duration_ms,
                                ),
                                Some(DelegateStatus::Completed) | None => (
                                    "completed".to_string(),
                                    ledger_verification_status,
                                    parsed.conclusion,
                                    None,
                                    out.prompt_tokens,
                                    out.completion_tokens,
                                    out.duration_ms,
                                ),
                            }
                        }
                        Err(err) => (
                            "failed".to_string(),
                            "failed".to_string(),
                            String::new(),
                            Some(err.to_string()),
                            0,
                            0,
                            elapsed_ms,
                        ),
                    };

                // Compute `git diff base_sha..branch` via drivers::workspace_git when not discarded.
                let (diff, changed_files) = if !*cancel_rx_c.borrow() && Path::new(&wt_path).is_dir()
                {
                    if let Some(host_ref) = runner_c.workspace_host.as_deref() {
                        let lock_key = format!("git:merge:{repo_root}");
                        let _git_guard = runner_c.resource_locks.lock_key(&lock_key).await;
                        if Path::new(&wt_path).is_dir() {
                            match host_ref
                                .git_diff_range(&wt_path, &base_sha, Some(&branch_name))
                                .await
                            {
                                Ok(pair) => pair,
                                Err(err) => {
                                    tracing::warn!(
                                        module = "WKS",
                                        code = %err.code(),
                                        session_id = %sid_c,
                                        branch = %branch_name,
                                        error = %err,
                                        "Failed computing git diff range for fanout branch"
                                    );
                                    (String::new(), Vec::new())
                                }
                            }
                        } else {
                            (String::new(), Vec::new())
                        }
                    } else {
                        (String::new(), Vec::new())
                    }
                } else {
                    (String::new(), Vec::new())
                };

                let mut sess = session_c.lock().await;
                if sess.status == "discarded" {
                    return;
                }
                let b = &mut sess.branches[idx];
                b.status = status;
                b.verification_status = verification_status;
                b.reply = reply;
                b.error = error;
                b.diff = diff;
                b.changed_files = changed_files;
                b.prompt_tokens = prompt_tokens;
                b.completion_tokens = completion_tokens;
                b.duration_ms = duration_ms;

                if let Err(err) = runner_c.store.save_fanout_session(&sess) {
                    tracing::warn!(
                        module = "WKS",
                        code = %err.code(),
                        session_id = %sid_c,
                        error = %err,
                        "Failed persisting completed fanout branch"
                    );
                }
                emit_fanout_task_update(
                    sink_c.as_ref(),
                    &sess,
                    BackgroundTaskStatus::Running,
                    "running",
                    format!("Branch {} ({model_id}) finished", idx + 1),
                    true,
                );
            });
        }

        while let Some(res) = join_set.join_next().await {
            if let Err(join_err) = res {
                tracing::error!(
                    module = "RUN",
                    code = "RUN-901",
                    session_id = %sid,
                    error = %join_err,
                    "Fanout branch task panicked or was aborted"
                );
            }
        }

        let mut final_session = shared_session.lock().await.clone();
        // Re-check store in case DiscardFanout raced and already marked the session discarded.
        if let Ok(Some(latest)) = runner.store.get_fanout_session(Some(&sid), None) {
            if latest.status == "discarded" {
                return Ok(latest);
            }
        }

        let any_completed = final_session
            .branches
            .iter()
            .any(|b| b.status == "completed" || b.status == "incomplete");
        let all_cancelled = final_session
            .branches
            .iter()
            .all(|b| b.status == "cancelled");
        final_session.status = if all_cancelled {
            "cancelled".to_string()
        } else if any_completed {
            "completed".to_string()
        } else {
            "failed".to_string()
        };

        let saved = runner.store.save_fanout_session(&final_session)?;
        let bg_status = if saved.status == "completed" {
            BackgroundTaskStatus::Completed
        } else if saved.status == "cancelled" {
            BackgroundTaskStatus::Cancelled
        } else {
            BackgroundTaskStatus::Failed
        };
        emit_fanout_task_update(
            sink.as_ref(),
            &saved,
            bg_status,
            &saved.status,
            format!("Prompt Fanout finished ({})", saved.status),
            false,
        );
        Ok(saved)
    }

    /// Merges the selected fanout branch after creating a mandatory pre-merge R3 safety checkpoint.
    /// On `WorktreeMergeOutcome::Merged`, removes 100% of fanout worktrees & branches and asserts zero leftovers.
    /// On `WorktreeMergeOutcome::Conflict { files }`, returns conflict details honestly without overwriting.
    pub async fn merge_fanout_branch(
        &self,
        runner: &RunEngine,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let Some(mut session) = runner.store.get_fanout_session(Some(session_id), None)? else {
            return Err(AppError::NotFound(format!(
                "Fanout session not found: {session_id}"
            )));
        };
        if session.status == "running" {
            return Err(AppError::InvalidInput(
                "Cannot merge a fanout branch while the session is still running.".to_string(),
            ));
        }
        if session.status == "discarded" || session.status == "merged" {
            return Err(AppError::InvalidInput(format!(
                "Fanout session '{session_id}' is already '{}'.",
                session.status
            )));
        }

        let Some(target_branch) = session
            .branches
            .iter()
            .find(|b| b.branch_id == branch_id)
            .cloned()
        else {
            return Err(AppError::NotFound(format!(
                "Fanout branch '{branch_id}' not found in session '{session_id}'"
            )));
        };
        if target_branch.status != "completed" {
            return Err(AppError::InvalidInput(format!(
                "Cannot merge fanout branch '{branch_id}' with status '{}'.",
                target_branch.status
            )));
        }

        let Some(host) = runner.workspace_host.as_deref() else {
            return Err(AppError::Internal(
                "Workspace host is unavailable for Prompt Fanout merge.".to_string(),
            ));
        };

        let lock_key = format!("git:merge:{}", session.workspace_root);
        let _repo_guard = runner.resource_locks.lock_key(&lock_key).await;

        // Hard Gate 1: Create pre-merge safety checkpoint on main workspace FIRST.
        // If this fails, abort merge immediately before touching the working tree.
        let pre_cp = host
            .create_checkpoint(
                &session.conversation_id,
                &session.workspace_root,
                &format!("fanout-pre-merge-{}", session.session_id),
            )
            .await?;
        if let Err(err) = runner.store.save_git_checkpoint(&pre_cp) {
            tracing::warn!(
                module = "WKS",
                code = %err.code(),
                session_id = %session.session_id,
                error = %err,
                "Failed persisting fanout pre-merge safety checkpoint to SQLite"
            );
        }
        session.pre_merge_checkpoint_id = Some(pre_cp.id.clone());

        // Step 2: Attempt merge via R2 merge_worktree_branch (never auto-resolves conflicts).
        let outcome = host
            .merge_worktree_branch(&session.workspace_root, &target_branch.branch_name)
            .await?;

        match outcome {
            WorktreeMergeOutcome::Merged => {
                remove_all_fanout_worktrees_and_branches(host, &session).await?;
                assert_zero_fanout_leftovers(host, &session).await?;
                session.status = "merged".to_string();
                session.merged_branch_id = Some(target_branch.branch_id.clone());
                session.merge_outcome = Some(WorktreeMergeOutcome::Merged);
            }
            WorktreeMergeOutcome::Conflict { files } => {
                session.status = "conflict".to_string();
                session.merge_outcome = Some(WorktreeMergeOutcome::Conflict { files });
            }
            WorktreeMergeOutcome::Failed { reason } => {
                session.status = "merge_failed".to_string();
                session.merge_outcome = Some(WorktreeMergeOutcome::Failed { reason });
            }
        }

        let saved = runner.store.save_fanout_session(&session)?;
        emit_fanout_task_update(
            sink.as_ref(),
            &saved,
            if saved.status == "merged" {
                BackgroundTaskStatus::Completed
            } else {
                BackgroundTaskStatus::Failed
            },
            &saved.status,
            format!("Prompt Fanout merge outcome: {}", saved.status),
            false,
        );
        Ok(saved)
    }

    /// Cancels any still-running fanout branches, removes 100% of fanout worktrees & branches,
    /// asserts zero leftovers, and marks the session discarded in SQLite.
    pub async fn discard_fanout(
        &self,
        runner: &RunEngine,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let Some(mut session) = runner.store.get_fanout_session(Some(session_id), None)? else {
            return Err(AppError::NotFound(format!(
                "Fanout session not found: {session_id}"
            )));
        };

        let active_wait = {
            let guard = match self.active.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.get(session_id).map(|ctrl| {
                let _sent = ctrl.cancel_tx.send(true);
                (ctrl.branch_run_ids.clone(), ctrl.done_rx.clone())
            })
        };

        if let Some((run_ids, mut done_rx)) = active_wait {
            for rid in &run_ids {
                let _cancelled = runner.cancel_run(rid);
            }
            if !*done_rx.borrow() {
                let wait_res = tokio::time::timeout(DISCARD_CANCEL_WAIT, done_rx.changed()).await;
                if wait_res.is_err() {
                    tracing::warn!(
                        module = "WKS",
                        code = "WKS-046",
                        session_id = %session_id,
                        "Timed out waiting for active fanout branches to stop before discard cleanup"
                    );
                }
            }
        }

        let Some(host) = runner.workspace_host.as_deref() else {
            return Err(AppError::Internal(
                "Workspace host is unavailable for Prompt Fanout discard.".to_string(),
            ));
        };

        let lock_key = format!("git:merge:{}", session.workspace_root);
        let _repo_guard = runner.resource_locks.lock_key(&lock_key).await;

        if Path::new(&session.workspace_root).is_dir() {
            remove_all_fanout_worktrees_and_branches(host, &session).await?;
            assert_zero_fanout_leftovers(host, &session).await?;
        }

        session.status = "discarded".to_string();
        for branch in &mut session.branches {
            if branch.status == "pending" || branch.status == "running" {
                branch.status = "cancelled".to_string();
                branch.verification_status = "cancelled".to_string();
            }
        }

        let saved = runner.store.save_fanout_session(&session)?;
        emit_fanout_task_update(
            sink.as_ref(),
            &saved,
            BackgroundTaskStatus::Cancelled,
            "discarded",
            "Prompt Fanout discarded and cleaned up".to_string(),
            false,
        );
        Ok(saved)
    }
}
