//! Unified real-time Background Task Tracker (`crates/app/src/background_tracker.rs`).
//!
//! Tracks all 7 in-flight and recent background task kinds:
//! `AgentRun | SubAgent | Schedule | Terminal | Ssh | Plugin | Workflow`.
//!
//! Every registration, progress update, or terminal transition immediately broadcasts
//! `RunEvent::BackgroundTaskUpdated(info)` via `EventSink`. Supports priority-sorted
//! listing (active first, then recent finished) and real per-kind cancellation hooks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;

use core::tools::routed_task_id::RoutedTaskId;
use kernel::{BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, EventSink, RunEvent};

mod app_tasks;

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
