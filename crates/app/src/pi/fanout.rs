//! 职责：在 `PiRuntime` 上实现 R15 多模型并行对比（Prompt Fanout），基于独立 Git worktree、OS 级沙箱与 M8 v2 结论解析运行 2..=4 分支并支持安全合入/丢弃。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `WorkspaceHost`、`store::SqliteStore`、`core::tools::routed_task_id` 与 `PiRuntime::run_ephemeral_turn`。
//! 核心不变量/约束：每个分支独占 `<data_dir>/worktrees/` 下独立 worktree 与沙箱白名单；`verification_status` 严格源自真实 `bash` 退出码；合入前强制创建安全检查点且清理后零残留。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use core::tools::routed_task_id::RoutedTaskId;
use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass,
    EventSink, FanoutBranchSummary, FanoutSessionView, GatewayReportedUsage, RunEvent,
    WorkspaceHost, WorktreeMergeOutcome,
};
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::bridge::bridged_tool_names;
use super::delegate::parse_structured_conclusion;
use super::runtime::{EphemeralTurnSpec, PiRuntime};

const MIN_FANOUT_TARGETS: usize = 2;
const MAX_FANOUT_TARGETS: usize = 4;
const MAX_FANOUT_CONCURRENCY: usize = 3;
const FANOUT_BRANCH_MAX_DURATION: Duration = Duration::from_secs(180);
const DISCARD_CANCEL_WAIT: Duration = Duration::from_secs(5);

struct ActiveFanoutControl {
    cancel_tx: watch::Sender<bool>,
    branch_run_ids: Vec<String>,
    done_rx: watch::Receiver<bool>,
}

/// Manages active R15 Prompt Fanout sessions, cancellation handles, and per-repo Git locks.
#[derive(Clone, Default)]
pub(crate) struct PiFanoutController {
    active: Arc<Mutex<HashMap<String, ActiveFanoutControl>>>,
    repo_locks: Arc<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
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
            Err(p) => p.into_inner(),
        };
        guard.remove(&self.session_id);
    }
}

struct ApprovalForwardingSink {
    inner: Arc<dyn EventSink>,
}

impl EventSink for ApprovalForwardingSink {
    fn emit(&self, event: RunEvent) {
        if matches!(
            event,
            RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::BrowserSpaceUpdated(_)
        ) {
            self.inner.emit(event);
        }
    }
}

impl PiFanoutController {
    async fn lock_repo(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock_arc = {
            let mut map = match self.repo_locks.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            Arc::clone(
                map.entry(key.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            )
        };
        lock_arc.lock_owned().await
    }

    pub(crate) fn get_fanout_session(
        &self,
        runtime: &PiRuntime,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        runtime
            .store()
            .get_fanout_session(session_id, conversation_id)
    }

    pub(crate) async fn start_prompt_fanout(
        &self,
        runtime: &PiRuntime,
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
        if !(MIN_FANOUT_TARGETS..=MAX_FANOUT_TARGETS).contains(&targets.len()) {
            return Err(AppError::InvalidInput(format!(
                "Prompt fanout requires between {MIN_FANOUT_TARGETS} and {MAX_FANOUT_TARGETS} agents (received {}).",
                targets.len()
            )));
        }
        for target in targets {
            runtime.store().require_offered_model(target)?;
        }

        let conv = runtime.store().get_conversation(conversation_id)?;
        let Some(active_dir) = resolve_active_workspace_path(&conv) else {
            return Err(AppError::InvalidInput(
                "Conversation has no bound workspace; bind a Git repository before starting Prompt Fanout."
                    .to_string(),
            ));
        };
        let host_arc = runtime.workspace_host().ok_or_else(|| {
            AppError::Internal("Workspace host is unavailable for Prompt Fanout.".to_string())
        })?;
        let host = host_arc.as_ref();

        let active_str = active_dir.to_string_lossy().into_owned();
        let base_root_str = conv
            .workspace_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| active_str.clone());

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
        let wt_parent = runtime.paths().data_dir.join("worktrees");
        let wt_parent_str = wt_parent.to_string_lossy().into_owned();

        let (base_cp, initial_branches) = {
            let _repo_guard = self.lock_repo(&active_str).await;
            let base_cp = host
                .create_checkpoint(conversation_id, &active_str, &format!("fanout-base-{sid}"))
                .await?;
            if let Err(err) = runtime.store().save_git_checkpoint(&base_cp) {
                tracing::warn!(
                    module = "WKS",
                    code = %err.code(),
                    session_id = %sid,
                    error = %err,
                    "Failed persisting fanout base checkpoint metadata to SQLite"
                );
            }

            let mut allocated: Vec<FanoutBranchSummary> = Vec::with_capacity(targets.len());
            for (idx, target) in targets.iter().enumerate() {
                let model_id = target.trim();
                let branch_name = format!("noexp/fanout/{sid}/agent-{}", idx + 1);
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
                            model_id: model_id.to_owned(),
                            branch_name: validated_branch,
                            worktree_path: wt_path,
                            status: "pending".to_string(),
                            reply: String::new(),
                            error: None,
                            verification_status: "pending".to_string(),
                            diff: String::new(),
                            changed_files: Vec::new(),
                            prompt_tokens: None,
                            completion_tokens: None,
                            total_tokens: None,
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
                                    module = "PI",
                                    code = "PI-044",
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
        let persisted = runtime.store().save_fanout_session(&initial_session)?;
        emit_fanout_task_update(
            sink.as_ref(),
            &persisted,
            BackgroundTaskStatus::Running,
            "running",
            format!(
                "Running {} parallel model branches",
                persisted.branches.len()
            ),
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
                Err(p) => p.into_inner(),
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

        let sem = Arc::new(Semaphore::new(MAX_FANOUT_CONCURRENCY));
        let shared_session = Arc::new(AsyncMutex::new(persisted));
        let mut join_set: JoinSet<()> = JoinSet::new();
        let delegate_name = bridged_tool_names().delegate.to_string();

        for (idx, run_id) in branch_run_ids.into_iter().enumerate() {
            let rt_c = runtime.clone();
            let ctrl_c = self.clone();
            let sink_c = Arc::clone(&sink);
            let sem_c = Arc::clone(&sem);
            let session_c = Arc::clone(&shared_session);
            let conv_id = conversation_id.to_string();
            let conv_mode = conv.permission_mode;
            let prompt_str = clean_prompt.to_string();
            let base_sha = base_cp.snapshot_ref.clone();
            let repo_root = active_str.clone();
            let sid_c = sid.clone();
            let cancel_rx_c = cancel_rx.clone();
            let del_tool = delegate_name.clone();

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
                    if let Err(err) = rt_c.store().save_fanout_session(&sess) {
                        tracing::warn!(
                            module = "PI",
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
                let fwd_sink: Arc<dyn EventSink> = Arc::new(ApprovalForwardingSink {
                    inner: Arc::clone(&sink_c),
                });
                let spec = EphemeralTurnSpec {
                    run_id: run_id.clone(),
                    conversation_id: conv_id,
                    model_id: model_id.clone(),
                    prompt: prompt_str,
                    append_system_prompts: vec![
                        "You are running inside an isolated Git worktree branch for parallel evaluation."
                            .to_string(),
                    ],
                    workspace_cwd: PathBuf::from(&wt_path),
                    workspace_root: Some(PathBuf::from(&wt_path)),
                    mode_override: Some(conv_mode),
                    exclude_tools: vec![del_tool],
                    timeout: FANOUT_BRANCH_MAX_DURATION,
                    cancel_rx: cancel_rx_c.clone(),
                };

                let exec_res = rt_c.run_ephemeral_turn(spec, fwd_sink).await;
                let elapsed_ms = branch_started.elapsed().as_millis() as u64;

                let (status, verification_status, reply, error, usage, duration_ms) = match exec_res
                {
                    Ok(out) if out.cancelled => (
                        "cancelled".to_string(),
                        "cancelled".to_string(),
                        out.content,
                        None,
                        out.reported_usage,
                        out.duration_ms,
                    ),
                    Ok(out) => {
                        let bash_ver = if out.bash_exit_codes.iter().any(|&c| c != 0) {
                            "failed".to_string()
                        } else if !out.bash_exit_codes.is_empty() {
                            "passed".to_string()
                        } else {
                            "unverified".to_string()
                        };
                        let (parsed_status, conclusion) = parse_structured_conclusion(&out.content);
                        match parsed_status.as_deref() {
                            Some("failed") => (
                                "failed".to_string(),
                                "failed".to_string(),
                                conclusion.clone(),
                                Some(if conclusion.is_empty() {
                                    "Model reported task failed".to_string()
                                } else {
                                    conclusion
                                }),
                                out.reported_usage,
                                out.duration_ms,
                            ),
                            Some("incomplete") => (
                                "incomplete".to_string(),
                                bash_ver,
                                conclusion,
                                None,
                                out.reported_usage,
                                out.duration_ms,
                            ),
                            Some("cancelled") => (
                                "cancelled".to_string(),
                                "cancelled".to_string(),
                                conclusion,
                                None,
                                out.reported_usage,
                                out.duration_ms,
                            ),
                            _ => (
                                "completed".to_string(),
                                bash_ver,
                                conclusion,
                                None,
                                out.reported_usage,
                                out.duration_ms,
                            ),
                        }
                    }
                    Err(err) => (
                        "failed".to_string(),
                        "failed".to_string(),
                        String::new(),
                        Some(err.to_string()),
                        GatewayReportedUsage::default(),
                        elapsed_ms,
                    ),
                };

                let (diff, changed_files) =
                    if !*cancel_rx_c.borrow() && Path::new(&wt_path).is_dir() {
                        if let Some(host_ref) = rt_c.workspace_host() {
                            let _git_guard = ctrl_c.lock_repo(&repo_root).await;
                            if Path::new(&wt_path).is_dir() {
                                match host_ref
                                    .git_diff_range(&wt_path, &base_sha, Some(&branch_name))
                                    .await
                                {
                                    Ok(pair) => pair,
                                    Err(err) => {
                                        tracing::warn!(
                                            module = "PI",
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
                b.prompt_tokens = usage.prompt_tokens;
                b.completion_tokens = usage.completion_tokens;
                b.total_tokens = usage.total_tokens;
                b.duration_ms = duration_ms;

                if let Err(err) = rt_c.store().save_fanout_session(&sess) {
                    tracing::warn!(
                        module = "PI",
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
        if let Ok(Some(latest)) = runtime.store().get_fanout_session(Some(&sid), None) {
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

        let saved = runtime.store().save_fanout_session(&final_session)?;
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

    pub(crate) async fn merge_fanout_branch(
        &self,
        runtime: &PiRuntime,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let Some(mut session) = runtime.store().get_fanout_session(Some(session_id), None)? else {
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

        let host_arc = runtime.workspace_host().ok_or_else(|| {
            AppError::Internal("Workspace host is unavailable for Prompt Fanout merge.".to_string())
        })?;
        let host = host_arc.as_ref();
        let _repo_guard = self.lock_repo(&session.workspace_root).await;

        let pre_cp = host
            .create_checkpoint(
                &session.conversation_id,
                &session.workspace_root,
                &format!("fanout-pre-merge-{}", session.session_id),
            )
            .await?;
        if let Err(err) = runtime.store().save_git_checkpoint(&pre_cp) {
            tracing::warn!(
                module = "PI",
                code = %err.code(),
                session_id = %session.session_id,
                error = %err,
                "Failed persisting fanout pre-merge safety checkpoint to SQLite"
            );
        }
        session.pre_merge_checkpoint_id = Some(pre_cp.id);

        let outcome = host
            .merge_worktree_branch(&session.workspace_root, &target_branch.branch_name)
            .await?;

        match outcome {
            WorktreeMergeOutcome::Merged => {
                remove_all_fanout_worktrees_and_branches(host, &session).await?;
                assert_zero_fanout_leftovers(host, &session).await?;
                session.status = "merged".to_string();
                session.merged_branch_id = Some(target_branch.branch_id);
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

        let saved = runtime.store().save_fanout_session(&session)?;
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

    pub(crate) async fn discard_fanout(
        &self,
        runtime: &PiRuntime,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let Some(mut session) = runtime.store().get_fanout_session(Some(session_id), None)? else {
            return Err(AppError::NotFound(format!(
                "Fanout session not found: {session_id}"
            )));
        };

        let active_wait = {
            let guard = match self.active.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            guard.get(session_id).map(|ctrl| {
                let _sent = ctrl.cancel_tx.send(true);
                (ctrl.branch_run_ids.clone(), ctrl.done_rx.clone())
            })
        };

        if let Some((run_ids, mut done_rx)) = active_wait {
            for rid in &run_ids {
                let _cancelled = runtime.cancel_run(rid);
            }
            if !*done_rx.borrow() {
                let wait_res = tokio::time::timeout(DISCARD_CANCEL_WAIT, done_rx.changed()).await;
                if wait_res.is_err() {
                    tracing::warn!(
                        module = "PI",
                        code = "PI-046",
                        session_id = %session_id,
                        "Timed out waiting for active fanout branches to stop before discard cleanup"
                    );
                }
            }
        }

        let host_arc = runtime.workspace_host().ok_or_else(|| {
            AppError::Internal(
                "Workspace host is unavailable for Prompt Fanout discard.".to_string(),
            )
        })?;
        let host = host_arc.as_ref();
        let _repo_guard = self.lock_repo(&session.workspace_root).await;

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

        let saved = runtime.store().save_fanout_session(&session)?;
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

pub(crate) fn resolve_active_workspace_path(conv: &kernel::Conversation) -> Option<PathBuf> {
    conv.worktree_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            conv.workspace_root
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(PathBuf::from)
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
        Some(u8::try_from(pct.min(100)).unwrap_or(100))
    };
    sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
        task_id: RoutedTaskId::Fanout(&session.session_id).task_id(),
        kind: BackgroundTaskKind::Workflow,
        title: format!("Prompt Fanout ({} agents)", session.branches.len()),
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
                module = "PI",
                code = "PI-044",
                session_id = %session.session_id,
                branch = %branch.branch_name,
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
        if let Err(err) = host
            .remove_worktree(&session.workspace_root, &wt, None)
            .await
        {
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
        return Err(AppError::coded(
            "PI-045",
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
