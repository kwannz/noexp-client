use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, RunAttemptResetPayload, RunDeltaPayload,
    RunErrorPayload, RunEvent, RunPhase, RunPhasePayload, RunTraceEvent, Store,
    StreamingMessageSnapshot,
};

use crate::run::batch_sink::{CoalescingEventSink, SequencingSink};
use crate::run::runner::PreparedRun;

const INCREMENTAL_FLUSH_FIRST_N_DELTAS: u64 = 16;
const INCREMENTAL_FLUSH_MIN_BYTES: usize = 4096;
const INCREMENTAL_FLUSH_INTERVAL: Duration = Duration::from_millis(25);

/// Centralized enum-driven run phase transition guard (Card 1.2 / M4 / E0).
/// Asserts in debug builds and returns a coded `RUN-050` bug error in release builds
/// if any caller attempts to transition out of a terminal phase.
pub fn transition_run_phase(
    current: RunPhase,
    next: RunPhase,
    run_id: &str,
    conversation_id: &str,
) -> AppResult<RunPhase> {
    match current {
        RunPhase::Idle
        | RunPhase::CompilingPrompt
        | RunPhase::Streaming
        | RunPhase::ExecutingTool
        | RunPhase::AwaitingApproval
        | RunPhase::SelfHealing => Ok(next),
        RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed | RunPhase::Interrupted => {
            let err = AppError::bug(
                "RUN-050",
                format!(
                    "Invariant violated: run phase cannot transition out of terminal state {:?} -> {:?} (run_id={}, conversation_id={})",
                    current, next, run_id, conversation_id
                ),
                file!(),
                line!(),
            )
            .with_run_id(run_id);
            tracing::error!(
                code = "RUN-050",
                run_id = %run_id,
                conversation_id = %conversation_id,
                from_phase = ?current,
                to_phase = ?next,
                "Rejected phase transition out of terminal state"
            );
            debug_assert!(
                false,
                "RUN-050: run {run_id} (conversation {conversation_id}) attempted phase transition {current:?} -> {next:?} after terminal state"
            );
            Err(err)
        }
    }
}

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

#[derive(Debug, Clone)]
struct RunEventState {
    phase: RunPhase,
    next_seq: u64,
    terminal_phase_emitted: bool,
    terminal_error_emitted: bool,
    done_emitted: bool,
    settled_output: Option<StreamingMessageSnapshot>,
    committed_content: String,
    committed_reasoning: String,
    attempt_content: String,
    attempt_reasoning: String,
    delta_count: u64,
    unflushed_bytes: usize,
    last_flush_at: Option<Instant>,
}

impl RunEventState {
    fn partial_output(&self) -> (String, Option<String>) {
        let content = combine_turn_text(&self.committed_content, &self.attempt_content);
        let reasoning = combine_turn_text(&self.committed_reasoning, &self.attempt_reasoning);
        (content, (!reasoning.is_empty()).then_some(reasoning))
    }
}

impl Default for RunEventState {
    fn default() -> Self {
        Self {
            phase: RunPhase::Idle,
            next_seq: 0,
            terminal_phase_emitted: false,
            terminal_error_emitted: false,
            done_emitted: false,
            settled_output: None,
            committed_content: String::new(),
            committed_reasoning: String::new(),
            attempt_content: String::new(),
            attempt_reasoning: String::new(),
            delta_count: 0,
            unflushed_bytes: 0,
            last_flush_at: None,
        }
    }
}

struct RunPersistenceContext {
    store: Arc<dyn Store>,
    parent_run_id: Option<String>,
    conversation_id: String,
    assistant_message_id: String,
    model_id: String,
}

enum PendingStoreAction {
    None,
    PersistPhase(RunPhase),
    FlushPartial {
        content: String,
        reasoning: Option<String>,
    },
}

pub(crate) struct TerminalTrackingSink {
    inner: CoalescingEventSink,
    root_run_id: String,
    persistence: Option<RunPersistenceContext>,
    runs: Mutex<HashMap<String, RunEventState>>,
}

impl TerminalTrackingSink {
    #[cfg(test)]
    pub(crate) fn new(inner: Arc<dyn EventSink>, root_run_id: impl Into<String>) -> Self {
        Self {
            inner: CoalescingEventSink::new(Arc::new(SequencingSink::new(inner))),
            root_run_id: root_run_id.into(),
            persistence: None,
            runs: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn with_persistence(
        inner: Arc<dyn EventSink>,
        prepared: &PreparedRun,
        store: Arc<dyn Store>,
    ) -> Self {
        if let Err(err) = store.upsert_run_state(
            &prepared.run_id,
            prepared.parent_run_id.as_deref(),
            &prepared.conversation_id,
            &prepared.assistant_message_id,
            &prepared.model_id,
            RunPhase::CompilingPrompt,
        ) {
            tracing::warn!(
                code = "RUN-058",
                run_id = %prepared.run_id,
                error = %err,
                "Failed to persist initial run lifecycle row"
            );
        }
        Self {
            inner: CoalescingEventSink::new(Arc::new(SequencingSink::new(inner))),
            root_run_id: prepared.run_id.clone(),
            persistence: Some(RunPersistenceContext {
                store,
                parent_run_id: prepared.parent_run_id.clone(),
                conversation_id: prepared.conversation_id.clone(),
                assistant_message_id: prepared.assistant_message_id.clone(),
                model_id: prepared.model_id.clone(),
            }),
            runs: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn flush(&self) {
        self.inner.flush();
    }

    fn lock_runs(&self) -> std::sync::MutexGuard<'_, HashMap<String, RunEventState>> {
        match self.runs.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::error!(
                    code = "RUN-054",
                    run_id = %self.root_run_id,
                    "TerminalTrackingSink mutex was poisoned; recovering state"
                );
                poisoned.into_inner()
            }
        }
    }

    pub(crate) fn settle_message(&self, snapshot: StreamingMessageSnapshot) {
        self.lock_runs()
            .entry(self.root_run_id.clone())
            .or_default()
            .settled_output = Some(snapshot);
    }

    pub(crate) fn live_message(&self) -> Option<StreamingMessageSnapshot> {
        let persist = self.persistence.as_ref()?;
        let runs = self.lock_runs();
        let state = runs.get(&self.root_run_id)?;
        if state.phase.is_terminal() {
            return None;
        }
        if let Some(settled) = &state.settled_output {
            return Some(settled.clone());
        }
        if state.delta_count == 0 {
            return None;
        }
        let (content, reasoning) = state.partial_output();
        Some(StreamingMessageSnapshot {
            message_id: persist.assistant_message_id.clone(),
            content,
            reasoning,
            reasoning_duration_ms: None,
            token_usage: None,
        })
    }

    pub(crate) fn terminal_phase_emitted(&self) -> bool {
        let guard = self.lock_runs();
        guard
            .get(&self.root_run_id)
            .is_some_and(|s| s.terminal_phase_emitted)
    }

    pub(crate) fn terminal_error_emitted(&self) -> bool {
        let guard = self.lock_runs();
        guard
            .get(&self.root_run_id)
            .is_some_and(|s| s.terminal_error_emitted)
    }
}

impl EventSink for TerminalTrackingSink {
    fn emit(&self, mut event: RunEvent) {
        // A subscriber may panic while consuming a buffered delta. Deliver pending bytes
        // before marking the terminal event delivered, so recovery can still publish it.
        if matches!(&event, RunEvent::Error(error) if error.terminal)
            || matches!(&event, RunEvent::Phase(phase) if phase.phase.is_terminal())
            || matches!(&event, RunEvent::Done(_))
        {
            self.inner.flush();
        }
        let (should_emit, store_action) = {
            let mut guard = self.lock_runs();
            let mut action = PendingStoreAction::None;
            let emit_ok = match &mut event {
                RunEvent::Phase(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    match transition_run_phase(
                        state.phase,
                        payload.phase,
                        &payload.run_id,
                        &payload.conversation_id,
                    ) {
                        Ok(next_phase) => {
                            state.phase = next_phase;
                            let is_terminal = next_phase.is_terminal();
                            payload.terminal = is_terminal;
                            if is_terminal {
                                state.terminal_phase_emitted = true;
                            }
                            if payload.run_id == self.root_run_id {
                                if next_phase == RunPhase::ExecutingTool {
                                    if !state.attempt_content.is_empty() {
                                        if !state.committed_content.is_empty()
                                            && !state.committed_content.ends_with('\n')
                                        {
                                            state.committed_content.push_str("\n\n");
                                        }
                                        state.committed_content.push_str(&state.attempt_content);
                                        state.attempt_content.clear();
                                    }
                                    if !state.attempt_reasoning.is_empty() {
                                        state
                                            .committed_reasoning
                                            .push_str(&state.attempt_reasoning);
                                        state.attempt_reasoning.clear();
                                    }
                                }
                                if self.persistence.is_some() {
                                    action = PendingStoreAction::PersistPhase(next_phase);
                                }
                            }
                            state.next_seq = state.next_seq.saturating_add(1);
                            payload.seq = Some(state.next_seq);
                            true
                        }
                        Err(_) => false,
                    }
                }
                RunEvent::Done(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if state.done_emitted {
                        tracing::error!(
                            code = "RUN-051",
                            run_id = %payload.run_id,
                            conversation_id = %payload.conversation_id,
                            "Rejected duplicate harness:done terminal event"
                        );
                        debug_assert!(
                            false,
                            "RUN-051: duplicate harness:done for run {}",
                            payload.run_id
                        );
                        false
                    } else {
                        state.done_emitted = true;
                        payload.terminal = true;
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        true
                    }
                }
                RunEvent::Error(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if payload.terminal {
                        if state.terminal_error_emitted {
                            tracing::error!(
                                code = "RUN-052",
                                run_id = %payload.run_id,
                                conversation_id = %payload.conversation_id,
                                "Rejected duplicate terminal harness:error event"
                            );
                            debug_assert!(
                                false,
                                "RUN-052: duplicate terminal harness:error for run {}",
                                payload.run_id
                            );
                            false
                        } else {
                            state.terminal_error_emitted = true;
                            state.next_seq = state.next_seq.saturating_add(1);
                            payload.seq = Some(state.next_seq);
                            true
                        }
                    } else if state.phase.is_terminal() {
                        tracing::error!(
                            code = "RUN-053",
                            run_id = %payload.run_id,
                            conversation_id = %payload.conversation_id,
                            phase = ?state.phase,
                            "Rejected non-terminal harness:error after terminal phase"
                        );
                        false
                    } else {
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        true
                    }
                }
                RunEvent::Reasoning(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if state.phase.is_terminal() {
                        tracing::error!(
                            code = "RUN-053",
                            run_id = %payload.run_id,
                            conversation_id = %payload.conversation_id,
                            phase = ?state.phase,
                            "Rejected reasoning event after terminal phase"
                        );
                        debug_assert!(
                            false,
                            "RUN-053: reasoning emitted after terminal phase {:?} for run {}",
                            state.phase, payload.run_id
                        );
                        false
                    } else {
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        if payload.run_id == self.root_run_id && self.persistence.is_some() {
                            state.attempt_reasoning.push_str(&payload.delta);
                            state.delta_count = state.delta_count.saturating_add(1);
                            state.unflushed_bytes =
                                state.unflushed_bytes.saturating_add(payload.delta.len());
                            if should_flush_partial(state) {
                                state.unflushed_bytes = 0;
                                state.last_flush_at = Some(Instant::now());
                                let (content, reasoning) = state.partial_output();
                                action = PendingStoreAction::FlushPartial { content, reasoning };
                            }
                        }
                        true
                    }
                }
                RunEvent::Delta(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if state.phase.is_terminal() {
                        tracing::error!(
                            code = "RUN-053",
                            run_id = %payload.run_id,
                            conversation_id = %payload.conversation_id,
                            phase = ?state.phase,
                            "Rejected delta event after terminal phase"
                        );
                        debug_assert!(
                            false,
                            "RUN-053: delta emitted after terminal phase {:?} for run {}",
                            state.phase, payload.run_id
                        );
                        false
                    } else {
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        if payload.run_id == self.root_run_id && self.persistence.is_some() {
                            state.attempt_content.push_str(&payload.delta);
                            state.delta_count = state.delta_count.saturating_add(1);
                            state.unflushed_bytes =
                                state.unflushed_bytes.saturating_add(payload.delta.len());
                            if should_flush_partial(state) {
                                state.unflushed_bytes = 0;
                                state.last_flush_at = Some(Instant::now());
                                let (content, reasoning) = state.partial_output();
                                action = PendingStoreAction::FlushPartial { content, reasoning };
                            }
                        }
                        true
                    }
                }
                RunEvent::AttemptReset(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if state.phase.is_terminal() {
                        tracing::error!(
                            code = "RUN-053",
                            run_id = %payload.run_id,
                            conversation_id = %payload.conversation_id,
                            phase = ?state.phase,
                            "Rejected attempt_reset event after terminal phase"
                        );
                        false
                    } else {
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        if payload.run_id == self.root_run_id && self.persistence.is_some() {
                            let had_attempt_data = !state.attempt_content.is_empty()
                                || !state.attempt_reasoning.is_empty();
                            state.attempt_content.clear();
                            state.attempt_reasoning.clear();
                            state.unflushed_bytes = 0;
                            if had_attempt_data {
                                state.last_flush_at = Some(Instant::now());
                                let reasoning = (!state.committed_reasoning.is_empty())
                                    .then(|| state.committed_reasoning.clone());
                                action = PendingStoreAction::FlushPartial {
                                    content: state.committed_content.clone(),
                                    reasoning,
                                };
                            }
                        }
                        true
                    }
                }
                RunEvent::UsageUpdate(payload) => {
                    let state = guard.entry(payload.run_id.clone()).or_default();
                    if state.phase.is_terminal() {
                        false
                    } else {
                        state.next_seq = state.next_seq.saturating_add(1);
                        payload.seq = Some(state.next_seq);
                        true
                    }
                }
                RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BrowserSpaceUpdated(_)
                | RunEvent::SshStatusUpdated(_)
                | RunEvent::MemoryRemembered(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::TerminalStreamChunk(_)
                | RunEvent::QueueUpdated(_)
                | RunEvent::ConversationWorkspaceCreated(_)
                | RunEvent::ComputerControl(_)
                | RunEvent::GroupRound(_)
                | RunEvent::CompactionStart(_)
                | RunEvent::CompactionEnd(_)
                | RunEvent::AccountSignIn(_)
                | RunEvent::ConversationTitleUpdated(_) => true,
            };
            (emit_ok, action)
        };

        if let Some(ref persist) = self.persistence {
            match store_action {
                PendingStoreAction::None => {}
                PendingStoreAction::PersistPhase(phase) => {
                    if let Err(err) = persist.store.upsert_run_state(
                        &self.root_run_id,
                        persist.parent_run_id.as_deref(),
                        &persist.conversation_id,
                        &persist.assistant_message_id,
                        &persist.model_id,
                        phase,
                    ) {
                        tracing::warn!(
                            code = "RUN-058",
                            run_id = %self.root_run_id,
                            phase = ?phase,
                            error = %err,
                            "Failed to persist run phase transition"
                        );
                    }
                }
                PendingStoreAction::FlushPartial { content, reasoning } => {
                    if let Err(err) = persist.store.update_message_content_and_usage(
                        &persist.assistant_message_id,
                        &content,
                        reasoning.as_deref(),
                        None,
                    ) {
                        tracing::warn!(
                            code = "RUN-059",
                            run_id = %self.root_run_id,
                            message_id = %persist.assistant_message_id,
                            error = %err,
                            "Failed to incrementally flush streamed output to SQLite"
                        );
                    }
                }
            }
        }

        if should_emit {
            self.inner.emit(event);
        }
    }
}

fn should_flush_partial(state: &RunEventState) -> bool {
    state.delta_count <= INCREMENTAL_FLUSH_FIRST_N_DELTAS
        || state.unflushed_bytes >= INCREMENTAL_FLUSH_MIN_BYTES
        || match state.last_flush_at {
            Some(prev) => prev.elapsed() >= INCREMENTAL_FLUSH_INTERVAL,
            None => true,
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
        tracked_sink.emit(RunEvent::Error(RunErrorPayload {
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
            seq: None,
            error_class: Some(err.class()),
        }));
    }
    if !tracked_sink.terminal_phase_emitted() {
        tracked_sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: identity.run_id.clone(),
            conversation_id: identity.conversation_id.clone(),
            message_id: identity.assistant_message_id.clone(),
            phase: RunPhase::Failed,
            detail: Some(err_msg),
            seq: None,
            terminal: true,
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
        sink.emit(RunEvent::Reasoning(RunDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: reasoning.to_string(),
            seq: None,
        }));
    }
    if !content.is_empty() {
        if let Ok(mut timer) = reasoning_timer.lock() {
            timer.on_content_or_tool_after_reasoning();
        }
        sink.emit(RunEvent::Delta(RunDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: content.to_string(),
            seq: None,
        }));
    }
}

pub(crate) fn emit_phase(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    phase: RunPhase,
    detail: Option<String>,
) {
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        phase,
        detail,
        seq: None,
        terminal: phase.is_terminal(),
    }));
}

pub(crate) fn emit_error(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    message: &str,
    retry_attempt: Option<u32>,
    terminal: bool,
) {
    sink.emit(RunEvent::Error(RunErrorPayload {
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
        seq: None,
        error_class: None,
    }));
}

pub(crate) fn emit_app_error(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    err: &AppError,
    class: ErrorClass,
    retry_attempt: Option<u32>,
    terminal: bool,
) {
    sink.emit(RunEvent::Error(RunErrorPayload {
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
        seq: None,
        error_class: Some(class),
    }));
}

pub(crate) fn emit_attempt_reset(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    turn: u32,
    attempt: u32,
) {
    sink.emit(RunEvent::AttemptReset(RunAttemptResetPayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        turn,
        attempt,
        seq: None,
    }));
}

pub(crate) fn phase_label(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Idle => "idle",
        RunPhase::CompilingPrompt => "compiling_prompt",
        RunPhase::Streaming => "streaming",
        RunPhase::ExecutingTool => "executing_tool",
        RunPhase::AwaitingApproval => "awaiting_approval",
        RunPhase::SelfHealing => "self_healing",
        RunPhase::Completed => "completed",
        RunPhase::Cancelled => "cancelled",
        RunPhase::Failed => "failed",
        RunPhase::Interrupted => "interrupted",
    }
}

pub(crate) fn record_run_tool_state(
    store: &dyn Store,
    run_id: &str,
    tool_name: &str,
    status: &str,
) {
    if let Err(err) = store.update_run_tool_state(run_id, tool_name, status) {
        tracing::warn!(
            code = "RUN-058",
            run_id = %run_id,
            tool = %tool_name,
            status = %status,
            error = %err,
            "Failed to persist run tool lifecycle state"
        );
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
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &self,
        phase: RunPhase,
        turn: u32,
        attempt: u32,
        step: u32,
        event: &str,
        error_code: Option<&str>,
        summary: impl Into<String>,
    ) {
        let record = RunTraceEvent {
            run_id: self.run_id.clone(),
            parent_run_id: self.parent_run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            seq: 0,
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
                error = %err,
                "Failed to persist run_trace record"
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_error(
        &self,
        phase: RunPhase,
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
        if let Err(store_err) =
            self.store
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_non_terminal_transitions_succeed_and_reach_terminal() {
        let mut phase = RunPhase::Idle;
        for next in [
            RunPhase::CompilingPrompt,
            RunPhase::Streaming,
            RunPhase::ExecutingTool,
            RunPhase::AwaitingApproval,
            RunPhase::SelfHealing,
            RunPhase::Completed,
        ] {
            phase = transition_run_phase(phase, next, "run-ok", "conv-ok")
                .expect("valid transition must succeed");
            assert_eq!(phase, next);
        }
        assert!(phase.is_terminal());
    }

    #[test]
    #[should_panic(expected = "RUN-050")]
    fn transition_out_of_terminal_completed_panics_in_debug() {
        let _ = transition_run_phase(
            RunPhase::Completed,
            RunPhase::Streaming,
            "run-term",
            "conv-term",
        );
    }

    #[test]
    #[should_panic(expected = "RUN-050")]
    fn transition_out_of_terminal_failed_panics_in_debug() {
        let _ = transition_run_phase(
            RunPhase::Failed,
            RunPhase::Cancelled,
            "run-term",
            "conv-term",
        );
    }

    #[test]
    fn terminal_tracking_sink_stamps_monotonic_seq_and_terminal_flag() {
        let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let captured_clone = Arc::clone(&captured);
        let inner: Arc<dyn EventSink> = Arc::new(move |ev| {
            captured_clone.lock().expect("lock").push(ev);
        });
        let sink = TerminalTrackingSink::new(inner, "run-seq");
        sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: "run-seq".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            phase: RunPhase::CompilingPrompt,
            detail: None,
            seq: None,
            terminal: false,
        }));
        sink.emit(RunEvent::Delta(RunDeltaPayload {
            run_id: "run-seq".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            delta: "hello".to_string(),
            seq: None,
        }));
        sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: "run-seq".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            phase: RunPhase::Completed,
            detail: None,
            seq: None,
            terminal: false,
        }));

        let emitted = captured.lock().expect("lock");
        let seqs: Vec<Option<u64>> = emitted.iter().map(RunEvent::seq).collect();
        assert_eq!(seqs, vec![Some(1), Some(2), Some(3)]);
        match &emitted[2] {
            RunEvent::Phase(p) => {
                assert!(p.terminal, "terminal phase payload must set terminal=true");
            }
            other => panic!("expected terminal phase event, got {other:?}"),
        }
        assert!(sink.terminal_phase_emitted());
    }
}
