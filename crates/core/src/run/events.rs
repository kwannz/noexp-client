use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use kernel::{
    AppError, EventSink, HarnessDeltaPayload, HarnessErrorPayload, HarnessEvent,
    HarnessPhase, HarnessPhasePayload,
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
    }));
}
