use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use kernel::{
    AppError, EventSink, HarnessAttemptResetPayload, HarnessDeltaPayload, HarnessErrorPayload,
    HarnessEvent, HarnessPhase, HarnessPhasePayload, RunTraceEvent, Store,
};

use crate::run::runner::PreparedRun;

#[derive(Debug, Default)]
pub(crate) struct ReasoningTimer {
    started_at: Option<Instant>,
    duration_ms: Option<u64>,
}

impl ReasoningTimer {
    pub(crate) fn on_reasoning_delta(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
        self.duration_ms = None;
    }

    pub(crate) fn on_content_or_tool_after_reasoning(&mut self) {
        if let Some(start) = self.started_at {
            if self.duration_ms.is_none() {
                let elapsed = start.elapsed().as_millis().max(1) as u64;
                self.duration_ms = Some(elapsed);
            }
        }
    }

    pub(crate) fn finish(&mut self) -> Option<u64> {
        if let Some(ms) = self.duration_ms {
            return Some(ms);
        }
        self.started_at
            .map(|start| start.elapsed().as_millis().max(1) as u64)
    }
}

pub(crate) fn combine_turn_text(acc: &str, extra: &str) -> String {
    if acc.is_empty() {
        extra.to_string()
    } else if extra.is_empty() {
        acc.to_string()
    } else {
        format!("{acc}{extra}")
    }
}

pub(crate) struct TerminalTrackingSink {
    inner: Arc<dyn EventSink>,
    terminal_phase_emitted: AtomicBool,
    terminal_error_emitted: AtomicBool,
}

impl TerminalTrackingSink {
    pub(crate) fn new(inner: Arc<dyn EventSink>) -> Self {
        Self {
            inner,
            terminal_phase_emitted: AtomicBool::new(false),
            terminal_error_emitted: AtomicBool::new(false),
        }
    }

    pub(crate) fn terminal_phase_emitted(&self) -> bool {
        self.terminal_phase_emitted.load(Ordering::SeqCst)
    }

    pub(crate) fn terminal_error_emitted(&self) -> bool {
        self.terminal_error_emitted.load(Ordering::SeqCst)
    }
}

impl EventSink for TerminalTrackingSink {
    fn emit(&self, event: HarnessEvent) {
        match &event {
            HarnessEvent::Phase(payload)
                if matches!(
                    payload.phase,
                    HarnessPhase::Completed | HarnessPhase::Cancelled | HarnessPhase::Failed
                ) =>
            {
                self.terminal_phase_emitted.store(true, Ordering::SeqCst);
            }
            HarnessEvent::Error(payload) if payload.terminal => {
                self.terminal_error_emitted.store(true, Ordering::SeqCst);
            }
            _ => {}
        }
        self.inner.emit(event);
    }
}

pub(crate) struct RunIdentity {
    pub(crate) run_id: String,
    pub(crate) conversation_id: String,
    pub(crate) assistant_message_id: String,
}

pub(crate) fn emit_terminal_failure_if_missing(
    tracked_sink: &TerminalTrackingSink,
    identity: &RunIdentity,
    err: &AppError,
) {
    let err_msg = err.to_string();
    if !tracked_sink.terminal_error_emitted() {
        tracked_sink.emit(HarnessEvent::Error(HarnessErrorPayload {
            run_id: identity.run_id.clone(),
            conversation_id: identity.conversation_id.clone(),
            message_id: identity.assistant_message_id.clone(),
            message: err_msg.clone(),
            retry_attempt: None,
            terminal: true,
            error_code: Some(err.code().to_string()),
            source_file: err.source_file().map(ToString::to_string),
            source_line: err.source_line(),
            module_path: err.module_path().map(ToString::to_string),
        }));
    }
    if !tracked_sink.terminal_phase_emitted() {
        tracked_sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
            run_id: identity.run_id.clone(),
            conversation_id: identity.conversation_id.clone(),
            message_id: identity.assistant_message_id.clone(),
            phase: HarnessPhase::Failed,
            detail: Some(err_msg),
        }));
    }
}

pub(crate) fn emit_delta_pair(
    reasoning: &str,
    content: &str,
    reasoning_timer: &std::sync::Mutex<ReasoningTimer>,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) {
    if !reasoning.is_empty() {
        if let Ok(mut timer) = reasoning_timer.lock() {
            timer.on_reasoning_delta();
        }
        sink.emit(HarnessEvent::Reasoning(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: reasoning.to_string(),
        }));
    }
    if !content.is_empty() {
        if let Ok(mut timer) = reasoning_timer.lock() {
            timer.on_content_or_tool_after_reasoning();
        }
        sink.emit(HarnessEvent::Delta(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: content.to_string(),
        }));
    }
}

pub(crate) fn emit_phase(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    phase: HarnessPhase,
    detail: Option<String>,
) {
    sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        phase,
        detail,
    }));
}

pub(crate) fn emit_error(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    message: &str,
    retry_attempt: Option<u32>,
    terminal: bool,
) {
    sink.emit(HarnessEvent::Error(HarnessErrorPayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        message: message.to_string(),
        retry_attempt,
        terminal,
        error_code: None,
        source_file: None,
        source_line: None,
        module_path: None,
    }));
}

pub(crate) fn emit_app_error(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    err: &AppError,
    retry_attempt: Option<u32>,
    terminal: bool,
) {
    sink.emit(HarnessEvent::Error(HarnessErrorPayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        message: err.to_string(),
        retry_attempt,
        terminal,
        error_code: Some(err.code().to_string()),
        source_file: err.source_file().map(ToString::to_string),
        source_line: err.source_line(),
        module_path: err.module_path().map(ToString::to_string),
    }));
}

pub(crate) fn emit_attempt_reset(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    turn: u32,
    attempt: u32,
) {
    sink.emit(HarnessEvent::AttemptReset(HarnessAttemptResetPayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        turn,
        attempt,
    }));
}

pub(crate) fn phase_label(phase: HarnessPhase) -> &'static str {
    match phase {
        HarnessPhase::Idle => "idle",
        HarnessPhase::CompilingPrompt => "compiling_prompt",
        HarnessPhase::Streaming => "streaming",
        HarnessPhase::ExecutingTool => "executing_tool",
        HarnessPhase::AwaitingApproval => "awaiting_approval",
        HarnessPhase::SelfHealing => "self_healing",
        HarnessPhase::Completed => "completed",
        HarnessPhase::Cancelled => "cancelled",
        HarnessPhase::Failed => "failed",
    }
}

/// Logs full structured `AppError` details (`code`, `class`, `detail`, `causes`) into `tracing`
/// so diagnostics never lose internal error context (Section 7.1 / 7.2).
pub(crate) fn log_app_error(run_id: &str, conversation_id: &str, event: &str, err: &AppError) {
    let payload = err.to_payload();
    tracing::error!(
        module = "RUN",
        event = %event,
        run_id = %run_id,
        conversation_id = %conversation_id,
        error_code = %payload.code,
        error_class = ?payload.class,
        source_file = payload.source_file.as_deref().unwrap_or(""),
        source_line = payload.source_line.unwrap_or(0),
        module_path = payload.module_path.as_deref().unwrap_or(""),
        detail = %payload.detail,
        causes = ?payload.causes,
        "{}",
        err
    );
}

/// Persists ordered `RunTraceEvent` rows into `Store::append_run_trace` for the Diagnostics panel.
pub(crate) struct RunTraceRecorder<'a> {
    store: &'a dyn Store,
    run_id: String,
    parent_run_id: Option<String>,
    conversation_id: String,
    role: String,
    seq: AtomicU64,
}

impl<'a> RunTraceRecorder<'a> {
    pub(crate) fn new(store: &'a dyn Store, run_id: &str, conversation_id: &str) -> Self {
        Self::with_parent_and_role(store, run_id, None, conversation_id, "assistant")
    }

    pub(crate) fn with_parent_and_role(
        store: &'a dyn Store,
        run_id: &str,
        parent_run_id: Option<&str>,
        conversation_id: &str,
        role: &str,
    ) -> Self {
        Self {
            store,
            run_id: run_id.to_string(),
            parent_run_id: parent_run_id.map(ToString::to_string),
            conversation_id: conversation_id.to_string(),
            role: role.to_string(),
            seq: AtomicU64::new(0),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &self,
        phase: HarnessPhase,
        turn: u32,
        attempt: u32,
        step: u32,
        event: &str,
        error_code: Option<&str>,
        summary: impl Into<String>,
    ) {
        let next_seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let record = RunTraceEvent {
            run_id: self.run_id.clone(),
            parent_run_id: self.parent_run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            seq: next_seq,
            ts: Utc::now().to_rfc3339(),
            phase: phase_label(phase).to_string(),
            turn,
            attempt,
            step,
            role: Some(self.role.clone()),
            event: event.to_string(),
            error_code: error_code.map(ToString::to_string),
            summary: summary.into(),
        };
        if let Err(err) = self.store.append_run_trace(&record) {
            tracing::warn!(
                code = "RUN-015",
                run_id = %self.run_id,
                seq = next_seq,
                error = %err,
                "Failed to persist run_trace record"
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_error(
        &self,
        phase: HarnessPhase,
        turn: u32,
        attempt: u32,
        step: u32,
        event: &str,
        err: &AppError,
        duration_ms: u32,
        tokens: u32,
    ) {
        let loc_tag = match (err.source_file(), err.source_line()) {
            (Some(file), Some(line)) => format!(" [{file}:{line}]"),
            (Some(file), None) => format!(" [{file}]"),
            _ => String::new(),
        };
        let summary = format!("{}{}", err, loc_tag);
        self.record(phase, turn, attempt, step, event, Some(err.code()), summary);
        if let Err(store_err) = self.store.record_telemetry_metric(
            event,
            Some(err.code()),
            err.source_file(),
            err.source_line(),
            err.module_path(),
            duration_ms,
            tokens,
        ) {
            tracing::warn!(
                code = "RUN-016",
                run_id = %self.run_id,
                error = %store_err,
                "Failed to record telemetry error metric"
            );
        }
    }

    pub(crate) fn record_completion_metric(&self, event: &str, duration_ms: u32, tokens: u32) {
        if let Err(store_err) = self
            .store
            .record_telemetry_metric(event, None, None, None, None, duration_ms, tokens)
        {
            tracing::warn!(
                code = "RUN-016",
                run_id = %self.run_id,
                error = %store_err,
                "Failed to record telemetry completion metric"
            );
        }
    }
}
