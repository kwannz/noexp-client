//! 16ms leading-edge micro-batch coalescing `EventSink` (Card 3.5).
//!
//! Coalesces high-frequency `Delta`, `Reasoning`, and `TerminalStreamChunk` bursts
//! into <= 60 Hz batches while preserving:
//! - 0ms leading-edge latency for the first delta and low-frequency tokens (`C1`)
//! - 0ms control latency via immediate flush before `Phase`, `Done`, `Error`,
//!   `AttemptReset`, `Ask*`, and other non-streaming events
//! - Byte-exact ordering and contiguous monotonic `seq` assignment when placed
//!   upstream of `TerminalTrackingSink` (`C2`, `C3 >= 2000 chunks/s`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use kernel::{EventSink, RunDeltaPayload, RunEvent, TerminalStreamChunkPayload};

/// Stamps strictly monotonic per-run `seq` numbers on every run event right as it leaves
/// `CoalescingEventSink`, guaranteeing gapless `1, 2, 3, ...` sequencing after coalescing.
pub(crate) struct SequencingSink {
    inner: Arc<dyn EventSink>,
    seqs: Mutex<HashMap<String, u64>>,
}

impl SequencingSink {
    pub(crate) fn new(inner: Arc<dyn EventSink>) -> Self {
        Self {
            inner,
            seqs: Mutex::new(HashMap::new()),
        }
    }

    fn next_seq(&self, run_id: &str) -> u64 {
        let mut guard = match self.seqs.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(run_id.to_string()).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    }
}

impl EventSink for SequencingSink {
    fn emit(&self, mut event: RunEvent) {
        match &mut event {
            RunEvent::Phase(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::Done(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::Error(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::Reasoning(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::Delta(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::AttemptReset(p) => p.seq = Some(self.next_seq(&p.run_id)),
            RunEvent::UsageUpdate(p) => p.seq = Some(self.next_seq(&p.run_id)),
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
            | RunEvent::ConversationTitleUpdated(_) => {}
        }
        self.inner.emit(event);
    }
}

pub(crate) const STREAM_COALESCE_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const STREAM_COALESCE_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug)]
enum PendingStreamEvent {
    Delta(RunDeltaPayload),
    Reasoning(RunDeltaPayload),
    Terminal(TerminalStreamChunkPayload),
}

impl PendingStreamEvent {
    fn into_event(self) -> RunEvent {
        match self {
            Self::Delta(p) => RunEvent::Delta(p),
            Self::Reasoning(p) => RunEvent::Reasoning(p),
            Self::Terminal(p) => RunEvent::TerminalStreamChunk(p),
        }
    }

    fn byte_len(&self) -> usize {
        match self {
            Self::Delta(p) | Self::Reasoning(p) => p.delta.len(),
            Self::Terminal(p) => p.chunk.len(),
        }
    }

    fn try_merge(&mut self, incoming: &RunEvent) -> bool {
        match self {
            Self::Delta(buf) => match incoming {
                RunEvent::Delta(inc)
                    if buf.run_id == inc.run_id
                        && buf.conversation_id == inc.conversation_id
                        && buf.message_id == inc.message_id =>
                {
                    buf.delta.push_str(&inc.delta);
                    true
                }
                RunEvent::Delta(_)
                | RunEvent::Reasoning(_)
                | RunEvent::TerminalStreamChunk(_)
                | RunEvent::Phase(_)
                | RunEvent::AttemptReset(_)
                | RunEvent::Done(_)
                | RunEvent::Error(_)
                | RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BrowserSpaceUpdated(_)
                | RunEvent::SshStatusUpdated(_)
                | RunEvent::MemoryRemembered(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::QueueUpdated(_)
                | RunEvent::UsageUpdate(_)
                | RunEvent::ConversationWorkspaceCreated(_)
                | RunEvent::ComputerControl(_)
                | RunEvent::GroupRound(_)
                | RunEvent::CompactionStart(_)
                | RunEvent::CompactionEnd(_)
                | RunEvent::AccountSignIn(_)
                | RunEvent::ConversationTitleUpdated(_) => false,
            },
            Self::Reasoning(buf) => match incoming {
                RunEvent::Reasoning(inc)
                    if buf.run_id == inc.run_id
                        && buf.conversation_id == inc.conversation_id
                        && buf.message_id == inc.message_id =>
                {
                    buf.delta.push_str(&inc.delta);
                    true
                }
                RunEvent::Delta(_)
                | RunEvent::Reasoning(_)
                | RunEvent::TerminalStreamChunk(_)
                | RunEvent::Phase(_)
                | RunEvent::AttemptReset(_)
                | RunEvent::Done(_)
                | RunEvent::Error(_)
                | RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BrowserSpaceUpdated(_)
                | RunEvent::SshStatusUpdated(_)
                | RunEvent::MemoryRemembered(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::QueueUpdated(_)
                | RunEvent::UsageUpdate(_)
                | RunEvent::ConversationWorkspaceCreated(_)
                | RunEvent::ComputerControl(_)
                | RunEvent::GroupRound(_)
                | RunEvent::CompactionStart(_)
                | RunEvent::CompactionEnd(_)
                | RunEvent::AccountSignIn(_)
                | RunEvent::ConversationTitleUpdated(_) => false,
            },
            Self::Terminal(buf) => match incoming {
                RunEvent::TerminalStreamChunk(inc)
                    if buf.exec_id == inc.exec_id
                        && buf.conversation_id == inc.conversation_id
                        && buf.stream == inc.stream =>
                {
                    buf.chunk.push_str(&inc.chunk);
                    true
                }
                RunEvent::Delta(_)
                | RunEvent::Reasoning(_)
                | RunEvent::TerminalStreamChunk(_)
                | RunEvent::Phase(_)
                | RunEvent::AttemptReset(_)
                | RunEvent::Done(_)
                | RunEvent::Error(_)
                | RunEvent::AskRequired(_)
                | RunEvent::AskResolved(_)
                | RunEvent::BrowserSpaceUpdated(_)
                | RunEvent::SshStatusUpdated(_)
                | RunEvent::MemoryRemembered(_)
                | RunEvent::BackgroundTaskUpdated(_)
                | RunEvent::QueueUpdated(_)
                | RunEvent::UsageUpdate(_)
                | RunEvent::ConversationWorkspaceCreated(_)
                | RunEvent::ComputerControl(_)
                | RunEvent::GroupRound(_)
                | RunEvent::CompactionStart(_)
                | RunEvent::CompactionEnd(_)
                | RunEvent::AccountSignIn(_)
                | RunEvent::ConversationTitleUpdated(_) => false,
            },
        }
    }
}

struct CoalesceState {
    pending: Option<PendingStreamEvent>,
    last_flush_at: Option<Instant>,
    timer_armed: bool,
}

struct CoalesceShared {
    inner: Arc<dyn EventSink>,
    interval: Duration,
    max_bytes: usize,
    state: Mutex<CoalesceState>,
    closed: AtomicBool,
    wake: Notify,
}

impl CoalesceShared {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, CoalesceState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::error!(
                    code = "RUN-068",
                    "CoalescingEventSink mutex was poisoned; recovering state"
                );
                poisoned.into_inner()
            }
        }
    }

    fn flush_now(&self) {
        let flushed = {
            let mut guard = self.lock_state();
            let item = guard.pending.take();
            if item.is_some() {
                guard.last_flush_at = Some(Instant::now());
            }
            item
        };
        if let Some(item) = flushed {
            self.inner.emit(item.into_event());
        }
    }

    fn arm_timer_if_needed(self: &Arc<Self>) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let should_spawn = {
            let mut guard = self.lock_state();
            if guard.timer_armed || guard.pending.is_none() {
                false
            } else {
                guard.timer_armed = true;
                true
            }
        };
        if !should_spawn {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            let mut guard = self.lock_state();
            guard.timer_armed = false;
            return;
        };
        let shared = Arc::clone(self);
        handle.spawn(async move {
            loop {
                if shared.closed.load(Ordering::Acquire) {
                    shared.flush_now();
                    let mut guard = shared.lock_state();
                    guard.timer_armed = false;
                    return;
                }
                let sleep_for = {
                    let mut guard = shared.lock_state();
                    if guard.pending.is_none() {
                        guard.timer_armed = false;
                        return;
                    }
                    match guard.last_flush_at {
                        Some(last) => shared.interval.saturating_sub(last.elapsed()),
                        None => Duration::ZERO,
                    }
                };
                if sleep_for.is_zero() {
                    shared.flush_now();
                    continue;
                }
                tokio::select! {
                    biased;
                    _ = shared.wake.notified() => {
                        if shared.closed.load(Ordering::Acquire) {
                            shared.flush_now();
                            let mut guard = shared.lock_state();
                            guard.timer_armed = false;
                            return;
                        }
                    }
                    _ = tokio::time::sleep(sleep_for) => {
                        shared.flush_now();
                    }
                }
            }
        });
    }
}

pub(crate) struct CoalescingEventSink {
    shared: Arc<CoalesceShared>,
}

impl CoalescingEventSink {
    pub(crate) fn new(inner: Arc<dyn EventSink>) -> Self {
        Self::with_limits(inner, STREAM_COALESCE_INTERVAL, STREAM_COALESCE_MAX_BYTES)
    }

    pub(crate) fn with_limits(
        inner: Arc<dyn EventSink>,
        interval: Duration,
        max_bytes: usize,
    ) -> Self {
        Self {
            shared: Arc::new(CoalesceShared {
                inner,
                interval,
                max_bytes: max_bytes.max(1),
                state: Mutex::new(CoalesceState {
                    pending: None,
                    last_flush_at: None,
                    timer_armed: false,
                }),
                closed: AtomicBool::new(false),
                wake: Notify::new(),
            }),
        }
    }

    pub(crate) fn flush(&self) {
        self.shared.flush_now();
    }

    fn into_pending(event: RunEvent) -> Result<PendingStreamEvent, RunEvent> {
        match event {
            RunEvent::Delta(p) => Ok(PendingStreamEvent::Delta(p)),
            RunEvent::Reasoning(p) => Ok(PendingStreamEvent::Reasoning(p)),
            RunEvent::TerminalStreamChunk(p) => Ok(PendingStreamEvent::Terminal(p)),
            other @ (RunEvent::Phase(_)
            | RunEvent::AttemptReset(_)
            | RunEvent::Done(_)
            | RunEvent::Error(_)
            | RunEvent::AskRequired(_)
            | RunEvent::AskResolved(_)
            | RunEvent::BrowserSpaceUpdated(_)
            | RunEvent::SshStatusUpdated(_)
            | RunEvent::MemoryRemembered(_)
            | RunEvent::BackgroundTaskUpdated(_)
            | RunEvent::QueueUpdated(_)
            | RunEvent::UsageUpdate(_)
            | RunEvent::ConversationWorkspaceCreated(_)
            | RunEvent::ComputerControl(_)
            | RunEvent::GroupRound(_)
            | RunEvent::CompactionStart(_)
            | RunEvent::CompactionEnd(_)
            | RunEvent::AccountSignIn(_)
            | RunEvent::ConversationTitleUpdated(_)) => Err(other),
        }
    }
}

impl Drop for CoalescingEventSink {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        self.shared.wake.notify_waiters();
        self.shared.flush_now();
    }
}

impl EventSink for CoalescingEventSink {
    fn emit(&self, event: RunEvent) {
        let stream_event = match Self::into_pending(event) {
            Ok(ev) => ev,
            Err(control_event) => {
                // Control / lifecycle event: flush any pending streaming bytes first (0ms control latency).
                self.shared.flush_now();
                self.shared.inner.emit(control_event);
                return;
            }
        };

        let mut to_emit_first: Option<RunEvent> = None;
        let mut to_emit_second: Option<RunEvent> = None;
        let mut needs_timer = false;

        {
            let mut guard = self.shared.lock_state();
            let now = Instant::now();
            let interval_elapsed = match guard.last_flush_at {
                None => true,
                Some(last) => now.duration_since(last) >= self.shared.interval,
            };

            let incoming_as_event = stream_event.into_event();
            match guard.pending.as_mut() {
                Some(pending) => {
                    if pending.try_merge(&incoming_as_event) {
                        if interval_elapsed || pending.byte_len() >= self.shared.max_bytes {
                            if let Some(done_buf) = guard.pending.take() {
                                to_emit_first = Some(done_buf.into_event());
                                guard.last_flush_at = Some(now);
                            }
                        } else {
                            needs_timer = true;
                        }
                    } else {
                        // Different stream kind or key: flush previous buffer immediately.
                        if let Some(prev) = guard.pending.take() {
                            to_emit_first = Some(prev.into_event());
                            guard.last_flush_at = Some(now);
                        }
                        if interval_elapsed {
                            to_emit_second = Some(incoming_as_event);
                            guard.last_flush_at = Some(now);
                        } else if let Ok(new_pending) = Self::into_pending(incoming_as_event) {
                            guard.pending = Some(new_pending);
                            needs_timer = true;
                        }
                    }
                }
                None => {
                    if interval_elapsed {
                        // Leading-edge immediate emit: 0ms overhead on first delta & slow streams.
                        to_emit_first = Some(incoming_as_event);
                        guard.last_flush_at = Some(now);
                    } else if let Ok(new_pending) = Self::into_pending(incoming_as_event) {
                        guard.pending = Some(new_pending);
                        needs_timer = true;
                    }
                }
            }
        }

        if let Some(ev) = to_emit_first {
            self.shared.inner.emit(ev);
        }
        if let Some(ev) = to_emit_second {
            self.shared.inner.emit(ev);
        }
        if needs_timer {
            self.shared.arm_timer_if_needed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{RunPhase, RunPhasePayload};

    fn delta_event(text: &str) -> RunEvent {
        RunEvent::Delta(RunDeltaPayload {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            delta: text.to_string(),
            seq: None,
        })
    }

    fn reasoning_event(text: &str) -> RunEvent {
        RunEvent::Reasoning(RunDeltaPayload {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            delta: text.to_string(),
            seq: None,
        })
    }

    fn phase_event(phase: RunPhase) -> RunEvent {
        RunEvent::Phase(RunPhasePayload {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-1".to_string(),
            phase,
            detail: None,
            seq: None,
            terminal: phase.is_terminal(),
        })
    }

    #[tokio::test]
    async fn leading_edge_zero_delay_coalesces_burst_and_flushes_on_control() {
        let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let cap_clone = Arc::clone(&captured);
        let inner: Arc<dyn EventSink> = Arc::new(move |ev| {
            cap_clone.lock().expect("lock").push(ev);
        });
        let sink = CoalescingEventSink::new(inner);

        // First delta emits immediately (0ms leading edge).
        sink.emit(delta_event("c0:"));
        assert_eq!(captured.lock().expect("lock").len(), 1);

        // Rapid burst of 500 deltas within <16ms coalesces into pending buffer.
        let mut expected = String::from("c0:");
        for i in 1..500 {
            let chunk = format!("c{i}:");
            expected.push_str(&chunk);
            sink.emit(delta_event(&chunk));
        }

        // Control event immediately flushes all pending deltas before emitting itself.
        sink.emit(phase_event(RunPhase::Completed));

        let events = captured.lock().expect("lock");
        assert!(
            events.len() <= 10,
            "500 rapid deltas should coalesce dramatically, got {} events",
            events.len()
        );
        assert!(
            matches!(events.last(), Some(RunEvent::Phase(p)) if p.phase == RunPhase::Completed)
        );

        let combined: String = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::Delta(p) => Some(p.delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(combined, expected, "coalescing must be 100% byte-identical");
    }

    #[tokio::test]
    async fn mid_stream_pause_flushes_via_16ms_timer_and_preserves_stream_switches() {
        let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let cap_clone = Arc::clone(&captured);
        let inner: Arc<dyn EventSink> = Arc::new(move |ev| {
            cap_clone.lock().expect("lock").push(ev);
        });
        let sink = CoalescingEventSink::new(inner);

        sink.emit(reasoning_event("think-1 "));
        sink.emit(reasoning_event("think-2 "));
        // Switching to Delta immediately flushes buffered Reasoning first.
        sink.emit(delta_event("ans-1 "));
        sink.emit(delta_event("ans-2"));

        tokio::time::sleep(Duration::from_millis(45)).await;

        let events = captured.lock().expect("lock");
        let reasoning_text: String = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::Reasoning(p) => Some(p.delta.as_str()),
                _ => None,
            })
            .collect();
        let delta_text: String = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::Delta(p) => Some(p.delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(reasoning_text, "think-1 think-2 ");
        assert_eq!(delta_text, "ans-1 ans-2");
    }

    #[tokio::test]
    async fn terminal_stream_chunks_coalesce_per_stream_and_flush_on_stream_switch() {
        let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let cap_clone = Arc::clone(&captured);
        let inner: Arc<dyn EventSink> = Arc::new(move |ev| {
            cap_clone.lock().expect("lock").push(ev);
        });
        let sink = CoalescingEventSink::new(inner);

        for chunk in ["out-1\n", "out-2\n", "out-3\n"] {
            sink.emit(RunEvent::TerminalStreamChunk(TerminalStreamChunkPayload {
                exec_id: "exec-1".to_string(),
                conversation_id: Some("conv-1".to_string()),
                stream: "stdout".to_string(),
                chunk: chunk.to_string(),
            }));
        }
        sink.emit(RunEvent::TerminalStreamChunk(TerminalStreamChunkPayload {
            exec_id: "exec-1".to_string(),
            conversation_id: Some("conv-1".to_string()),
            stream: "stderr".to_string(),
            chunk: "err-1\n".to_string(),
        }));
        sink.flush();

        let events = captured.lock().expect("lock");
        let stdout: String = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::TerminalStreamChunk(p) if p.stream == "stdout" => Some(p.chunk.as_str()),
                _ => None,
            })
            .collect();
        let stderr: String = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::TerminalStreamChunk(p) if p.stream == "stderr" => Some(p.chunk.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(stdout, "out-1\nout-2\nout-3\n");
        assert_eq!(stderr, "err-1\n");
    }
}
