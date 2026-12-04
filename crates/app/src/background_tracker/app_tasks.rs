//! The application side of the background task tracker: `AppContext` registers, lists and
//! cancels tracked tasks (agent runs, workflows, SSH commands), forwards background, ask and
//! run-end events to a UI sink, and wraps run sinks so a run's events keep its task entry current.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use core::{
    run::prepare::RunStartedResponse,
    tools::{routed_task_id::RoutedTaskId, ssh_manager::SshExecResult},
};
use kernel::{
    AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, EventSink,
    RetryMessageRequest, RunEvent, RunPhase, SendMessageRequest, WorkflowStage, WorkflowState,
};

use super::{BackgroundTaskTracker, CancelCallback};
use crate::wiring::AppContext;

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
            WorkflowStage::Dispatched => {
                (BackgroundTaskStatus::Running, Some(65), "dispatched", true)
            }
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
                    let run_ok = run_id.or(target_id).is_some_and(|rid| {
                        self.pi.cancel_run(&rid) || self.runner.cancel_run(&rid)
                    });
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
                    if self.pi.cancel_run(rid) || self.runner.cancel_run(rid) {
                        ok = true;
                    }
                }
                ok
            }
            BackgroundTaskKind::Schedule => {
                let mut ok = route.callback_triggered;
                if let Some(ref rid) = route.run_id {
                    if self.pi.cancel_run(rid) || self.runner.cancel_run(rid) {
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
                    if self.pi.cancel_run(rid) || self.runner.cancel_run(rid) {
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
                        | RunEvent::UsageUpdate(_)
                        | RunEvent::CompactionStart(_)
                        | RunEvent::CompactionEnd(_)) => sink.emit(ev),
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
                        | RunEvent::AccountSignIn(_)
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

    fn build_ssh_bridge_callback(&self) -> crate::pi::bridge::SshExecCallback {
        let ctx = self.clone();
        Arc::new(move |req, sink| {
            let ctx = ctx.clone();
            Box::pin(async move {
                let res = ctx.execute_ssh_command(req, sink.as_ref()).await?;
                Ok(serde_json::to_value(res)?)
            })
        })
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
        let ssh_cb = Some(self.build_ssh_bridge_callback());
        let (started, start_gate) =
            self.pi
                .spawn_send_message_gated(req, None, ssh_cb, tracked_sink)?;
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
        let ssh_cb = Some(self.build_ssh_bridge_callback());
        let (started, start_gate) = self
            .pi
            .spawn_retry_message_gated(req, ssh_cb, tracked_sink)?;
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
        let ok = self.pi.cancel_run(run_id) || self.runner.cancel_run(run_id);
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
