//! Unified real-time Background Task Tracker (`crates/app/src/background_tracker.rs`).
//!
//! Tracks all 7 in-flight and recent background task kinds:
//! `AgentRun | SubAgent | Schedule | Terminal | Ssh | Plugin | Workflow`.
//!
//! Every registration, progress update, or terminal transition immediately broadcasts
//! `HarnessEvent::BackgroundTaskUpdated(info)` via `EventSink`. Supports priority-sorted
//! listing (active first, then recent finished) and real per-kind cancellation hooks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;

use kernel::{
    AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, EventSink,
    HarnessEvent, WorkflowStage, WorkflowState,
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
        BackgroundTaskStatus::Failed => 3,
        BackgroundTaskStatus::Cancelled => 4,
        BackgroundTaskStatus::Completed => 5,
    }
}

impl BackgroundTaskTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or upserts a task and broadcasts `HarnessEvent::BackgroundTaskUpdated`.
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
        sink.emit(HarnessEvent::BackgroundTaskUpdated(info.clone()));
        info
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
            sink.emit(HarnessEvent::BackgroundTaskUpdated(info.clone()));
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
        self.update_task(
            task_id,
            Some(status),
            progress,
            None,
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
    pub fn active_tasks_for_conversation(&self, conversation_id: &str) -> Vec<(String, BackgroundTaskKind, Option<String>, Option<String>)> {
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
    pub(crate) fn sync_workflow_background_task(&self, state: &WorkflowState, sink: &dyn EventSink) {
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
        let active = self
            .background_tracker
            .active_tasks_for_conversation(conversation_id);
        for (task_id, kind, target_id, run_id) in active {
            if kind == BackgroundTaskKind::Workflow {
                continue;
            }
            match kind {
                BackgroundTaskKind::Terminal => {
                    if let Some(exec_id) = target_id {
                        if let Err(err) = self.cancel_terminal_command(&exec_id).await {
                            tracing::warn!(
                                code = "WFL-004",
                                exec_id = %exec_id,
                                error = %err,
                                "Failed to cancel terminal command during workflow cancellation"
                            );
                        }
                    }
                }
                BackgroundTaskKind::AgentRun
                | BackgroundTaskKind::SubAgent
                | BackgroundTaskKind::Schedule => {
                    if let Some(rid) = run_id.or(target_id) {
                        let _cancelled = self.runner.cancel_run(&rid);
                    }
                }
                BackgroundTaskKind::Ssh | BackgroundTaskKind::Plugin => {
                    let _route = self.background_tracker.prepare_cancel(&task_id);
                }
                BackgroundTaskKind::Workflow => {}
            }
            self.background_tracker.finish_task(
                &task_id,
                BackgroundTaskStatus::Cancelled,
                "Cancelled with parent workflow",
                sink,
            );
        }
    }

    pub fn list_background_tasks(&self) -> AppResult<Vec<BackgroundTaskInfo>> {
        Ok(self.background_tracker.list_tasks())
    }

    pub async fn cancel_background_task(&self, task_id: &str) -> AppResult<bool> {
        let Some(route) = self.background_tracker.prepare_cancel(task_id) else {
            return Ok(false);
        };
        let sink = self.broadcast_sink();
        let cancelled = match route.kind {
            BackgroundTaskKind::Terminal => {
                let exec_id = route
                    .target_id
                    .as_deref()
                    .unwrap_or_else(|| task_id.strip_prefix("term:").unwrap_or(task_id));
                self.cancel_terminal_command(exec_id).await? || route.callback_triggered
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
            BackgroundTaskKind::Ssh | BackgroundTaskKind::Plugin => route.callback_triggered,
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
}
