//! 职责：在 `PiRuntime` 上实现 R15 多模型并行对比（Prompt Fanout），基于独立 Git worktree、OS 级沙箱与 M8 v2 结论解析运行 2..=4 分支并支持安全合入/丢弃。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `WorkspaceHost`、`store::SqliteStore`、`core::tools::routed_task_id` 与 `PiRuntime::run_ephemeral_turn`。
//! 核心不变量/约束：每个分支独占 `<data_dir>/worktrees/` 下独立 worktree；`verification_status` 严格源自真实 `bash` 退出码；合入前强制创建安全检查点且清理后零残留。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use core::tools::routed_task_id::RoutedTaskId;
use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass,
    EventSink, FanoutBranchSummary, FanoutSessionView, PermissionMode, RunEvent, WorkspaceHost,
    WorktreeMergeOutcome,
};
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::bridge::bridged_tool_names;
use super::delegate::parse_structured_conclusion;
use super::runner::resolve_active_workspace_path;
use super::runtime::{lock_std, EphemeralTurnSpec, PiRuntime};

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
        lock_std(&self.active).remove(&self.session_id);
    }
}

struct ApprovalForwardingSink(Arc<dyn EventSink>);

impl EventSink for ApprovalForwardingSink {
    fn emit(&self, event: RunEvent) {
        if matches!(
            event,
            RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::BrowserSpaceUpdated(_)
        ) {
            self.0.emit(event);
        }
    }
}

impl PiFanoutController {
    pub(super) async fn lock_repo(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock_arc = {
            let mut map = lock_std(&self.repo_locks);
            Arc::clone(
                map.entry(key.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            )
        };
        lock_arc.lock_owned().await
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_fanout_branch(
    rt: PiRuntime,
    sink: Arc<dyn EventSink>,
    sem: Arc<Semaphore>,
    session: Arc<AsyncMutex<FanoutSessionView>>,
    mode: PermissionMode,
    cancel_rx: watch::Receiver<bool>,
    idx: usize,
    run_id: String,
) {
    let Ok(_permit) = sem.acquire_owned().await else {
        return;
    };
    let (conv_id, prompt, repo_root, base_sha, model_id, branch_name, wt_path) = {
        let mut sess = session.lock().await;
        if sess.status == "discarded" {
            return;
        }
        let b = &mut sess.branches[idx];
        (b.status, b.verification_status) = ("running".into(), "running".into());
        let (mid, br, wt) = (
            b.model_id.clone(),
            b.branch_name.clone(),
            b.worktree_path.clone(),
        );
        if let Err(err) = rt.store().save_fanout_session(&sess) {
            tracing::warn!(module = "PI", code = %err.code(), session_id = %sess.session_id, error = %err, "Failed saving fanout branch status");
        }
        emit_fanout_progress(
            sink.as_ref(),
            &sess,
            BackgroundTaskStatus::Running,
            format!("Running branch {} ({mid})", idx + 1),
        );
        (
            sess.conversation_id.clone(),
            sess.prompt.clone(),
            sess.workspace_root.clone(),
            sess.base_sha.clone(),
            mid,
            br,
            wt,
        )
    };

    let started = Instant::now();
    let spec = EphemeralTurnSpec {
        run_id,
        conversation_id: conv_id,
        model_id: model_id.clone(),
        prompt,
        append_system_prompts: vec![
            "You are running inside an isolated Git worktree branch for parallel evaluation."
                .into(),
        ],
        workspace_cwd: PathBuf::from(&wt_path),
        workspace_root: Some(PathBuf::from(&wt_path)),
        mode_override: Some(mode),
        exclude_tools: vec![bridged_tool_names().delegate.to_string()],
        max_tool_steps: None,
        timeout: FANOUT_BRANCH_MAX_DURATION,
        cancel_rx: cancel_rx.clone(),
    };
    let exec_res = rt
        .run_ephemeral_turn(spec, Arc::new(ApprovalForwardingSink(Arc::clone(&sink))))
        .await;
    let elapsed_ms = started.elapsed().as_millis() as u64;

    let (diff, changed_files) = match (!*cancel_rx.borrow() && Path::new(&wt_path).is_dir())
        .then(|| rt.workspace_host())
        .flatten()
    {
        Some(host_ref) => {
            let _git_guard = rt.lock_repo(&repo_root).await;
            if Path::new(&wt_path).is_dir() {
                host_ref
                    .git_diff_range(&wt_path, &base_sha, Some(&branch_name))
                    .await
                    .unwrap_or_else(|err| {
                        tracing::warn!(module = "PI", code = %err.code(), branch = %branch_name, error = %err, "Failed computing git diff range for fanout branch");
                        (String::new(), Vec::new())
                    })
            } else {
                (String::new(), Vec::new())
            }
        }
        None => (String::new(), Vec::new()),
    };

    let mut sess = session.lock().await;
    if sess.status == "discarded" {
        return;
    }
    apply_branch_outcome(
        &mut sess.branches[idx],
        exec_res,
        elapsed_ms,
        diff,
        changed_files,
    );
    if let Err(err) = rt.store().save_fanout_session(&sess) {
        tracing::warn!(module = "PI", code = %err.code(), session_id = %sess.session_id, error = %err, "Failed saving fanout branch status");
    }
    emit_fanout_progress(
        sink.as_ref(),
        &sess,
        BackgroundTaskStatus::Running,
        format!("Branch {} ({model_id}) finished", idx + 1),
    );
}

impl PiRuntime {
    fn require_fanout_host(&self, what: &str) -> AppResult<Arc<dyn WorkspaceHost>> {
        self.workspace_host()
            .ok_or_else(|| AppError::Internal(format!("Workspace host is unavailable for {what}.")))
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.store().get_fanout_session(session_id, conversation_id)
    }

    pub async fn start_prompt_fanout(
        &self,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let clean_prompt = prompt.trim();
        if clean_prompt.is_empty() {
            return Err(AppError::InvalidInput(
                "Prompt fanout requires a non-empty prompt.".into(),
            ));
        }
        if !(MIN_FANOUT_TARGETS..=MAX_FANOUT_TARGETS).contains(&targets.len()) {
            return Err(AppError::InvalidInput(format!(
                "Prompt fanout requires between {MIN_FANOUT_TARGETS} and {MAX_FANOUT_TARGETS} agents (received {}).",
                targets.len()
            )));
        }
        for target in targets {
            self.store().require_offered_chat_model(target)?;
        }

        let conv = self.store().get_conversation(conversation_id)?;
        let active_dir = resolve_active_workspace_path(&conv).ok_or_else(|| {
            AppError::InvalidInput("Conversation has no bound workspace; bind a Git repository before starting Prompt Fanout.".into())
        })?;
        let host_arc = self.require_fanout_host("Prompt Fanout")?;
        let host = host_arc.as_ref();

        let active_str = active_dir.to_string_lossy().into_owned();
        let base_root = conv
            .workspace_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&active_str);
        if !host
            .inspect_workspace(base_root, conv.worktree_path.as_deref())
            .await?
            .is_git_repo
        {
            return Err(AppError::InvalidInput(format!(
                "Bound workspace '{active_str}' is not a Git repository; Prompt Fanout requires Git isolation and will not degrade."
            )));
        }

        let sid = format!("f{}", &Uuid::new_v4().simple().to_string()[..10]);
        let wt_parent = self
            .paths()
            .data_dir
            .join("worktrees")
            .to_string_lossy()
            .into_owned();

        let (base_cp, initial_branches) = {
            let _repo_guard = self.lock_repo(&active_str).await;
            let base_cp = host
                .create_checkpoint(conversation_id, &active_str, &format!("fanout-base-{sid}"))
                .await?;
            if let Err(err) = self.store().save_git_checkpoint(&base_cp) {
                tracing::warn!(module = "WKS", code = %err.code(), session_id = %sid, error = %err, "Failed persisting fanout base checkpoint");
            }

            let mut allocated = Vec::with_capacity(targets.len());
            for (idx, target) in targets.iter().enumerate() {
                let br_name = format!("noexp/fanout/{sid}/agent-{}", idx + 1);
                match host
                    .create_worktree_in(
                        &active_str,
                        &br_name,
                        Some(&wt_parent),
                        Some(&base_cp.snapshot_ref),
                    )
                    .await
                {
                    Ok((wt_path, validated_branch)) => allocated.push(FanoutBranchSummary {
                        branch_id: format!("{sid}-b{idx}"),
                        model_id: target.trim().to_owned(),
                        branch_name: validated_branch,
                        worktree_path: wt_path,
                        status: "pending".into(),
                        reply: String::new(),
                        error: None,
                        verification_status: "pending".into(),
                        diff: String::new(),
                        changed_files: Vec::new(),
                        prompt_tokens: None,
                        completion_tokens: None,
                        total_tokens: None,
                        duration_ms: 0,
                    }),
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
                                tracing::warn!(module = "PI", code = "PI-044", worktree = %prior.worktree_path, error = %rm_err, "Failed rolling back fanout worktree");
                            }
                        }
                        return Err(err);
                    }
                }
            }
            (base_cp, allocated)
        };

        let now = Utc::now().to_rfc3339();
        let persisted = self.store().save_fanout_session(&FanoutSessionView {
            session_id: sid.clone(),
            conversation_id: conversation_id.to_string(),
            workspace_root: active_str,
            prompt: clean_prompt.to_string(),
            base_checkpoint_id: base_cp.id,
            base_sha: base_cp.snapshot_ref,
            status: "running".into(),
            merged_branch_id: None,
            pre_merge_checkpoint_id: None,
            merge_outcome: None,
            branches: initial_branches,
            created_at: now.clone(),
            updated_at: now,
        })?;
        emit_fanout_progress(
            sink.as_ref(),
            &persisted,
            BackgroundTaskStatus::Running,
            format!(
                "Running {} parallel model branches",
                persisted.branches.len()
            ),
        );

        let branch_run_ids: Vec<String> = (0..persisted.branches.len())
            .map(|idx| format!("fanout-{sid}-{idx}"))
            .collect();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        lock_std(&self.inner.fanout.active).insert(
            sid.clone(),
            ActiveFanoutControl {
                cancel_tx,
                branch_run_ids: branch_run_ids.clone(),
                done_rx,
            },
        );
        let _active_guard = ActiveFanoutGuard {
            active: Arc::clone(&self.inner.fanout.active),
            session_id: sid.clone(),
            done_tx,
        };

        let shared_session = Arc::new(AsyncMutex::new(persisted));
        let sem = Arc::new(Semaphore::new(MAX_FANOUT_CONCURRENCY));
        let mut join_set: JoinSet<()> = JoinSet::new();
        for (idx, run_id) in branch_run_ids.into_iter().enumerate() {
            join_set.spawn(run_fanout_branch(
                self.clone(),
                Arc::clone(&sink),
                Arc::clone(&sem),
                Arc::clone(&shared_session),
                conv.permission_mode,
                cancel_rx.clone(),
                idx,
                run_id,
            ));
        }
        while let Some(res) = join_set.join_next().await {
            if let Err(join_err) = res {
                tracing::error!(module = "RUN", code = "RUN-901", session_id = %sid, error = %join_err, "Fanout branch task panicked or was aborted");
            }
        }

        let mut final_session = shared_session.lock().await.clone();
        if let Ok(Some(latest)) = self.store().get_fanout_session(Some(&sid), None) {
            if latest.status == "discarded" {
                return Ok(latest);
            }
        }
        let any_ok = final_session
            .branches
            .iter()
            .any(|b| matches!(b.status.as_str(), "completed" | "incomplete"));
        let all_canc = final_session
            .branches
            .iter()
            .all(|b| b.status == "cancelled");
        final_session.status = if all_canc {
            "cancelled"
        } else if any_ok {
            "completed"
        } else {
            "failed"
        }
        .into();

        let saved = self.store().save_fanout_session(&final_session)?;
        let bg_status = match saved.status.as_str() {
            "completed" => BackgroundTaskStatus::Completed,
            "cancelled" => BackgroundTaskStatus::Cancelled,
            _ => BackgroundTaskStatus::Failed,
        };
        emit_fanout_progress(
            sink.as_ref(),
            &saved,
            bg_status,
            format!("Prompt Fanout finished ({})", saved.status),
        );
        Ok(saved)
    }

    pub async fn merge_fanout_branch(
        &self,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let mut session = self
            .store()
            .get_fanout_session(Some(session_id), None)?
            .ok_or_else(|| AppError::NotFound(format!("Fanout session not found: {session_id}")))?;
        if session.status == "running" {
            return Err(AppError::InvalidInput(
                "Cannot merge a fanout branch while the session is still running.".into(),
            ));
        }
        if matches!(session.status.as_str(), "discarded" | "merged") {
            return Err(AppError::InvalidInput(format!(
                "Fanout session '{session_id}' is already '{}'.",
                session.status
            )));
        }

        let target = session
            .branches
            .iter()
            .find(|b| b.branch_id == branch_id)
            .cloned()
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "Fanout branch '{branch_id}' not found in session '{session_id}'"
                ))
            })?;
        if target.status != "completed" {
            return Err(AppError::InvalidInput(format!(
                "Cannot merge fanout branch '{branch_id}' with status '{}'.",
                target.status
            )));
        }

        let host_arc = self.require_fanout_host("Prompt Fanout merge")?;
        let host = host_arc.as_ref();
        let _repo_guard = self.lock_repo(&session.workspace_root).await;

        let pre_cp = host
            .create_checkpoint(
                &session.conversation_id,
                &session.workspace_root,
                &format!("fanout-pre-merge-{}", session.session_id),
            )
            .await?;
        if let Err(err) = self.store().save_git_checkpoint(&pre_cp) {
            tracing::warn!(module = "PI", code = %err.code(), session_id = %session.session_id, error = %err, "Failed persisting fanout pre-merge safety checkpoint");
        }
        session.pre_merge_checkpoint_id = Some(pre_cp.id);

        match host
            .merge_worktree_branch(&session.workspace_root, &target.branch_name)
            .await?
        {
            WorktreeMergeOutcome::Merged => {
                cleanup_and_verify_fanout(host, &session).await?;
                session.status = "merged".into();
                session.merged_branch_id = Some(target.branch_id);
                session.merge_outcome = Some(WorktreeMergeOutcome::Merged);
            }
            outcome @ WorktreeMergeOutcome::Conflict { .. } => {
                (session.status, session.merge_outcome) = ("conflict".into(), Some(outcome));
            }
            outcome @ WorktreeMergeOutcome::Failed { .. } => {
                (session.status, session.merge_outcome) = ("merge_failed".into(), Some(outcome));
            }
        }

        let saved = self.store().save_fanout_session(&session)?;
        let st = if saved.status == "merged" {
            BackgroundTaskStatus::Completed
        } else {
            BackgroundTaskStatus::Failed
        };
        emit_fanout_progress(
            sink.as_ref(),
            &saved,
            st,
            format!("Prompt Fanout merge outcome: {}", saved.status),
        );
        Ok(saved)
    }

    pub async fn discard_fanout(
        &self,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let mut session = self
            .store()
            .get_fanout_session(Some(session_id), None)?
            .ok_or_else(|| AppError::NotFound(format!("Fanout session not found: {session_id}")))?;

        let active_wait = lock_std(&self.inner.fanout.active)
            .get(session_id)
            .map(|ctrl| {
                let _sent = ctrl.cancel_tx.send(true);
                (ctrl.branch_run_ids.clone(), ctrl.done_rx.clone())
            });
        if let Some((run_ids, mut done_rx)) = active_wait {
            for rid in &run_ids {
                let _cancelled = self.cancel_run(rid);
            }
            if !*done_rx.borrow()
                && tokio::time::timeout(DISCARD_CANCEL_WAIT, done_rx.changed())
                    .await
                    .is_err()
            {
                tracing::warn!(module = "PI", code = "PI-046", session_id = %session_id, "Timed out waiting for active fanout branches to stop");
            }
        }

        let host_arc = self.require_fanout_host("Prompt Fanout discard")?;
        let _repo_guard = self.lock_repo(&session.workspace_root).await;
        if Path::new(&session.workspace_root).is_dir() {
            cleanup_and_verify_fanout(host_arc.as_ref(), &session).await?;
        }

        session.status = "discarded".into();
        for branch in &mut session.branches {
            if matches!(branch.status.as_str(), "pending" | "running") {
                (branch.status, branch.verification_status) =
                    ("cancelled".into(), "cancelled".into());
            }
        }

        let saved = self.store().save_fanout_session(&session)?;
        emit_fanout_progress(
            sink.as_ref(),
            &saved,
            BackgroundTaskStatus::Cancelled,
            "Prompt Fanout discarded and cleaned up".into(),
        );
        Ok(saved)
    }
}

fn apply_branch_outcome(
    b: &mut FanoutBranchSummary,
    exec_res: AppResult<super::turn_sub::EphemeralTurnOutcome>,
    elapsed_ms: u64,
    diff: String,
    changed_files: Vec<String>,
) {
    (b.diff, b.changed_files) = (diff, changed_files);
    let (st, ver, reply, err) = match exec_res {
        Ok(out) => {
            let u = &out.reported_usage;
            (
                b.prompt_tokens,
                b.completion_tokens,
                b.total_tokens,
                b.duration_ms,
            ) = (
                u.prompt_tokens,
                u.completion_tokens,
                u.total_tokens,
                out.duration_ms,
            );
            if out.cancelled {
                ("cancelled", "cancelled", out.content, None)
            } else {
                let bash_ver = if out.bash_exit_codes.iter().any(|&c| c != 0) {
                    "failed"
                } else if !out.bash_exit_codes.is_empty() {
                    "passed"
                } else {
                    "unverified"
                };
                let (parsed_status, conclusion) = parse_structured_conclusion(&out.content);
                match parsed_status.as_deref() {
                    Some("failed") => {
                        let msg = if conclusion.is_empty() {
                            "Model reported task failed".into()
                        } else {
                            conclusion.clone()
                        };
                        ("failed", "failed", conclusion, Some(msg))
                    }
                    Some("incomplete") => ("incomplete", bash_ver, conclusion, None),
                    Some("cancelled") => ("cancelled", "cancelled", conclusion, None),
                    _ => ("completed", bash_ver, conclusion, None),
                }
            }
        }
        Err(err) => {
            b.duration_ms = elapsed_ms;
            ("failed", "failed", String::new(), Some(err.to_string()))
        }
    };
    (b.status, b.verification_status, b.reply, b.error) = (st.into(), ver.into(), reply, err);
}

fn emit_fanout_progress(
    sink: &dyn EventSink,
    session: &FanoutSessionView,
    status: BackgroundTaskStatus,
    summary: String,
) {
    let total = session.branches.len();
    let finished = session
        .branches
        .iter()
        .filter(|b| !matches!(b.status.as_str(), "pending" | "running"))
        .count();
    let progress_pct = Some(
        finished
            .saturating_mul(100)
            .checked_div(total)
            .map_or(0, |pct| u8::try_from(pct.min(100)).unwrap_or(100)),
    );
    sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
        task_id: RoutedTaskId::Fanout(&session.session_id).task_id(),
        kind: BackgroundTaskKind::Workflow,
        title: format!("Prompt Fanout ({total} agents)"),
        status,
        conversation_id: Some(session.conversation_id.clone()),
        run_id: Some(session.session_id.clone()),
        progress_pct,
        stage: Some(session.status.clone()),
        log_summary: summary,
        started_at: session.created_at.clone(),
        updated_at: Utc::now().to_rfc3339(),
        cancellable: status == BackgroundTaskStatus::Running,
    }));
}

async fn cleanup_and_verify_fanout(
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
            tracing::warn!(module = "PI", code = "PI-044", session_id = %session.session_id, branch = %branch.branch_name, error = %err, "Failed removing fanout branch worktree");
            first_err = first_err.or(Some(err));
        }
    }
    let prefix = format!("noexp/fanout/{}/", session.session_id);
    let (extra_wts, extra_branches) = host
        .list_worktrees_and_branches(&session.workspace_root, &prefix)
        .await?;
    for wt in extra_wts {
        if let Err(e) = host
            .remove_worktree(&session.workspace_root, &wt, None)
            .await
        {
            first_err = first_err.or(Some(e));
        }
    }
    for br in extra_branches {
        if let Err(e) = host
            .remove_worktree(&session.workspace_root, "", Some(&br))
            .await
        {
            first_err = first_err.or(Some(e));
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }

    let (mut rem_wts, rem_branches) = host
        .list_worktrees_and_branches(&session.workspace_root, &prefix)
        .await?;
    for b in &session.branches {
        if !b.worktree_path.trim().is_empty()
            && Path::new(&b.worktree_path).exists()
            && !rem_wts.contains(&b.worktree_path)
        {
            rem_wts.push(b.worktree_path.clone());
        }
    }
    if !rem_wts.is_empty() || !rem_branches.is_empty() {
        return Err(AppError::coded(
            "PI-045",
            ErrorClass::Transient,
            format!(
                "Prompt fanout cleanup invariant violated for session '{}': {} worktree(s) and {} branch(es) remain",
                session.session_id,
                rem_wts.len(),
                rem_branches.len()
            ),
        ));
    }
    Ok(())
}
