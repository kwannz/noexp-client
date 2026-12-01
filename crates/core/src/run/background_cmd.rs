//! R11 Background Command Manager (`crates/core/src/run/background_cmd.rs`, Layer 2).
//!
//! Spawns background workspace commands strictly through `WorkspaceHost::exec_terminal_with_policy`
//! (which delegates to `crates/drivers/src/terminal/` `spawn_sandboxed`), watches live output
//! lines for optional `watch_regex` matches and process exit, offloads full output to
//! `StoredOutput`, enforces per-command 10s wake-up rate limit and max 4 concurrent background
//! commands per conversation, and wakes the agent through the unified `inject` entrypoint.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, ErrorClass,
    EventSink, RunEvent, StoredOutput, TerminalExecRequest, TerminalSandboxPolicy,
    TerminalStreamChunkPayload, WorkspaceHost, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::prompt::templates::{escape_untrusted_boundary, wrap_untrusted_block};
use crate::run::inject::{inject, InjectedMessage};
use crate::run::memory_recall::record_untrusted_snippet;
use crate::run::runner::RunEngine;

/// Maximum concurrent background commands allowed per conversation (M18 R11).
pub const MAX_BG_COMMANDS_PER_CONVERSATION: usize = 4;
/// Minimum interval between consecutive wake-ups from the same background command (M18 R11).
pub const BG_WAKEUP_MIN_INTERVAL: Duration = Duration::from_secs(10);
/// Default ceiling for background command execution when caller omits `timeout_secs`.
const DEFAULT_BG_TIMEOUT_SECS: u32 = 1_800;
/// Maximum compiled NFA size for `watch_regex` to prevent ReDoS.
const MAX_WATCH_REGEX_SIZE_BYTES: usize = 1024 * 1024;
/// Bounded in-memory rolling output buffer per background job (512 KiB).
const MAX_BG_BUFFER_BYTES: usize = 512 * 1024;
/// Task ID prefix distinguishing R11 background commands in `BackgroundTaskInfo`.
pub const BG_CMD_TASK_PREFIX: &str = "bgcmd:";

/// Tool output returned immediately when `workspace_terminal_exec` is invoked with `background: true`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCommandStartResult {
    pub background: bool,
    pub job_id: String,
    pub command: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_regex: Option<String>,
    pub status: String,
    pub note: String,
}

struct ActiveBackgroundJob {
    info: BackgroundTaskInfo,
    conversation_id: String,
    exec_id: String,
    cancelled: Arc<AtomicBool>,
    cancel_tx: watch::Sender<bool>,
    host: Arc<dyn WorkspaceHost>,
    sink: Arc<dyn EventSink>,
}

struct JobOutputState {
    stdout_partial: String,
    stderr_partial: String,
    combined: String,
    truncated: bool,
    last_wakeup_at: Option<Instant>,
}

impl JobOutputState {
    fn new() -> Self {
        Self {
            stdout_partial: String::new(),
            stderr_partial: String::new(),
            combined: String::new(),
            truncated: false,
            last_wakeup_at: None,
        }
    }

    fn append_chunk(&mut self, stream: &str, chunk: &str) -> Vec<String> {
        if self.combined.len() < MAX_BG_BUFFER_BYTES {
            let remaining = MAX_BG_BUFFER_BYTES - self.combined.len();
            if chunk.len() <= remaining {
                self.combined.push_str(chunk);
            } else {
                let mut cut = remaining;
                while cut > 0 && !chunk.is_char_boundary(cut) {
                    cut -= 1;
                }
                self.combined.push_str(&chunk[..cut]);
                self.truncated = true;
            }
        } else {
            self.truncated = true;
        }

        let partial = if stream == "stderr" {
            &mut self.stderr_partial
        } else {
            &mut self.stdout_partial
        };
        partial.push_str(chunk);

        let mut completed_lines = Vec::new();
        while let Some(idx) = partial.find('\n') {
            let line = partial[..idx].trim_end_matches('\r').to_string();
            partial.drain(..=idx);
            completed_lines.push(line);
        }
        completed_lines
    }

    fn flush_partials(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.stdout_partial.is_empty() {
            let line = self.stdout_partial.trim_end_matches('\r').to_string();
            self.stdout_partial.clear();
            lines.push(line);
        }
        if !self.stderr_partial.is_empty() {
            let line = self.stderr_partial.trim_end_matches('\r').to_string();
            self.stderr_partial.clear();
            lines.push(line);
        }
        lines
    }

    fn try_consume_wakeup_slot(&mut self, now: Instant, min_interval: Duration) -> bool {
        match self.last_wakeup_at {
            Some(prev) if now.duration_since(prev) < min_interval => false,
            Some(_) | None => {
                self.last_wakeup_at = Some(now);
                true
            }
        }
    }
}

/// Manages active R11 background commands across conversations with cleanup on stop,
/// conversation delete, startup recovery, and drop (app exit).
#[derive(Default)]
pub struct BackgroundCommandManager {
    jobs: Mutex<HashMap<String, ActiveBackgroundJob>>,
}

impl Drop for BackgroundCommandManager {
    fn drop(&mut self) {
        let _stopped = self.stop_all();
    }
}

impl BackgroundCommandManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lists currently running R11 background commands as `BackgroundTaskInfo` entries for UI.
    pub fn list_active(&self) -> Vec<BackgroundTaskInfo> {
        let guard = match self.jobs.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.values().map(|job| job.info.clone()).collect()
    }

    /// Stops a single background command by `job_id` (or `bgcmd:<job_id>`).
    /// Returns `true` if an active job was found and signalled to stop.
    pub fn stop_job(&self, raw_id: &str) -> bool {
        let job_id = match raw_id.strip_prefix(BG_CMD_TASK_PREFIX) {
            Some(stripped) => stripped,
            None => raw_id,
        };
        let removed = {
            let mut guard = match self.jobs.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.remove(job_id)
        };
        match removed {
            Some(job) => {
                terminate_job(job, "Stopped by user");
                true
            }
            None => false,
        }
    }

    /// Stops and cleans up every active background command belonging to `conversation_id`.
    pub fn stop_for_conversation(&self, conversation_id: &str) -> usize {
        let to_stop: Vec<ActiveBackgroundJob> = {
            let mut guard = match self.jobs.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let matching_ids: Vec<String> = guard
                .iter()
                .filter(|(_, job)| job.conversation_id == conversation_id)
                .map(|(id, _)| id.clone())
                .collect();
            let mut out = Vec::with_capacity(matching_ids.len());
            for id in matching_ids {
                if let Some(job) = guard.remove(&id) {
                    out.push(job);
                }
            }
            out
        };
        let count = to_stop.len();
        for job in to_stop {
            terminate_job(job, "Stopped on conversation cleanup");
        }
        count
    }

    /// Stops all active background commands across all conversations (app exit / startup recovery).
    pub fn stop_all(&self) -> usize {
        let all: Vec<ActiveBackgroundJob> = {
            let mut guard = match self.jobs.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.drain().map(|(_, job)| job).collect()
        };
        let count = all.len();
        for job in all {
            terminate_job(job, "Stopped on application shutdown");
        }
        count
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_command(
        &self,
        engine: &RunEngine,
        conversation_id: &str,
        run_id: &str,
        workspace_root: &Path,
        command: &str,
        watch_regex: Option<&str>,
        timeout_secs: Option<u32>,
        policy: TerminalSandboxPolicy,
        fallback_sink: Arc<dyn EventSink>,
    ) -> AppResult<BackgroundCommandStartResult> {
        let host = match engine.workspace_host.as_ref() {
            Some(h) => Arc::clone(h),
            None => {
                return Err(AppError::coded(
                    "WKS-010",
                    ErrorClass::UserFixable,
                    "Managed local terminal driver is not attached to this runtime",
                ));
            }
        };

        let clean_watch = watch_regex
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let compiled_regex = match clean_watch.as_deref() {
            Some(pattern) => {
                let re = RegexBuilder::new(pattern)
                    .size_limit(MAX_WATCH_REGEX_SIZE_BYTES)
                    .build()
                    .map_err(|err| {
                        AppError::InvalidInput(format!(
                            "Invalid watch_regex '{pattern}': {err}"
                        ))
                    })?;
                Some(Arc::new(re))
            }
            None => None,
        };

        let job_id = format!("bg-{}", Uuid::new_v4().simple());
        let exec_id = format!("bgterm-{job_id}");
        let task_id = format!("{BG_CMD_TASK_PREFIX}{job_id}");
        let started_at = Utc::now().to_rfc3339();
        let cmd_title: String = format!("$ {} [bg]", command.chars().take(60).collect::<String>());
        let log_summary = match clean_watch.as_deref() {
            Some(pat) => format!("Background watching /{pat}/ in {}", workspace_root.display()),
            None => format!("Background running in {}", workspace_root.display()),
        };

        let sink = match engine.wakeup_sink.as_ref() {
            Some(s) => Arc::clone(s),
            None => fallback_sink,
        };

        let info = BackgroundTaskInfo {
            task_id: task_id.clone(),
            kind: BackgroundTaskKind::Terminal,
            title: cmd_title.clone(),
            status: BackgroundTaskStatus::Running,
            conversation_id: Some(conversation_id.to_string()),
            run_id: Some(run_id.to_string()),
            progress_pct: None,
            stage: Some("background".to_string()),
            log_summary,
            started_at: started_at.clone(),
            updated_at: started_at.clone(),
            cancellable: true,
        };

        let cancelled = Arc::new(AtomicBool::new(false));
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        {
            let mut guard = match self.jobs.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let active_for_conv = guard
                .values()
                .filter(|j| j.conversation_id == conversation_id)
                .count();
            if active_for_conv >= MAX_BG_COMMANDS_PER_CONVERSATION {
                return Err(AppError::coded(
                    "TRM-030",
                    ErrorClass::UserFixable,
                    format!(
                        "Conversation already has {active_for_conv} running background commands (limit {MAX_BG_COMMANDS_PER_CONVERSATION}). Stop one before starting another."
                    ),
                ));
            }
            guard.insert(
                job_id.clone(),
                ActiveBackgroundJob {
                    info: info.clone(),
                    conversation_id: conversation_id.to_string(),
                    exec_id: exec_id.clone(),
                    cancelled: Arc::clone(&cancelled),
                    cancel_tx,
                    host: Arc::clone(&host),
                    sink: Arc::clone(&sink),
                },
            );
        }

        sink.emit(RunEvent::BackgroundTaskUpdated(info));

        let effective_timeout = match timeout_secs {
            Some(secs) => secs,
            None => DEFAULT_BG_TIMEOUT_SECS,
        };
        let req = TerminalExecRequest {
            exec_id: Some(exec_id.clone()),
            conversation_id: Some(conversation_id.to_string()),
            cwd: Some(workspace_root.to_string_lossy().to_string()),
            command: command.to_string(),
            timeout_secs: Some(effective_timeout),
        };

        let output_state = Arc::new(Mutex::new(JobOutputState::new()));
        let engine_c = engine.clone();
        let manager_arc = Arc::clone(&engine.background_cmds);
        let conv_id_owned = conversation_id.to_string();
        let run_id_owned = run_id.to_string();
        let job_id_owned = job_id.clone();
        let cmd_owned = command.to_string();
        let watch_pattern_owned = clean_watch.clone();
        let cwd_display = workspace_root.to_string_lossy().to_string();

        let on_chunk_state = Arc::clone(&output_state);
        let on_chunk_sink = Arc::clone(&sink);
        let on_chunk_exec_id = exec_id.clone();
        let on_chunk_conv = conv_id_owned.clone();
        let on_chunk_cmd = cmd_owned.clone();
        let on_chunk_job_id = job_id_owned.clone();
        let on_chunk_engine = engine_c.clone();
        let on_chunk_cancelled = Arc::clone(&cancelled);
        let on_chunk_regex = compiled_regex.clone();
        let on_chunk_pattern = watch_pattern_owned.clone();

        let on_chunk: Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync> =
            Arc::new(move |stream, chunk| {
                on_chunk_sink.emit(RunEvent::TerminalStreamChunk(
                    TerminalStreamChunkPayload {
                        exec_id: on_chunk_exec_id.clone(),
                        conversation_id: Some(on_chunk_conv.clone()),
                        stream: stream.to_string(),
                        chunk: chunk.to_string(),
                    },
                ));

                let mut matched_to_wake: Option<(String, String)> = None;
                {
                    let mut st = match on_chunk_state.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    let lines = st.append_chunk(stream, chunk);
                    if !on_chunk_cancelled.load(Ordering::SeqCst) {
                        if let Some(ref re) = on_chunk_regex {
                            for line in lines {
                                if re.is_match(&line)
                                    && st.try_consume_wakeup_slot(
                                        Instant::now(),
                                        BG_WAKEUP_MIN_INTERVAL,
                                    )
                                {
                                    matched_to_wake = Some((line, st.combined.clone()));
                                    break;
                                }
                            }
                        }
                    }
                }

                if let Some((matched_line, snapshot)) = matched_to_wake {
                    record_untrusted_snippet(
                        &on_chunk_engine.untrusted_corpus,
                        &on_chunk_conv,
                        &matched_line,
                    );
                    record_untrusted_snippet(
                        &on_chunk_engine.untrusted_corpus,
                        &on_chunk_conv,
                        &snapshot,
                    );
                    let stored_id = persist_bg_output_snapshot(
                        on_chunk_engine.store.as_ref(),
                        &on_chunk_conv,
                        &on_chunk_job_id,
                        &on_chunk_cmd,
                        &snapshot,
                    );
                    let pat_label = match on_chunk_pattern.as_deref() {
                        Some(p) => p,
                        None => "",
                    };
                    let msg = format_match_wakeup_message(
                        &on_chunk_job_id,
                        &on_chunk_cmd,
                        pat_label,
                        &matched_line,
                        stored_id.as_deref(),
                    );
                    if let Err(err) = inject(
                        &on_chunk_engine,
                        &on_chunk_conv,
                        None,
                        InjectedMessage::system("system:background_cmd", msg),
                        Arc::clone(&on_chunk_sink),
                    ) {
                        tracing::warn!(
                            module = "TRM",
                            code = "TRM-031",
                            job_id = %on_chunk_job_id,
                            conversation_id = %on_chunk_conv,
                            error = %err,
                            "Background command regex wake-up inject failed"
                        );
                    }
                }
            });

        tokio::spawn(async move {
            let exec_fut = host.exec_terminal_with_policy(&req, &policy, Some(on_chunk));
            let outcome = tokio::select! {
                biased;
                _ = async {
                    while !*cancel_rx.borrow() {
                        if cancel_rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                } => {
                    if let Err(err) = host.cancel_terminal(&exec_id).await {
                        tracing::debug!(
                            module = "TRM",
                            code = "TRM-032",
                            exec_id = %exec_id,
                            error = %err,
                            "cancel_terminal returned error for stopped background command"
                        );
                    }
                    Err(AppError::Cancelled(format!(
                        "Background command stopped (job_id={job_id_owned})"
                    )))
                }
                res = exec_fut => res,
            };

            // Remove from active registry now that process ended.
            {
                let mut guard = match manager_arc.jobs.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                guard.remove(&job_id_owned);
            }

            if cancelled.load(Ordering::SeqCst) {
                return;
            }

            let mut final_regex_match: Option<(String, String)> = None;
            let (buffered_snapshot, allow_exit_wakeup) = {
                let mut st = match output_state.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let trailing_lines = st.flush_partials();
                if let Some(ref re) = compiled_regex {
                    for line in trailing_lines {
                        if re.is_match(&line)
                            && st.try_consume_wakeup_slot(Instant::now(), BG_WAKEUP_MIN_INTERVAL)
                        {
                            final_regex_match = Some((line, st.combined.clone()));
                            break;
                        }
                    }
                }
                let allow_exit = final_regex_match.is_none()
                    && st.try_consume_wakeup_slot(Instant::now(), BG_WAKEUP_MIN_INTERVAL);
                (st.combined.clone(), allow_exit)
            };

            let (task_status, stage_label, summary_line, exit_code_opt, full_output) =
                match outcome {
                    Ok(mut res) => {
                        let combined = if res.stderr.trim().is_empty() {
                            res.stdout.clone()
                        } else {
                            format!("STDOUT:\n{}\n\nSTDERR:\n{}", res.stdout, res.stderr)
                        };
                        let stored_id = if res.stored_output_id.is_none()
                            && combined.chars().count() > DEFAULT_STORED_OUTPUT_INLINE_CHARS
                        {
                            persist_bg_output_snapshot(
                                engine_c.store.as_ref(),
                                &conv_id_owned,
                                &job_id_owned,
                                &cmd_owned,
                                &combined,
                            )
                        } else {
                            res.stored_output_id.clone()
                        };
                        if let Some(ref rid) = stored_id {
                            res.stored_output_id = Some(rid.clone());
                        }
                        if let Err(err) = engine_c
                            .store
                            .save_terminal_history(Some(&conv_id_owned), &res)
                        {
                            tracing::warn!(
                                code = "STO-031",
                                error = %err,
                                "Failed to persist background terminal execution history"
                            );
                        }
                        let (st, stage) = if res.exit_code == 0 {
                            (BackgroundTaskStatus::Completed, "completed")
                        } else {
                            (BackgroundTaskStatus::Failed, "failed")
                        };
                        (
                            st,
                            stage,
                            format!("exit={} ({}ms)", res.exit_code, res.duration_ms),
                            Some(res.exit_code),
                            combined,
                        )
                    }
                    Err(err) => {
                        let (st, stage) = if matches!(err, AppError::Cancelled(_)) {
                            (BackgroundTaskStatus::Cancelled, "cancelled")
                        } else {
                            (BackgroundTaskStatus::Failed, "failed")
                        };
                        (st, stage, err.to_string(), None, buffered_snapshot)
                    }
                };

            sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
                task_id: task_id.clone(),
                kind: BackgroundTaskKind::Terminal,
                title: cmd_title,
                status: task_status,
                conversation_id: Some(conv_id_owned.clone()),
                run_id: Some(run_id_owned.clone()),
                progress_pct: if task_status == BackgroundTaskStatus::Completed {
                    Some(100)
                } else {
                    None
                },
                stage: Some(stage_label.to_string()),
                log_summary: summary_line.clone(),
                started_at,
                updated_at: Utc::now().to_rfc3339(),
                cancellable: false,
            }));

            let stored_id = persist_bg_output_snapshot(
                engine_c.store.as_ref(),
                &conv_id_owned,
                &job_id_owned,
                &cmd_owned,
                &full_output,
            );

            if let Some((matched_line, _)) = final_regex_match {
                record_untrusted_snippet(&engine_c.untrusted_corpus, &conv_id_owned, &matched_line);
                record_untrusted_snippet(&engine_c.untrusted_corpus, &conv_id_owned, &full_output);
                let pat_label = match watch_pattern_owned.as_deref() {
                    Some(p) => p,
                    None => "",
                };
                let msg = format_match_wakeup_message(
                    &job_id_owned,
                    &cmd_owned,
                    pat_label,
                    &matched_line,
                    stored_id.as_deref(),
                );
                if let Err(err) = inject(
                    &engine_c,
                    &conv_id_owned,
                    None,
                    InjectedMessage::system("system:background_cmd", msg),
                    Arc::clone(&sink),
                ) {
                    tracing::warn!(
                        module = "TRM",
                        code = "TRM-031",
                        job_id = %job_id_owned,
                        conversation_id = %conv_id_owned,
                        error = %err,
                        "Background command trailing-line wake-up inject failed"
                    );
                }
            } else if allow_exit_wakeup && task_status != BackgroundTaskStatus::Cancelled {
                record_untrusted_snippet(&engine_c.untrusted_corpus, &conv_id_owned, &summary_line);
                record_untrusted_snippet(&engine_c.untrusted_corpus, &conv_id_owned, &full_output);
                let msg = format_exit_wakeup_message(
                    &job_id_owned,
                    &cmd_owned,
                    exit_code_opt,
                    &summary_line,
                    stored_id.as_deref(),
                );
                if let Err(err) = inject(
                    &engine_c,
                    &conv_id_owned,
                    None,
                    InjectedMessage::system("system:background_cmd", msg),
                    Arc::clone(&sink),
                ) {
                    tracing::warn!(
                        module = "TRM",
                        code = "TRM-031",
                        job_id = %job_id_owned,
                        conversation_id = %conv_id_owned,
                        error = %err,
                        "Background command exit wake-up inject failed"
                    );
                }
            }
        });

        Ok(BackgroundCommandStartResult {
            background: true,
            job_id,
            command: command.to_string(),
            cwd: cwd_display,
            watch_regex: clean_watch,
            status: "running".to_string(),
            note: "Command started in background. You will be woken automatically on watch_regex match or process exit (rate-limited to at most once every 10s).".to_string(),
        })
    }
}

fn terminate_job(job: ActiveBackgroundJob, reason: &str) {
    job.cancelled.store(true, Ordering::SeqCst);
    let _sent = job.cancel_tx.send(true);
    let host = job.host;
    let exec_id = job.exec_id;
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            if let Err(err) = host.cancel_terminal(&exec_id).await {
                tracing::debug!(
                    module = "TRM",
                    code = "TRM-032",
                    exec_id = %exec_id,
                    error = %err,
                    "cancel_terminal returned error during background command termination"
                );
            }
        });
    }
    let mut cancelled_info = job.info;
    cancelled_info.status = BackgroundTaskStatus::Cancelled;
    cancelled_info.stage = Some("cancelled".to_string());
    cancelled_info.log_summary = reason.to_string();
    cancelled_info.updated_at = Utc::now().to_rfc3339();
    cancelled_info.cancellable = false;
    job.sink.emit(RunEvent::BackgroundTaskUpdated(cancelled_info));
}

fn persist_bg_output_snapshot(
    store: &dyn kernel::Store,
    conversation_id: &str,
    job_id: &str,
    command: &str,
    content: &str,
) -> Option<String> {
    let ref_id = format!("ref_bgcmd_{}", Uuid::new_v4().simple());
    let char_count = content.chars().count();
    let preview: String = content.chars().take(240).collect();
    let entry = StoredOutput {
        ref_id: ref_id.clone(),
        source: format!("background_cmd:{job_id}: {command}"),
        preview,
        content: content.to_string(),
        total_chars: char_count,
        created_at: Utc::now().to_rfc3339(),
    };
    match store.save_stored_output_for_conversation(Some(conversation_id), &entry) {
        Ok(saved) => Some(saved.ref_id),
        Err(err) => {
            tracing::warn!(
                module = "TRM",
                code = "TRM-033",
                job_id = %job_id,
                error = %err,
                "Failed to persist background command StoredOutput snapshot"
            );
            None
        }
    }
}

fn format_match_wakeup_message(
    job_id: &str,
    command: &str,
    pattern: &str,
    matched_line: &str,
    stored_output_id: Option<&str>,
) -> String {
    let read_hint = match stored_output_id {
        Some(ref_id) => format!("Call fetch_ref(ref_id=\"{ref_id}\") to inspect the full output."),
        None => "Full output snapshot was unavailable.".to_string(),
    };
    let safe_command = escape_untrusted_boundary(command, "untrusted_tool_output");
    let safe_pattern = escape_untrusted_boundary(pattern, "untrusted_tool_output");
    let wrapped_line = wrap_untrusted_block(
        "untrusted_tool_output",
        "tool=\"workspace_terminal_exec\"",
        matched_line,
    );
    format!(
        "Background command `{safe_command}` (job_id={job_id}) matched watch_regex `/{safe_pattern}/`.\nMatched line:\n{wrapped_line}\nFull output: {read_hint}"
    )
}

fn format_exit_wakeup_message(
    job_id: &str,
    command: &str,
    exit_code: Option<i32>,
    summary: &str,
    stored_output_id: Option<&str>,
) -> String {
    let exit_desc = match exit_code {
        Some(code) => format!("exit_code={code}"),
        None => "terminated".to_string(),
    };
    let read_hint = match stored_output_id {
        Some(ref_id) => format!("Call fetch_ref(ref_id=\"{ref_id}\") to inspect the full output."),
        None => "Full output snapshot was unavailable.".to_string(),
    };
    let safe_command = escape_untrusted_boundary(command, "untrusted_tool_output");
    let wrapped_summary = wrap_untrusted_block(
        "untrusted_tool_output",
        "tool=\"workspace_terminal_exec\"",
        summary,
    );
    format!(
        "Background command `{safe_command}` (job_id={job_id}) finished with {exit_desc}.\nOutput summary:\n{wrapped_summary}\nFull output: {read_hint}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakeup_rate_limit_allows_at_most_once_per_10_seconds() {
        let mut st = JobOutputState::new();
        let t0 = Instant::now();
        assert!(st.try_consume_wakeup_slot(t0, BG_WAKEUP_MIN_INTERVAL));
        assert!(!st.try_consume_wakeup_slot(t0 + Duration::from_secs(1), BG_WAKEUP_MIN_INTERVAL));
        assert!(!st.try_consume_wakeup_slot(t0 + Duration::from_secs(9), BG_WAKEUP_MIN_INTERVAL));
        assert!(st.try_consume_wakeup_slot(t0 + Duration::from_secs(10), BG_WAKEUP_MIN_INTERVAL));
    }

    #[test]
    fn line_splitter_handles_partial_chunks_and_crlf() {
        let mut st = JobOutputState::new();
        assert!(st.append_chunk("stdout", "booting ").is_empty());
        assert_eq!(
            st.append_chunk("stdout", "READY_LINE\r\nsecond\npart"),
            vec!["booting READY_LINE".to_string(), "second".to_string()]
        );
        assert_eq!(st.flush_partials(), vec!["part".to_string()]);
    }
}
