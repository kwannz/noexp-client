//! Unified real-time Background Task Tracker (`crates/app/src/background_tracker.rs`).
//!
//! Tracks all 7 in-flight and recent background task kinds:
//! `AgentRun | SubAgent | Schedule | Terminal | Ssh | Plugin | Workflow`.
//!
//! Every registration, progress update, or terminal transition immediately broadcasts
//! `RunEvent::BackgroundTaskUpdated(info)` via `EventSink`. Supports priority-sorted
//! listing (active first, then recent finished) and real per-kind cancellation hooks.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;

use core::{
    run::prepare::RunStartedResponse,
    tools::{routed_task_id::RoutedTaskId, ssh_manager::SshExecResult},
};
use kernel::{
    AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, EventSink,
    RetryMessageRequest, RunEvent, RunPhase, SendMessageRequest, WorkflowStage, WorkflowState,
};

use crate::wiring::AppContext;

const MAX_RECENT_TERMINAL_TASKS: usize = 48;

pub type CancelCallback = Arc<dyn Fn() -> bool + Send + Sync>;

struct TrackedEntry {
    info: BackgroundTaskInfo,
    /// Optional domain target identifier (e.g. `exec_id`, `run_id`, `conversation_id`, `plugin_id`).
    target_id: Option<String>,
    /// Optional synchronous cancellation trigger (e.g. `watch::Sender<bool>`, `runner.cancel_run`).
    cancel_fn: Option<CancelCallback>,
}

#[derive(Debug, Clone)]
pub struct CancelRoute {
    pub kind: BackgroundTaskKind,
    pub task_id: String,
    pub target_id: Option<String>,
    pub run_id: Option<String>,
    pub conversation_id: Option<String>,
    pub callback_triggered: bool,
}

#[derive(Default)]
struct TrackerState {
    entries: HashMap<String, TrackedEntry>,
}

/// Thread-safe unified registry of active & recent background tasks shared across `AppContext`.
#[derive(Default)]
pub struct BackgroundTaskTracker {
    state: Mutex<TrackerState>,
}

fn is_active_status(status: BackgroundTaskStatus) -> bool {
    matches!(
        status,
        BackgroundTaskStatus::Queued
            | BackgroundTaskStatus::Running
            | BackgroundTaskStatus::AwaitingApproval
    )
}

fn status_sort_rank(status: BackgroundTaskStatus) -> u8 {
    match status {
        BackgroundTaskStatus::Running => 0,
        BackgroundTaskStatus::AwaitingApproval => 1,
        BackgroundTaskStatus::Queued => 2,
        BackgroundTaskStatus::MayStillBeRunning => 3,
        BackgroundTaskStatus::Failed => 4,
        BackgroundTaskStatus::Cancelled => 5,
        BackgroundTaskStatus::Completed => 6,
    }
}

impl BackgroundTaskTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or upserts a task and broadcasts `RunEvent::BackgroundTaskUpdated`.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_task(
        &self,
        task_id: impl Into<String>,
        kind: BackgroundTaskKind,
        title: impl Into<String>,
        status: BackgroundTaskStatus,
        conversation_id: Option<String>,
        run_id: Option<String>,
        progress_pct: Option<u8>,
        stage: Option<String>,
        log_summary: impl Into<String>,
        cancellable: bool,
        target_id: Option<String>,
        cancel_fn: Option<CancelCallback>,
        sink: &dyn EventSink,
    ) -> BackgroundTaskInfo {
        let now = Utc::now().to_rfc3339();
        let id = task_id.into();
        let info = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let started_at = guard
                .entries
                .get(&id)
                .map(|existing| existing.info.started_at.clone())
                .unwrap_or_else(|| now.clone());
            let clamped_pct = progress_pct.map(|p| p.min(100));
            let info = BackgroundTaskInfo {
                task_id: id.clone(),
                kind,
                title: title.into(),
                status,
                conversation_id,
                run_id,
                progress_pct: clamped_pct,
                stage,
                log_summary: log_summary.into(),
                started_at,
                updated_at: now,
                cancellable: cancellable && is_active_status(status),
            };
            guard.entries.insert(
                id,
                TrackedEntry {
                    info: info.clone(),
                    target_id,
                    cancel_fn,
                },
            );
            prune_finished_locked(&mut guard);
            info
        };
        sink.emit(RunEvent::BackgroundTaskUpdated(info.clone()));
        info
    }

    /// Mirrors an externally emitted `BackgroundTaskInfo` (e.g. from `core::tools::workspace_tools`
    /// `workspace_terminal_exec`) into the tracker registry without re-emitting a duplicate event.
    /// Records a task reported by another owner through `background:task_updated`. The cancel
    /// target is the routed owner id for `bgcmd:`/`term:`/`fanout:` tasks and the run id otherwise.
    pub fn record_external_task(&self, mut info: BackgroundTaskInfo) {
        let target_id = match RoutedTaskId::parse(&info.task_id) {
            Some(routed) => Some(routed.owner_id().to_string()),
            None => info.run_id.clone(),
        };
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(existing) = guard.entries.get(&info.task_id) {
            info.started_at = existing.info.started_at.clone();
        }
        info.cancellable = info.cancellable && is_active_status(info.status);
        let id = info.task_id.clone();
        guard.entries.insert(
            id,
            TrackedEntry {
                info,
                target_id,
                cancel_fn: None,
            },
        );
        prune_finished_locked(&mut guard);
    }

    /// Updates status, progress, stage, run_id, or log summary of an existing task and broadcasts.
    #[allow(clippy::too_many_arguments)]
    pub fn update_task(
        &self,
        task_id: &str,
        status: Option<BackgroundTaskStatus>,
        progress_pct: Option<Option<u8>>,
        stage: Option<Option<String>>,
        log_summary: Option<String>,
        run_id: Option<Option<String>>,
        sink: &dyn EventSink,
    ) -> Option<BackgroundTaskInfo> {
        let updated = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let info_opt = if let Some(entry) = guard.entries.get_mut(task_id) {
                if let Some(st) = status {
                    entry.info.status = st;
                    if !is_active_status(st) {
                        entry.info.cancellable = false;
                        entry.cancel_fn = None;
                    }
                }
                if let Some(pct) = progress_pct {
                    entry.info.progress_pct = pct.map(|p| p.min(100));
                }
                if let Some(st) = stage {
                    entry.info.stage = st;
                }
                if let Some(summary) = log_summary {
                    entry.info.log_summary = summary;
                }
                if let Some(rid) = run_id {
                    entry.info.run_id = rid;
                }
                entry.info.updated_at = Utc::now().to_rfc3339();
                Some(entry.info.clone())
            } else {
                None
            };
            prune_finished_locked(&mut guard);
            info_opt
        };
        if let Some(ref info) = updated {
            sink.emit(RunEvent::BackgroundTaskUpdated(info.clone()));
        }
        updated
    }

    /// Marks an existing task as `Completed`, `Failed`, or `Cancelled` and broadcasts.
    pub fn finish_task(
        &self,
        task_id: &str,
        status: BackgroundTaskStatus,
        log_summary: impl Into<String>,
        sink: &dyn EventSink,
    ) -> Option<BackgroundTaskInfo> {
        let progress = if status == BackgroundTaskStatus::Completed {
            Some(Some(100))
        } else {
            None
        };
        let stage = match status {
            BackgroundTaskStatus::Completed => Some(Some("completed".to_string())),
            BackgroundTaskStatus::Failed => Some(Some("failed".to_string())),
            BackgroundTaskStatus::Cancelled => Some(Some("cancelled".to_string())),
            _ => None,
        };
        self.update_task(
            task_id,
            Some(status),
            progress,
            stage,
            Some(log_summary.into()),
            None,
            sink,
        )
    }

    /// Lists all tracked tasks ordered with active tasks (`Running`/`WaitingApproval`/`Queued`)
    /// first, then recent completed/failed/cancelled tasks newest-first.
    pub fn list_tasks(&self) -> Vec<BackgroundTaskInfo> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut items: Vec<BackgroundTaskInfo> =
            guard.entries.values().map(|e| e.info.clone()).collect();
        items.sort_by(|a, b| {
            let active_a = if is_active_status(a.status) { 0u8 } else { 1u8 };
            let active_b = if is_active_status(b.status) { 0u8 } else { 1u8 };
            active_a
                .cmp(&active_b)
                .then_with(|| status_sort_rank(a.status).cmp(&status_sort_rank(b.status)))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.task_id.cmp(&b.task_id))
        });
        items
    }

    /// Looks up an active cancellable task, triggers any registered synchronous cancel callback,
    /// and returns routing metadata so `AppContext` can execute async domain cancellation
    /// (such as `WorkspaceHost::cancel_terminal` or `WorkflowStage::Cancelled`).
    pub fn prepare_cancel(&self, task_id: &str) -> Option<CancelRoute> {
        let (route, callback) = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let entry = guard.entries.get(task_id)?;
            if !entry.info.cancellable || !is_active_status(entry.info.status) {
                return None;
            }
            (
                CancelRoute {
                    kind: entry.info.kind,
                    task_id: entry.info.task_id.clone(),
                    target_id: entry.target_id.clone(),
                    run_id: entry.info.run_id.clone(),
                    conversation_id: entry.info.conversation_id.clone(),
                    callback_triggered: false,
                },
                entry.cancel_fn.clone(),
            )
        };

        let mut route = route;
        if let Some(cb) = callback {
            route.callback_triggered = cb();
        }
        Some(route)
    }

    /// Returns all active task IDs bound to a given conversation (used when cancelling a workflow).
    pub fn active_tasks_for_conversation(
        &self,
        conversation_id: &str,
    ) -> Vec<(String, BackgroundTaskKind, Option<String>, Option<String>)> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .entries
            .values()
            .filter(|e| {
                is_active_status(e.info.status)
                    && e.info.conversation_id.as_deref() == Some(conversation_id)
            })
            .map(|e| {
                (
                    e.info.task_id.clone(),
                    e.info.kind,
                    e.target_id.clone(),
                    e.info.run_id.clone(),
                )
            })
            .collect()
    }
}

fn prune_finished_locked(state: &mut TrackerState) {
    let mut finished: Vec<(String, String)> = state
        .entries
        .iter()
        .filter(|(_, entry)| !is_active_status(entry.info.status))
        .map(|(id, entry)| (id.clone(), entry.info.updated_at.clone()))
        .collect();
    if finished.len() <= MAX_RECENT_TERMINAL_TASKS {
        return;
    }
    finished.sort_by(|a, b| b.1.cmp(&a.1));
    for (stale_id, _) in finished.into_iter().skip(MAX_RECENT_TERMINAL_TASKS) {
        state.entries.remove(&stale_id);
    }
}

impl AppContext {
    pub(crate) fn sync_workflow_background_task(
        &self,
        state: &WorkflowState,
        sink: &dyn EventSink,
    ) {
        let task_id = format!("wf:{}", state.conversation_id);
        let (status, pct, stage_name, cancellable) = match state.stage {
            WorkflowStage::Plan => (BackgroundTaskStatus::Running, Some(15), "plan", true),
            WorkflowStage::AwaitingApproval => (
                BackgroundTaskStatus::AwaitingApproval,
                Some(30),
                "awaiting_approval",
                true,
            ),
            WorkflowStage::Execute => (BackgroundTaskStatus::Running, Some(55), "execute", true),
            WorkflowStage::Verify => (BackgroundTaskStatus::Running, Some(80), "verify", true),
            WorkflowStage::Completed => (
                BackgroundTaskStatus::Completed,
                Some(100),
                "completed",
                false,
            ),
            WorkflowStage::Cancelled => (BackgroundTaskStatus::Cancelled, None, "cancelled", false),
        };
        let done_steps = state.steps.iter().filter(|s| s.done).count();
        let total_steps = state.steps.len();
        let title = if state.summary.trim().is_empty() {
            format!("Workflow ({stage_name})")
        } else {
            state.summary.trim().chars().take(72).collect()
        };
        let log_summary = if total_steps > 0 {
            format!(
                "Stage: {stage_name} · {done_steps}/{total_steps} steps done · {} verified cmds",
                state.verified_commands.len()
            )
        } else {
            format!("Stage: {stage_name}")
        };
        self.background_tracker.upsert_task(
            task_id,
            BackgroundTaskKind::Workflow,
            title,
            status,
            Some(state.conversation_id.clone()),
            None,
            pct,
            Some(stage_name.to_string()),
            log_summary,
            cancellable,
            Some(state.conversation_id.clone()),
            None,
            sink,
        );
    }

    pub(crate) async fn cancel_active_tasks_for_conversation(
        &self,
        conversation_id: &str,
        sink: &dyn EventSink,
    ) {
        let _stopped_bg = self
            .runner
            .background_commands()
            .stop_for_conversation(conversation_id);
        let active = self
            .background_tracker
            .active_tasks_for_conversation(conversation_id);
        for (task_id, kind, target_id, run_id) in active {
            if kind == BackgroundTaskKind::Workflow {
                continue;
            }
            let stopped = match kind {
                BackgroundTaskKind::Terminal => {
                    if let Some(exec_id) = target_id {
                        match self.cancel_terminal_command(&exec_id).await {
                            Ok(ok) => ok,
                            Err(err) => {
                                tracing::warn!(
                                    code = "WFL-004",
                                    exec_id = %exec_id,
                                    error = %err,
                                    "Failed to cancel terminal command during workflow cancellation"
                                );
                                false
                            }
                        }
                    } else {
                        false
                    }
                }
                BackgroundTaskKind::AgentRun
                | BackgroundTaskKind::SubAgent
                | BackgroundTaskKind::Schedule => {
                    let cb_ok = self
                        .background_tracker
                        .prepare_cancel(&task_id)
                        .is_some_and(|route| route.callback_triggered);
                    let run_ok = run_id
                        .or(target_id)
                        .is_some_and(|rid| self.runner.cancel_run(&rid));
                    cb_ok || run_ok
                }
                BackgroundTaskKind::Ssh | BackgroundTaskKind::Plugin => self
                    .background_tracker
                    .prepare_cancel(&task_id)
                    .is_some_and(|route| route.callback_triggered),
                BackgroundTaskKind::Workflow => continue,
            };

            if stopped {
                self.background_tracker.finish_task(
                    &task_id,
                    BackgroundTaskStatus::Cancelled,
                    "Cancelled with parent workflow",
                    sink,
                );
            } else {
                let reason = match kind {
                    BackgroundTaskKind::Ssh => {
                        "SSH remote command cannot be aborted mid-flight; may still be running"
                    }
                    BackgroundTaskKind::Plugin => {
                        "Plugin step cannot be aborted mid-flight; may still be running"
                    }
                    BackgroundTaskKind::Terminal
                    | BackgroundTaskKind::AgentRun
                    | BackgroundTaskKind::SubAgent
                    | BackgroundTaskKind::Schedule
                    | BackgroundTaskKind::Workflow => {
                        "Task could not be confirmed stopped; may still be running"
                    }
                };
                tracing::warn!(
                    code = "WFL-005",
                    task_id = %task_id,
                    kind = ?kind,
                    conversation_id = %conversation_id,
                    "{reason}"
                );
                self.background_tracker.update_task(
                    &task_id,
                    Some(BackgroundTaskStatus::MayStillBeRunning),
                    None,
                    Some(Some("may_still_be_running".to_string())),
                    Some(reason.to_string()),
                    None,
                    sink,
                );
            }
        }
    }

    pub fn list_background_tasks(&self) -> AppResult<Vec<BackgroundTaskInfo>> {
        let mut items = self.background_tracker.list_tasks();
        for active_bg in self.runner.background_commands().list_active() {
            if !items
                .iter()
                .any(|existing| existing.task_id == active_bg.task_id)
            {
                items.insert(0, active_bg);
            }
        }
        Ok(items)
    }

    pub async fn cancel_background_task(&self, task_id: &str) -> AppResult<bool> {
        let routed = RoutedTaskId::parse(task_id);
        if let Some(RoutedTaskId::Fanout(sid)) = routed {
            return match self.discard_fanout(sid, self.broadcast_sink()).await {
                Ok(_) => Ok(true),
                Err(kernel::AppError::NotFound(_)) => Ok(false),
                Err(err) => Err(err),
            };
        }
        if let Some(RoutedTaskId::BackgroundCommand(job_id)) = routed {
            let stopped = self.runner.background_commands().stop_job(job_id);
            let sink = self.broadcast_sink();
            if stopped {
                self.background_tracker.finish_task(
                    task_id,
                    BackgroundTaskStatus::Cancelled,
                    "Stopped by user",
                    sink.as_ref(),
                );
                return Ok(true);
            }
        }
        let Some(route) = self.background_tracker.prepare_cancel(task_id) else {
            return Ok(false);
        };
        let sink = self.broadcast_sink();
        let cancelled = match route.kind {
            BackgroundTaskKind::Terminal => {
                let exec_id = route
                    .target_id
                    .as_deref()
                    .or(routed.map(RoutedTaskId::owner_id))
                    .unwrap_or(task_id);
                if route.callback_triggered {
                    return Ok(true);
                }
                match &self.workspace_host {
                    Some(host) => host.cancel_terminal(exec_id).await?,
                    None => false,
                }
            }
            BackgroundTaskKind::AgentRun | BackgroundTaskKind::SubAgent => {
                let mut ok = route.callback_triggered;
                if let Some(ref rid) = route.run_id.or(route.target_id) {
                    if self.runner.cancel_run(rid) {
                        ok = true;
                    }
                }
                ok
            }
            BackgroundTaskKind::Schedule => {
                let mut ok = route.callback_triggered;
                if let Some(ref rid) = route.run_id {
                    if self.runner.cancel_run(rid) {
                        ok = true;
                    }
                }
                ok
            }
            BackgroundTaskKind::Workflow => {
                if let Some(ref cid) = route.conversation_id.or(route.target_id) {
                    let mut state = self.get_workflow_state(cid)?;
                    state.stage = WorkflowStage::Cancelled;
                    let saved = self.store.save_workflow_state(&state)?;
                    self.cancel_active_tasks_for_conversation(cid, sink.as_ref())
                        .await;
                    self.sync_workflow_background_task(&saved, sink.as_ref());
                    return Ok(true);
                }
                route.callback_triggered
            }
            BackgroundTaskKind::Plugin => {
                let mut ok = route.callback_triggered;
                if let Some(ref rid) = route.run_id.or(route.target_id) {
                    if self.runner.cancel_run(rid) {
                        ok = true;
                    }
                }
                // Let `execute_plugin_tool` emit the truthful final status (`Cancelled` on
                // cooperative ack vs `MayStillBeRunning` on unresponsive force-kill).
                return Ok(ok);
            }
            BackgroundTaskKind::Ssh => route.callback_triggered,
        };

        if cancelled {
            self.background_tracker.finish_task(
                task_id,
                BackgroundTaskStatus::Cancelled,
                "Cancelled by user",
                sink.as_ref(),
            );
        }
        Ok(cancelled)
    }

    /// Spawns a lightweight background loop forwarding `BackgroundTaskUpdated` and
    /// background scheduler lifecycle events (`AskRequired`, `AskResolved`,
    /// `Done`, `Error`) from `AppContext::subscribe_events()` into `sink` (Desktop Tauri shell).
    /// Interactive Desktop commands emit directly to `make_tauri_event_sink` without using
    /// `events_tx`, so this forwarder produces zero duplicate events.
    pub fn spawn_background_event_forwarder(&self, sink: Arc<dyn EventSink>) {
        let mut rx = self.subscribe_events_from(None).rx;
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(sequenced) => match sequenced.event {
                        ev @ (RunEvent::BackgroundTaskUpdated(_)
                        | RunEvent::AskRequired(_)
                        | RunEvent::AskResolved(_)
                        | RunEvent::Done(_)
                        | RunEvent::Error(_)
                        | RunEvent::QueueUpdated(_)
                        | RunEvent::UsageUpdate(_)) => sink.emit(ev),
                        RunEvent::Phase(_)
                        | RunEvent::Reasoning(_)
                        | RunEvent::Delta(_)
                        | RunEvent::AttemptReset(_)
                        | RunEvent::BrowserSpaceUpdated(_)
                        | RunEvent::SshStatusUpdated(_)
                        | RunEvent::MemoryRemembered(_)
                        | RunEvent::TerminalStreamChunk(_)
                        | RunEvent::ConversationWorkspaceCreated(_)
                        | RunEvent::ComputerControl(_)
                        | RunEvent::GroupRound(_)
                        | RunEvent::ConversationTitleUpdated(_) => {}
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Wraps an `EventSink` so `AgentRun` and delegated `SubAgent` phases/completions
    /// are automatically reflected in `BackgroundTaskTracker` and broadcast live.
    pub(crate) fn wrap_run_tracking_sink(
        &self,
        inner: Arc<dyn EventSink>,
        title: String,
    ) -> (Arc<dyn EventSink>, Arc<Mutex<Option<String>>>) {
        let root_run_id = Arc::new(Mutex::new(None));
        let wrapped: Arc<dyn EventSink> = Arc::new(AgentRunTrackingSink {
            tracker: Arc::clone(&self.background_tracker),
            inner,
            root_run_id: Arc::clone(&root_run_id),
            root_terminated: AtomicBool::new(false),
            title,
        });
        (wrapped, root_run_id)
    }

    pub(crate) fn send_message_tracked(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let title: String = req.content.trim().chars().take(60).collect();
        let label = if title.is_empty() {
            "Agent Run".to_string()
        } else {
            title
        };
        let (tracked_sink, root_slot) = self.wrap_run_tracking_sink(sink, label);
        let (started, start_gate) = self.runner.spawn_send_message_gated(req, tracked_sink)?;
        {
            let mut guard = root_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(started.run_id.clone());
        }
        start_gate.release();
        Ok(started)
    }

    pub(crate) fn retry_message_tracked(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let label = format!("Retry ({})", req.model);
        let (tracked_sink, root_slot) = self.wrap_run_tracking_sink(sink, label);
        let (started, start_gate) = self.runner.spawn_retry_message_gated(req, tracked_sink)?;
        {
            let mut guard = root_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(started.run_id.clone());
        }
        start_gate.release();
        Ok(started)
    }

    pub(crate) fn cancel_run_tracked(&self, run_id: &str) -> bool {
        let ok = self.runner.cancel_run(run_id);
        if ok {
            let sink = self.broadcast_sink();
            if self
                .background_tracker
                .finish_task(
                    &format!("run:{run_id}"),
                    BackgroundTaskStatus::Cancelled,
                    "Cancelled by user",
                    sink.as_ref(),
                )
                .is_none()
            {
                let _sub_finished = self.background_tracker.finish_task(
                    &format!("sub:{run_id}"),
                    BackgroundTaskStatus::Cancelled,
                    "Cancelled by user",
                    sink.as_ref(),
                );
            }
        }
        ok
    }

    pub(crate) fn track_ssh_start(
        &self,
        ssh_task_id: String,
        profile_id: &str,
        alias: &str,
        command: &str,
        conversation_id: Option<String>,
        sink: &dyn EventSink,
    ) -> (String, tokio::sync::watch::Receiver<bool>) {
        let cmd_preview: String = command.trim().chars().take(60).collect();
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let cancel_cb: CancelCallback = Arc::new(move || cancel_tx.send(true).is_ok());
        self.background_tracker.upsert_task(
            ssh_task_id.clone(),
            BackgroundTaskKind::Ssh,
            format!("SSH {alias}: {cmd_preview}"),
            BackgroundTaskStatus::Running,
            conversation_id,
            None,
            None,
            Some("running".to_string()),
            format!("Executing on {alias}"),
            true,
            Some(profile_id.to_string()),
            Some(cancel_cb),
            sink,
        );
        (ssh_task_id, cancel_rx)
    }

    pub(crate) fn track_ssh_finish(
        &self,
        ssh_task_id: &str,
        result: &AppResult<SshExecResult>,
        sink: &dyn EventSink,
    ) {
        match result {
            Ok(res) => {
                let st = if res.exit_code == 0 {
                    BackgroundTaskStatus::Completed
                } else {
                    BackgroundTaskStatus::Failed
                };
                self.background_tracker.finish_task(
                    ssh_task_id,
                    st,
                    format!("exit={}", res.exit_code),
                    sink,
                );
            }
            Err(err) => {
                let (st, stage, summary) = match err {
                    kernel::AppError::Cancelled(msg)
                        if !core::tools::ssh_manager::ssh_cancel_left_remote_running(msg) =>
                    {
                        (BackgroundTaskStatus::Cancelled, "cancelled", msg.clone())
                    }
                    kernel::AppError::Cancelled(_) => (
                        BackgroundTaskStatus::MayStillBeRunning,
                        "may_still_be_running",
                        "SSH remote command was detached on cancel and may still be running"
                            .to_string(),
                    ),
                    other => (BackgroundTaskStatus::Failed, "failed", other.to_string()),
                };
                self.background_tracker.update_task(
                    ssh_task_id,
                    Some(st),
                    None,
                    Some(Some(stage.to_string())),
                    Some(summary),
                    None,
                    sink,
                );
            }
        }
    }
}

struct AgentRunTrackingSink {
    tracker: Arc<BackgroundTaskTracker>,
    inner: Arc<dyn EventSink>,
    root_run_id: Arc<Mutex<Option<String>>>,
    root_terminated: AtomicBool,
    title: String,
}

impl EventSink for AgentRunTrackingSink {
    fn emit(&self, event: RunEvent) {
        match &event {
            RunEvent::Phase(p) => {
                let is_root = {
                    let mut guard = self
                        .root_run_id
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if guard.is_none() || self.root_terminated.swap(false, Ordering::AcqRel) {
                        *guard = Some(p.run_id.clone());
                    }
                    guard.as_deref() == Some(p.run_id.as_str())
                };
                if is_root && p.phase.is_terminal() {
                    self.root_terminated.store(true, Ordering::Release);
                }
                let (kind, task_id, title) = if is_root {
                    (
                        BackgroundTaskKind::AgentRun,
                        format!("run:{}", p.run_id),
                        self.title.clone(),
                    )
                } else {
                    (
                        BackgroundTaskKind::SubAgent,
                        format!("sub:{}", p.run_id),
                        format!(
                            "Sub-agent ({})",
                            p.run_id.chars().take(12).collect::<String>()
                        ),
                    )
                };
                let (status, stage, pct) = match p.phase {
                    RunPhase::Idle => (BackgroundTaskStatus::Queued, "idle", Some(0)),
                    RunPhase::CompilingPrompt => {
                        (BackgroundTaskStatus::Running, "compiling", Some(15))
                    }
                    RunPhase::Streaming => (BackgroundTaskStatus::Running, "streaming", Some(55)),
                    RunPhase::ExecutingTool => {
                        (BackgroundTaskStatus::Running, "executing_tool", Some(70))
                    }
                    RunPhase::AwaitingApproval => (
                        BackgroundTaskStatus::AwaitingApproval,
                        "awaiting_approval",
                        Some(75),
                    ),
                    RunPhase::SelfHealing => {
                        (BackgroundTaskStatus::Running, "self_healing", Some(65))
                    }
                    RunPhase::Completed => {
                        (BackgroundTaskStatus::Completed, "completed", Some(100))
                    }
                    RunPhase::Cancelled => (BackgroundTaskStatus::Cancelled, "cancelled", None),
                    RunPhase::Failed => (BackgroundTaskStatus::Failed, "failed", None),
                    RunPhase::Interrupted => (BackgroundTaskStatus::Failed, "interrupted", None),
                };
                let summary = p
                    .detail
                    .clone()
                    .unwrap_or_else(|| format!("Phase: {stage}"));
                self.tracker.upsert_task(
                    task_id,
                    kind,
                    title,
                    status,
                    Some(p.conversation_id.clone()),
                    Some(p.run_id.clone()),
                    pct,
                    Some(stage.to_string()),
                    summary,
                    true,
                    Some(p.run_id.clone()),
                    None,
                    self.inner.as_ref(),
                );
                // Keep sub-agent phase events inside `BackgroundTaskTracker` so they never
                // clobber the parent conversation bubble's `harnessPhase` indicator.
                if !is_root {
                    return;
                }
            }
            RunEvent::BackgroundTaskUpdated(info) => {
                self.tracker.record_external_task(info.clone());
            }
            RunEvent::Done(d) => {
                self.tracker.finish_task(
                    &format!("run:{}", d.run_id),
                    BackgroundTaskStatus::Completed,
                    match d.usage.as_ref().and_then(|usage| usage.total_tokens) {
                        Some(tokens) => format!("{tokens} tokens"),
                        None => String::new(),
                    },
                    self.inner.as_ref(),
                );
            }
            RunEvent::Error(e) if e.terminal => {
                self.tracker.finish_task(
                    &format!("run:{}", e.run_id),
                    BackgroundTaskStatus::Failed,
                    e.message.clone(),
                    self.inner.as_ref(),
                );
            }
            _ => {}
        }
        self.inner.emit(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{BackgroundTaskKind, BackgroundTaskStatus, EventSink, RunEvent};

    struct NoopSink;
    impl EventSink for NoopSink {
        fn emit(&self, _event: RunEvent) {}
    }

    #[test]
    fn finish_task_updates_stage_away_from_running() {
        let tracker = BackgroundTaskTracker::new();
        let sink = NoopSink;
        tracker.upsert_task(
            "sched:job-1".to_string(),
            BackgroundTaskKind::Schedule,
            "Daily Digest".to_string(),
            BackgroundTaskStatus::Running,
            None,
            None,
            Some(50),
            Some("running".to_string()),
            "Executing".to_string(),
            true,
            None,
            None,
            &sink,
        );

        let completed = tracker
            .finish_task(
                "sched:job-1",
                BackgroundTaskStatus::Completed,
                "done",
                &sink,
            )
            .expect("finished task");
        assert_eq!(completed.status, BackgroundTaskStatus::Completed);
        assert_eq!(completed.stage.as_deref(), Some("completed"));
        assert_eq!(completed.progress_pct, Some(100));

        tracker.upsert_task(
            "term:exec-2".to_string(),
            BackgroundTaskKind::Terminal,
            "$ false".to_string(),
            BackgroundTaskStatus::Running,
            None,
            None,
            None,
            Some("running".to_string()),
            "Running".to_string(),
            true,
            None,
            None,
            &sink,
        );
        let failed = tracker
            .finish_task("term:exec-2", BackgroundTaskStatus::Failed, "exit=1", &sink)
            .expect("failed task");
        assert_eq!(failed.stage.as_deref(), Some("failed"));
    }

    #[test]
    fn external_task_cancel_target_is_derived_from_the_task_id() {
        let tracker = BackgroundTaskTracker::new();
        let event = |task_id: &str, kind, run_id: Option<&str>| BackgroundTaskInfo {
            task_id: task_id.to_string(),
            kind,
            title: "t".to_string(),
            status: BackgroundTaskStatus::Running,
            conversation_id: None,
            run_id: run_id.map(str::to_string),
            progress_pct: None,
            stage: None,
            log_summary: String::new(),
            started_at: "2026-12-02T00:00:00Z".to_string(),
            updated_at: "2026-12-02T00:00:00Z".to_string(),
            cancellable: true,
        };
        let cases = [
            (
                "bgcmd:bg-1",
                BackgroundTaskKind::Terminal,
                None,
                Some("bg-1"),
            ),
            (
                "term:exec-9",
                BackgroundTaskKind::Terminal,
                None,
                Some("exec-9"),
            ),
            (
                "fanout:session-3",
                BackgroundTaskKind::Workflow,
                Some("run-x"),
                Some("session-3"),
            ),
            (
                "run:run-7",
                BackgroundTaskKind::AgentRun,
                Some("run-7"),
                Some("run-7"),
            ),
            ("ssh:abc", BackgroundTaskKind::Ssh, None, None),
        ];
        for (task_id, kind, run_id, expected) in cases {
            tracker.record_external_task(event(task_id, kind, run_id));
            let route = tracker
                .prepare_cancel(task_id)
                .expect("active external task is cancellable");
            assert_eq!(
                route.target_id.as_deref(),
                expected,
                "cancel target for {task_id}"
            );
        }
    }
}
