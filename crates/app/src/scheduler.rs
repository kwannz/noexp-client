//! Persistent Tokio background scheduler loop (`crates/app/src/scheduler.rs`).
//!
//! Periodically scans enabled `ScheduleJob` records in SQLite, wakes `RunEngine`
//! for every due job, records `schedule_runs` + `run_trace`, updates `next_run_at`,
//! and supports graceful cancellation on shutdown.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use core::orchestrate::cron::compute_next_trigger_rfc3339;
use core::prompt::skill_and_role::compose_skill_and_role_prompt;
use kernel::{
    AppError, AppResult, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass, EventSink, RunEvent,
    RunPhase, RunTraceEvent, ScheduleJob, ScheduleTrigger, SendMessageRequest,
};
use store::ScheduleRunRecord;

use crate::wiring::AppContext;

pub const DEFAULT_SCHEDULER_POLL_SECS: u64 = 15;
const SCHEDULE_RUN_TIMEOUT_SECS: u64 = 300;
const SCHEDULE_TIMEOUT_CANCEL_SETTLE_SECS: u64 = 2;
const MAX_TRANSIENT_JOB_RETRIES: u32 = 1;

/// Single source of truth for `ScheduleTrigger` validation & next RFC3339 fire time (Rule 5).
pub fn compute_next_run_at(
    trigger: &ScheduleTrigger,
    now: DateTime<Utc>,
) -> AppResult<Option<String>> {
    compute_next_trigger_rfc3339(trigger, now.timestamp())
}

fn is_job_due(job: &ScheduleJob, now: DateTime<Utc>) -> bool {
    if !job.enabled {
        return false;
    }
    let Some(ref raw_next) = job.next_run_at else {
        return false;
    };
    match DateTime::parse_from_rfc3339(raw_next.trim()) {
        Ok(ts) => ts.with_timezone(&Utc) <= now,
        Err(err) => {
            tracing::warn!(
                code = "SCH-002",
                job_id = %job.id,
                next_run_at = %raw_next,
                error = %err,
                "Unparseable next_run_at timestamp on schedule job"
            );
            false
        }
    }
}

struct CompletionCaptureSink {
    broadcast: Arc<dyn EventSink>,
    outcome: Mutex<Option<oneshot::Sender<RunOutcome>>>,
    last_delta: Mutex<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScheduleFinalStatus {
    Completed,
    Cancelled,
    TimedOut,
    Failed,
}

impl ScheduleFinalStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed_out",
            Self::Failed => "failed",
        }
    }

    fn background_status(self) -> BackgroundTaskStatus {
        match self {
            Self::Completed => BackgroundTaskStatus::Completed,
            Self::Cancelled => BackgroundTaskStatus::Cancelled,
            Self::TimedOut | Self::Failed => BackgroundTaskStatus::Failed,
        }
    }
}

enum RunOutcome {
    Completed(String),
    Failed {
        message: String,
        error_code: Option<String>,
        error_class: Option<ErrorClass>,
    },
    Cancelled,
}

impl EventSink for CompletionCaptureSink {
    fn emit(&self, event: RunEvent) {
        match &event {
            RunEvent::Delta(d) => {
                if let Ok(mut buf) = self.last_delta.lock() {
                    buf.push_str(&d.delta);
                }
            }
            RunEvent::Done(_) => {
                let text = self
                    .last_delta
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_else(|p| p.into_inner().clone());
                if let Ok(mut tx) = self.outcome.lock() {
                    if let Some(sender) = tx.take() {
                        let _delivered = sender.send(RunOutcome::Completed(text));
                    }
                }
            }
            RunEvent::Error(e) if e.terminal => {
                if let Ok(mut tx) = self.outcome.lock() {
                    if let Some(sender) = tx.take() {
                        let _delivered = sender.send(RunOutcome::Failed {
                            message: e.message.clone(),
                            error_code: e.error_code.clone(),
                            error_class: e.error_class,
                        });
                    }
                }
            }
            RunEvent::Phase(p) if p.phase == RunPhase::Cancelled => {
                if let Ok(mut tx) = self.outcome.lock() {
                    if let Some(sender) = tx.take() {
                        let _delivered = sender.send(RunOutcome::Cancelled);
                    }
                }
            }
            _ => {}
        }
        self.broadcast.emit(event);
    }
}

/// Executes a persisted `ScheduleJob` once by waking `RunEngine`, waiting for terminal
/// completion (with bounded transient retry), persisting `schedule_runs` & `run_trace`,
/// and advancing the job's `next_run_at` / `last_status` / `run_count`. `input`, when not blank,
/// is appended to this run's message only; the saved prompt is unchanged (CREAO-10).
pub async fn execute_schedule_job(
    ctx: &AppContext,
    job_id: &str,
    trigger_source: &str,
    input: Option<&str>,
) -> AppResult<ScheduleRunRecord> {
    run_schedule_job(ctx, job_id, trigger_source, input, None).await
}

/// [`execute_schedule_job`] that also stops the job, as a user stop would, once `shutdown`
/// turns true (LIFE-02: the scheduler loop is being shut down).
async fn run_schedule_job(
    ctx: &AppContext,
    job_id: &str,
    trigger_source: &str,
    input: Option<&str>,
    shutdown: Option<watch::Receiver<bool>>,
) -> AppResult<ScheduleRunRecord> {
    let job = ctx.store.get_schedule_job(job_id)?;
    let timeout = match job.timeout_secs {
        Some(0) => {
            return Err(AppError::InvalidInput(
                "Schedule job timeout_secs must be at least 1 second".to_string(),
            ));
        }
        Some(secs) => Duration::from_secs(u64::from(secs)),
        None => Duration::from_secs(SCHEDULE_RUN_TIMEOUT_SECS),
    };
    execute_schedule_job_with_timeout(ctx, job_id, trigger_source, input, timeout, shutdown).await
}

fn cancelled_summary(job_name: &str, shutting_down: bool) -> String {
    if shutting_down {
        format!("Scheduled job '{job_name}' was stopped because noexp was shutting down")
    } else {
        format!("Scheduled job '{job_name}' was cancelled")
    }
}

/// Resolves once `shutdown` turns true or its sender is gone; never without one.
async fn shutdown_requested(shutdown: &mut Option<watch::Receiver<bool>>) {
    match shutdown {
        Some(rx) => {
            let _stopping = rx.wait_for(|stop| *stop).await;
        }
        None => std::future::pending().await,
    }
}

fn is_shutting_down(shutdown: &Option<watch::Receiver<bool>>) -> bool {
    shutdown.as_ref().is_some_and(|rx| *rx.borrow())
}

/// Executes a persisted `ScheduleJob` with an explicit per-run timeout; on timeout,
/// immediately cancels the underlying `RunEngine` run to eliminate orphan runs. `shutdown`,
/// when given, stops the job the way a user stop does once it turns true (LIFE-02).
pub async fn execute_schedule_job_with_timeout(
    ctx: &AppContext,
    job_id: &str,
    trigger_source: &str,
    input: Option<&str>,
    run_timeout: Duration,
    mut shutdown: Option<watch::Receiver<bool>>,
) -> AppResult<ScheduleRunRecord> {
    let job = ctx.store.get_schedule_job(job_id)?;
    let started_at = Utc::now();
    let started_iso = started_at.to_rfc3339();
    let timer = Instant::now();

    let (conversation_id, mut effective_prompt) = match prepare_schedule_run(ctx, &job) {
        Ok(prepared) => prepared,
        Err(err) => {
            // Nothing was started, but the run still gets a failed record the user sees in the
            // job's history, and the job moves on to its next trigger (SCHED-FAIL-01).
            tracing::error!(module = "SCH", code = %err.code(), job_id = %job.id, trigger_source, "Scheduled job could not start: {err}");
            let record = ScheduleRunRecord {
                id: String::new(),
                job_id: job.id.clone(),
                run_id: None,
                status: ScheduleFinalStatus::Failed.as_str().to_string(),
                summary: err.to_string(),
                error_code: Some(err.code().to_string()),
                started_at: started_iso,
                finished_at: None,
                duration_ms: 0,
            };
            if let Err(save_err) = finish_schedule_run(
                ctx,
                &job,
                job.conversation_id.as_deref(),
                record,
                timer,
                Utc::now(),
            ) {
                tracing::error!(module = "SCH", code = %save_err.code(), job_id = %job.id, "Recording the scheduled job's failed start failed: {save_err}");
            }
            return Err(err);
        }
    };
    if let Some(extra) = input.map(str::trim).filter(|text| !text.is_empty()) {
        effective_prompt.push_str("\n\n");
        effective_prompt.push_str(extra);
    }

    let mut last_run_id: Option<String> = None;
    let mut final_status = ScheduleFinalStatus::Failed;
    let mut final_summary = String::new();
    let mut final_error_code: Option<String> = None;

    let bg_task_id = format!("sched:{}:{}", job.id, started_at.timestamp_millis());
    let bg_sink = ctx.broadcast_sink();
    let (sched_cancel_tx, mut sched_cancel_rx) = watch::channel(false);
    let cancel_tx_for_cb = sched_cancel_tx.clone();
    ctx.background_tracker.upsert_task(
        bg_task_id.clone(),
        BackgroundTaskKind::Schedule,
        job.name.clone(),
        BackgroundTaskStatus::Running,
        Some(conversation_id.clone()),
        None,
        Some(10),
        Some("starting".to_string()),
        format!("Triggered scheduled job '{}' ({trigger_source})", job.name),
        true,
        Some(job.id.clone()),
        Some(Arc::new(move || cancel_tx_for_cb.send(true).is_ok())),
        bg_sink.as_ref(),
    );

    for attempt in 0..=MAX_TRANSIENT_JOB_RETRIES {
        if *sched_cancel_rx.borrow() || is_shutting_down(&shutdown) {
            final_status = ScheduleFinalStatus::Cancelled;
            final_summary = cancelled_summary(&job.name, is_shutting_down(&shutdown));
            final_error_code = Some("RUN-499".to_string());
            break;
        }
        let (tx, mut rx) = oneshot::channel();
        let capture_sink: Arc<dyn EventSink> = Arc::new(CompletionCaptureSink {
            broadcast: ctx.broadcast_sink(),
            outcome: Mutex::new(Some(tx)),
            last_delta: Mutex::new(String::new()),
        });

        let req = SendMessageRequest {
            conversation_id: conversation_id.clone(),
            parent_id: None,
            content: effective_prompt.clone(),
            model: job.model.clone(),
            skill_id: job.skill_id.clone(),
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        };

        let started_run = match ctx.runner.spawn_send_message(req, capture_sink) {
            Ok(started) => started,
            Err(err) => {
                final_status = ScheduleFinalStatus::Failed;
                final_summary = err.to_string();
                final_error_code = Some(err.code().to_string());
                tracing::error!(
                    module = "SCH",
                    code = %err.code(),
                    job_id = %job.id,
                    attempt,
                    "Scheduled job failed to start RunEngine: {err}"
                );
                if attempt < MAX_TRANSIENT_JOB_RETRIES && err.class() == ErrorClass::Transient {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    continue;
                }
                break;
            }
        };
        last_run_id = Some(started_run.run_id.clone());
        ctx.background_tracker.update_task(
            &bg_task_id,
            None,
            Some(Some(40)),
            Some(Some("running".to_string())),
            Some(format!(
                "Running job '{}' (run {})",
                job.name, started_run.run_id
            )),
            Some(Some(started_run.run_id.clone())),
            bg_sink.as_ref(),
        );

        enum WaitOutcome {
            RunFinished(Result<RunOutcome, oneshot::error::RecvError>),
            UserCancelled,
            TimedOut,
        }

        let timeout_sleep = tokio::time::sleep(run_timeout);
        tokio::pin!(timeout_sleep);

        let wait_outcome = tokio::select! {
            res = &mut rx => WaitOutcome::RunFinished(res),
            _ = sched_cancel_rx.changed() => WaitOutcome::UserCancelled,
            _ = shutdown_requested(&mut shutdown) => WaitOutcome::UserCancelled,
            _ = &mut timeout_sleep => WaitOutcome::TimedOut,
        };

        let settle_timeout = Duration::from_secs(SCHEDULE_TIMEOUT_CANCEL_SETTLE_SECS);
        match wait_outcome {
            WaitOutcome::RunFinished(Ok(RunOutcome::Completed(text))) => {
                final_status = ScheduleFinalStatus::Completed;
                let preview: String = text.trim().chars().take(240).collect();
                final_summary = if preview.is_empty() {
                    format!("Scheduled job '{}' completed ({trigger_source})", job.name)
                } else {
                    preview
                };
                final_error_code = None;
                break;
            }
            WaitOutcome::RunFinished(Ok(RunOutcome::Cancelled)) => {
                final_status = ScheduleFinalStatus::Cancelled;
                final_summary = format!("Scheduled job '{}' was cancelled", job.name);
                final_error_code = Some("RUN-499".to_string());
                break;
            }
            WaitOutcome::UserCancelled => {
                let _cancelled = ctx.runner.cancel_run(&started_run.run_id);
                let _settled = tokio::time::timeout(settle_timeout, &mut rx).await;
                final_status = ScheduleFinalStatus::Cancelled;
                final_summary = cancelled_summary(&job.name, is_shutting_down(&shutdown));
                final_error_code = Some("RUN-499".to_string());
                break;
            }
            WaitOutcome::RunFinished(Ok(RunOutcome::Failed {
                message,
                error_code,
                error_class,
            })) => {
                final_status = ScheduleFinalStatus::Failed;
                final_summary = message;
                final_error_code = error_code;
                if attempt < MAX_TRANSIENT_JOB_RETRIES && error_class == Some(ErrorClass::Transient)
                {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                break;
            }
            WaitOutcome::RunFinished(Err(_)) => {
                let _cancelled = ctx.runner.cancel_run(&started_run.run_id);
                final_status = ScheduleFinalStatus::Failed;
                final_summary = "Scheduled run event channel dropped before completion".to_string();
                final_error_code = Some("SCH-010".to_string());
                break;
            }
            WaitOutcome::TimedOut => {
                let cancel_sent = ctx.runner.cancel_run(&started_run.run_id);
                match tokio::time::timeout(settle_timeout, &mut rx).await {
                    Ok(Ok(_terminal_outcome)) => {}
                    Ok(Err(_closed)) => {
                        tracing::warn!(
                            code = "SCH-012",
                            job_id = %job.id,
                            run_id = %started_run.run_id,
                            cancel_sent,
                            "Scheduled run channel closed while settling timeout cancellation"
                        );
                    }
                    Err(_elapsed) => {
                        tracing::error!(
                            code = "SCH-012",
                            job_id = %job.id,
                            run_id = %started_run.run_id,
                            cancel_sent,
                            settle_secs = SCHEDULE_TIMEOUT_CANCEL_SETTLE_SECS,
                            "Scheduled run did not emit terminal event before cancel settle deadline"
                        );
                    }
                }
                final_status = ScheduleFinalStatus::TimedOut;
                let timeout_label = if run_timeout.subsec_millis() == 0 {
                    format!("{}s", run_timeout.as_secs())
                } else {
                    format!("{}ms", run_timeout.as_millis())
                };
                final_summary = format!(
                    "Scheduled job '{}' timed out after {timeout_label}",
                    job.name
                );
                final_error_code = Some("SCH-011".to_string());
                break;
            }
        }
    }

    let final_status_str = final_status.as_str().to_string();
    let bg_final_status = final_status.background_status();
    ctx.background_tracker.update_task(
        &bg_task_id,
        Some(bg_final_status),
        if bg_final_status == BackgroundTaskStatus::Completed {
            Some(Some(100))
        } else {
            None
        },
        Some(Some(final_status_str.clone())),
        Some(final_summary.clone()),
        None,
        bg_sink.as_ref(),
    );

    let record = ScheduleRunRecord {
        id: String::new(),
        job_id: job.id.clone(),
        run_id: last_run_id.clone(),
        status: final_status_str.clone(),
        summary: final_summary.clone(),
        error_code: final_error_code.clone(),
        started_at: started_iso.clone(),
        finished_at: None,
        duration_ms: 0,
    };
    let finished_at = Utc::now();
    let saved_run = finish_schedule_run(
        ctx,
        &job,
        Some(&conversation_id),
        record,
        timer,
        finished_at,
    )?;
    let duration_ms = saved_run.duration_ms;

    // Record trace entry linked to the run (or job) for Diagnostics visibility.
    let trace_run_id = last_run_id
        .clone()
        .unwrap_or_else(|| format!("schedule-{}", saved_run.id));
    if let Err(err) = ctx.store.append_run_trace(&RunTraceEvent {
        run_id: trace_run_id,
        parent_run_id: None,
        conversation_id,
        seq: 0,
        ts: finished_at.to_rfc3339(),
        phase: final_status_str.clone(),
        turn: 0,
        attempt: 0,
        step: 0,
        role: job
            .role_id
            .clone()
            .or_else(|| Some("scheduler".to_string())),
        event: "schedule_job_finished".to_string(),
        error_code: final_error_code.clone(),
        summary: format!(
            "job={} trigger={} status={} duration_ms={duration_ms} {}",
            job.id, trigger_source, final_status_str, final_summary
        ),
    }) {
        tracing::warn!(
            code = "SCH-004",
            job_id = %job.id,
            error = %err,
            "Failed to append schedule_job_finished trace"
        );
    }

    tracing::info!(
        module = "SCH",
        job_id = %job.id,
        trigger_source,
        status = %final_status_str,
        duration_ms,
        "Completed scheduled job execution"
    );
    Ok(saved_run)
}

/// Loads the job's Skill and resolves (or creates) the conversation it runs in; returns that
/// conversation and the prompt to send.
fn prepare_schedule_run(ctx: &AppContext, job: &ScheduleJob) -> AppResult<(String, String)> {
    // Load optional Skill preset and increment usage count.
    let skill = match job
        .skill_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(skill_id) => {
            if let Err(err) = ctx.store.increment_skill_usage(skill_id) {
                tracing::warn!(
                    code = "SCH-003",
                    job_id = %job.id,
                    skill_id = %skill_id,
                    error = %err,
                    "Failed to increment Skill usage_count for scheduled job"
                );
            }
            ctx.store.get_skill(skill_id)?
        }
        None => None,
    };

    // Resolve or auto-create target conversation.
    let conversation_id = match job
        .conversation_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(cid) => match ctx.store.get_conversation(cid) {
            Ok(conv) => conv.id,
            // Only a deleted conversation gets a replacement; any other store error fails the
            // run through the caller's failed-run path (SCHED-ERR-02).
            Err(AppError::NotFound(_)) => create_scheduled_conversation(ctx, job)?,
            Err(err) => return Err(err),
        },
        None => create_scheduled_conversation(ctx, job)?,
    };
    // Build effective user prompt preserving L1 primacy (Skill/Role instructions sit at L3).
    let l3_context = compose_skill_and_role_prompt(skill.as_ref(), job.role_id.as_deref(), &[]);
    let effective_prompt = if l3_context.is_empty() {
        job.prompt.clone()
    } else {
        format!("{l3_context}\n\n[SCHEDULED TASK PROMPT]\n{}", job.prompt)
    };
    Ok((conversation_id, effective_prompt))
}

/// Saves the run's record, finished at `finished_at`, and advances the job to its next trigger.
/// `job` is the job as the run loaded it; only run state is written, so an edit saved while the
/// run was going keeps its name, prompt, trigger and switch (CREAO-10).
fn finish_schedule_run(
    ctx: &AppContext,
    job: &ScheduleJob,
    conversation_id: Option<&str>,
    mut record: ScheduleRunRecord,
    timer: Instant,
    finished_at: DateTime<Utc>,
) -> AppResult<ScheduleRunRecord> {
    record.finished_at = Some(finished_at.to_rfc3339());
    record.duration_ms = u32::try_from(timer.elapsed().as_millis()).unwrap_or(u32::MAX);
    let saved_run = ctx.store.save_schedule_run(&record)?;

    let next_at = match &job.trigger {
        ScheduleTrigger::Once { .. } => None,
        other if job.enabled => compute_next_run_at(other, finished_at)?,
        _ => None,
    };
    ctx.store.finish_schedule_job(
        job,
        conversation_id,
        &record.status,
        &finished_at.to_rfc3339(),
        next_at.as_deref(),
    )?;
    Ok(saved_run)
}

fn create_scheduled_conversation(ctx: &AppContext, job: &ScheduleJob) -> AppResult<String> {
    let conv = ctx.store.create_conversation(
        Some(format!("[Scheduled] {}", job.name)),
        job.model.clone(),
        job.skill_id.clone(),
    )?;
    let mut tags = job.tags.clone();
    if !tags.iter().any(|t| t.eq_ignore_ascii_case("scheduled")) {
        tags.push("scheduled".to_string());
    }
    if let Err(err) = ctx.store.update_conversation_tags(&conv.id, &tags) {
        tracing::warn!(
            code = "SCH-005",
            conversation_id = %conv.id,
            error = %err,
            "Failed to apply scheduled tags to new conversation"
        );
    }
    Ok(conv.id)
}

/// Scans SQLite for enabled jobs whose `next_run_at <= now` and executes each once.
/// Once `shutdown` turns true no further job starts and the running one is stopped (LIFE-02).
async fn tick_due_jobs(
    ctx: &AppContext,
    now: DateTime<Utc>,
    in_flight: &Arc<Mutex<HashSet<String>>>,
    shutdown: &watch::Receiver<bool>,
) -> AppResult<Vec<ScheduleRunRecord>> {
    let jobs = ctx.store.list_schedule_jobs()?;
    let mut records = Vec::new();
    for job in jobs {
        if *shutdown.borrow() {
            break;
        }
        if !is_job_due(&job, now) {
            continue;
        }
        let acquired = in_flight
            .lock()
            .map(|mut set| set.insert(job.id.clone()))
            .unwrap_or(false);
        if !acquired {
            continue;
        }
        let result =
            run_schedule_job(ctx, &job.id, "scheduled", None, Some(shutdown.clone())).await;
        if let Ok(mut set) = in_flight.lock() {
            set.remove(&job.id);
        }
        match result {
            Ok(rec) => records.push(rec),
            Err(err) => {
                tracing::error!(
                    module = "SCH",
                    code = %err.code(),
                    job_id = %job.id,
                    "Scheduled job tick failed: {err}"
                );
            }
        }
    }
    Ok(records)
}

/// Handle controlling the background Tokio scheduler loop.
/// Calling `shutdown().await` or dropping the handle cancels the loop cleanly.
pub struct SchedulerHandle {
    shutdown_tx: watch::Sender<bool>,
    join_handle: Option<JoinHandle<()>>,
}

impl SchedulerHandle {
    pub async fn shutdown(mut self) {
        self.shutdown_tx.send_replace(true);
        if let Some(handle) = self.join_handle.take() {
            if let Err(err) = handle.await {
                tracing::warn!(code = "SCH-009", error = %err, "Scheduler background task join error");
            }
        }
    }
}

impl Drop for SchedulerHandle {
    fn drop(&mut self) {
        self.shutdown_tx.send_replace(true);
    }
}

/// Spawns the persistent background Tokio scheduler loop on the current runtime.
pub fn spawn_scheduler_loop(ctx: AppContext, poll_interval: Duration) -> SchedulerHandle {
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let in_flight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let period = poll_interval.max(Duration::from_millis(25));

    let join_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    if let Err(err) = tick_due_jobs(&ctx, Utc::now(), &in_flight, &shutdown_rx).await {
                        tracing::error!(
                            module = "SCH",
                            code = %err.code(),
                            "Scheduler tick scan failed: {err}"
                        );
                    }
                }
            }
        }
        tracing::info!(module = "SCH", "Background scheduler loop stopped cleanly");
    });

    SchedulerHandle {
        shutdown_tx,
        join_handle: Some(join_handle),
    }
}
