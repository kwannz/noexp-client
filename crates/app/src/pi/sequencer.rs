//! 职责：维护单次 `pi` 运行的严格单调连续事件序号（`seq = 1..=N`）、唯一终态 `RunPhase` 不变量与 `run_trace` 审计落盘。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `store::SqliteStore` 与 `kernel` 事件契约，不接触子进程或网络套接字。
//! 核心不变量/约束：终态事件（`Phase(Completed)`+`Done`、`Error(terminal)`+`Phase(Failed)` 或 `Phase(Cancelled)`）至多发出一次，且终态关闭后绝对零后续事件。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::Utc;
use kernel::pi::PiProxyEvent;
use kernel::{
    ErrorClass, EventSink, GatewayReportedUsage, RunAttemptResetPayload, RunDeltaPayload,
    RunDonePayload, RunErrorPayload, RunEvent, RunPhase, RunPhasePayload, RunTraceEvent,
    StreamingMessageSnapshot, TokenBudget, TokenUsage,
};
use store::SqliteStore;

use super::side_chat::PiUsageTracker;

struct SequencerState {
    next_seq: u64,
    phase: RunPhase,
    turn: u32,
    attempt: u32,
    step: u32,
    closed: bool,
    streamed_text: String,
    streamed_reasoning: String,
    last_checkpoint_at: Option<Instant>,
    reasoning_started_at: Option<Instant>,
    reasoning_duration_ms: Option<u64>,
    context_window: Option<u64>,
    compaction_threshold: Option<u64>,
    reported_usage: Vec<GatewayReportedUsage>,
    terminal_proxy_error: Option<(String, String, bool)>,
}

/// Thread-safe per-run event sequencer guaranteeing Contract A (`1..=N` contiguous `seq`, single terminal `RunPhase`, zero post-terminal events).
#[derive(Clone)]
pub struct PiRunSequencer {
    run_id: String,
    parent_run_id: Option<String>,
    conversation_id: String,
    message_id: String,
    role: Option<String>,
    store: Arc<SqliteStore>,
    usage_tracker: Option<Arc<PiUsageTracker>>,
    sink: Arc<dyn EventSink>,
    started_at: Instant,
    state: Arc<Mutex<SequencerState>>,
}

impl PiRunSequencer {
    #[allow(clippy::too_many_arguments)]
    pub fn with_usage_tracker(
        run_id: String,
        parent_run_id: Option<String>,
        conversation_id: String,
        message_id: String,
        role: Option<String>,
        store: Arc<SqliteStore>,
        usage_tracker: Option<Arc<PiUsageTracker>>,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            run_id,
            parent_run_id,
            conversation_id,
            message_id,
            role,
            store,
            usage_tracker,
            sink,
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(SequencerState {
                next_seq: 1,
                phase: RunPhase::Idle,
                turn: 1,
                attempt: 1,
                step: 0,
                closed: false,
                streamed_text: String::new(),
                streamed_reasoning: String::new(),
                last_checkpoint_at: None,
                reasoning_started_at: None,
                reasoning_duration_ms: None,
                context_window: None,
                compaction_threshold: None,
                reported_usage: Vec::new(),
                terminal_proxy_error: None,
            })),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, SequencerState> {
        match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn message_id(&self) -> &str {
        &self.message_id
    }

    pub fn current_turn(&self) -> u32 {
        self.lock_state().turn
    }

    pub fn advance_turn(&self) -> u32 {
        let mut st = self.lock_state();
        st.turn = st.turn.saturating_add(1);
        st.attempt = 1;
        st.turn
    }

    pub fn advance_step(&self) -> u32 {
        let mut st = self.lock_state();
        st.step = st.step.saturating_add(1);
        st.step
    }

    pub fn streamed_snapshot(&self) -> (String, String) {
        let st = self.lock_state();
        (st.streamed_text.clone(), st.streamed_reasoning.clone())
    }

    pub fn set_budget_context(
        &self,
        context_window: Option<u64>,
        compaction_threshold: Option<u64>,
    ) {
        let mut st = self.lock_state();
        st.context_window = context_window;
        st.compaction_threshold = compaction_threshold;
    }

    pub fn live_snapshot(&self) -> Option<StreamingMessageSnapshot> {
        let st = self.lock_state();
        if st.closed {
            return None;
        }
        let dur = st.reasoning_duration_ms.or_else(|| {
            st.reasoning_started_at
                .map(|s| s.elapsed().as_millis().max(1) as u64)
        });
        Some(StreamingMessageSnapshot {
            message_id: self.message_id.clone(),
            content: st.streamed_text.clone(),
            reasoning: (!st.streamed_reasoning.is_empty()).then(|| st.streamed_reasoning.clone()),
            reasoning_duration_ms: dur,
            token_usage: None,
        })
    }

    pub fn reasoning_duration_ms(&self) -> Option<u64> {
        let st = self.lock_state();
        st.reasoning_duration_ms.or_else(|| {
            st.reasoning_started_at
                .map(|s| s.elapsed().as_millis().max(1) as u64)
        })
    }

    pub fn aggregated_reported_usage(&self) -> GatewayReportedUsage {
        let st = self.lock_state();
        let mut prompt: Option<u64> = None;
        let mut completion: Option<u64> = None;
        let mut total: Option<u64> = None;
        let mut cached: Option<u64> = None;
        let mut reasoning: Option<u64> = None;
        for u in &st.reported_usage {
            if let Some(v) = u.prompt_tokens {
                prompt = Some(prompt.unwrap_or(0).saturating_add(u64::from(v)));
            }
            if let Some(v) = u.completion_tokens {
                completion = Some(completion.unwrap_or(0).saturating_add(u64::from(v)));
            }
            if let Some(v) = u.total_tokens {
                total = Some(total.unwrap_or(0).saturating_add(u64::from(v)));
            }
            if let Some(v) = u.cached_tokens {
                cached = Some(cached.unwrap_or(0).saturating_add(u64::from(v)));
            }
            if let Some(v) = u.reasoning_tokens {
                reasoning = Some(reasoning.unwrap_or(0).saturating_add(u64::from(v)));
            }
        }
        GatewayReportedUsage {
            prompt_tokens: prompt.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            completion_tokens: completion.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            total_tokens: total.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            cached_tokens: cached.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            reasoning_tokens: reasoning.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
        }
    }

    pub fn terminal_proxy_error(&self) -> Option<(String, String, bool)> {
        self.lock_state().terminal_proxy_error.clone()
    }

    pub fn clear_terminal_proxy_error(&self) {
        self.lock_state().terminal_proxy_error = None;
    }

    pub fn aggregated_token_usage(&self) -> Option<TokenUsage> {
        let st = self.lock_state();
        if st.reported_usage.is_empty() {
            return None;
        }
        let mut input_sum: u64 = 0;
        let mut output_sum: u64 = 0;
        let mut total_sum: u64 = 0;
        let mut cached_sum: u64 = 0;
        let mut reasoning_sum: u64 = 0;
        let mut any = false;
        for u in &st.reported_usage {
            if let Some(i) = u.prompt_tokens {
                input_sum = input_sum.saturating_add(u64::from(i));
                any = true;
            }
            if let Some(o) = u.completion_tokens {
                output_sum = output_sum.saturating_add(u64::from(o));
                any = true;
            }
            if let Some(t) = u.total_tokens {
                total_sum = total_sum.saturating_add(u64::from(t));
                any = true;
            }
            if let Some(c) = u.cached_tokens {
                cached_sum = cached_sum.saturating_add(u64::from(c));
            }
            if let Some(r) = u.reasoning_tokens {
                reasoning_sum = reasoning_sum.saturating_add(u64::from(r));
            }
        }
        if !any {
            return None;
        }
        let eff_total = if total_sum > 0 {
            total_sum
        } else {
            input_sum.saturating_add(output_sum)
        };
        Some(TokenUsage {
            prompt_tokens: Some(u32::try_from(input_sum).unwrap_or(u32::MAX)),
            completion_tokens: Some(u32::try_from(output_sum).unwrap_or(u32::MAX)),
            total_tokens: Some(u32::try_from(eff_total).unwrap_or(u32::MAX)),
            cost_usd: None,
            cached_tokens: (cached_sum > 0).then(|| u32::try_from(cached_sum).unwrap_or(u32::MAX)),
            reasoning_tokens: (reasoning_sum > 0)
                .then(|| u32::try_from(reasoning_sum).unwrap_or(u32::MAX)),
        })
    }

    /// Emits an unsequenced auxiliary `RunEvent` (such as `AskRequired`, `BrowserSpaceUpdated`, `MemoryRemembered`) iff still open.
    pub fn emit_unsequenced(&self, event: RunEvent) {
        if self.lock_state().closed {
            return;
        }
        self.sink.emit(event);
    }

    pub fn emit_phase(&self, phase: RunPhase, detail: Option<String>) {
        if phase.is_terminal() {
            return;
        }
        let payload = {
            let mut st = self.lock_state();
            if st.closed || st.phase == phase {
                return;
            }
            st.phase = phase;
            let seq = st.next_seq;
            st.next_seq += 1;
            RunPhasePayload {
                run_id: self.run_id.clone(),
                conversation_id: self.conversation_id.clone(),
                message_id: self.message_id.clone(),
                phase,
                detail,
                seq: Some(seq),
                terminal: false,
            }
        };
        self.sink.emit(RunEvent::Phase(payload));
    }

    pub fn emit_non_terminal_error(&self, code: &str, message: String) {
        let payload = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            let seq = st.next_seq;
            st.next_seq += 1;
            RunErrorPayload {
                run_id: self.run_id.clone(),
                conversation_id: self.conversation_id.clone(),
                message_id: self.message_id.clone(),
                message,
                retry_attempt: None,
                terminal: false,
                error_code: Some(code.to_string()),
                source_file: Some(file!().replace('\\', "/")),
                source_line: Some(line!()),
                module_path: Some(module_path!().to_string()),
                error_class: Some(ErrorClass::UserFixable),
                seq: Some(seq),
            }
        };
        self.sink.emit(RunEvent::Error(payload));
    }

    pub fn emit_delta(&self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let (payload, flush_snapshot) = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            if let Some(started) = st.reasoning_started_at {
                if st.reasoning_duration_ms.is_none() {
                    st.reasoning_duration_ms = Some(started.elapsed().as_millis().max(1) as u64);
                }
            }
            st.streamed_text.push_str(delta);
            let flush = if st.streamed_text.len() <= 2048
                || st
                    .last_checkpoint_at
                    .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(40))
            {
                st.last_checkpoint_at = Some(Instant::now());
                Some((
                    st.streamed_text.clone(),
                    (!st.streamed_reasoning.is_empty()).then(|| st.streamed_reasoning.clone()),
                ))
            } else {
                None
            };
            let seq = st.next_seq;
            st.next_seq += 1;
            (
                RunDeltaPayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    delta: delta.to_string(),
                    seq: Some(seq),
                },
                flush,
            )
        };
        if let Some((ref txt, ref rsn)) = flush_snapshot {
            let _ck = self.store.update_message_content_and_usage(
                &self.message_id,
                txt,
                rsn.as_deref(),
                None,
            );
        }
        self.sink.emit(RunEvent::Delta(payload));
    }

    pub fn emit_reasoning(&self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let payload = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            if st.reasoning_started_at.is_none() {
                st.reasoning_started_at = Some(Instant::now());
            }
            st.reasoning_duration_ms = None;
            st.streamed_reasoning.push_str(delta);
            let seq = st.next_seq;
            st.next_seq += 1;
            RunDeltaPayload {
                run_id: self.run_id.clone(),
                conversation_id: self.conversation_id.clone(),
                message_id: self.message_id.clone(),
                delta: delta.to_string(),
                seq: Some(seq),
            }
        };
        self.sink.emit(RunEvent::Reasoning(payload));
    }

    /// Processes a sideband `PiProxyEvent` from `net::PiGatewayProxy` in strict order before downstream `pi` stdout deltas.
    pub fn handle_proxy_event(&self, event: PiProxyEvent) {
        match event {
            PiProxyEvent::TransientError { code, retry_after } => {
                let msg = match retry_after {
                    Some(wait) => {
                        format!(
                            "Transient gateway error ({code}), retrying after {}ms",
                            wait.as_millis()
                        )
                    }
                    None => format!("Transient gateway error ({code}), retrying"),
                };
                let payload = {
                    let mut st = self.lock_state();
                    if st.closed {
                        return;
                    }
                    let seq = st.next_seq;
                    st.next_seq += 1;
                    let attempt = st.attempt;
                    RunErrorPayload {
                        run_id: self.run_id.clone(),
                        conversation_id: self.conversation_id.clone(),
                        message_id: self.message_id.clone(),
                        message: msg.clone(),
                        retry_attempt: Some(attempt),
                        terminal: false,
                        error_code: Some(code.clone()),
                        source_file: Some(file!().replace('\\', "/")),
                        source_line: Some(line!()),
                        module_path: Some(module_path!().to_string()),
                        seq: Some(seq),
                        error_class: Some(ErrorClass::Transient),
                    }
                };
                self.record_trace("attempt_retry", Some(&code), &msg);
                self.sink.emit(RunEvent::Error(payload));
            }
            PiProxyEvent::AttemptReset {
                attempt,
                reason_code,
            } => {
                let payload = {
                    let mut st = self.lock_state();
                    if st.closed {
                        return;
                    }
                    st.attempt = attempt;
                    st.streamed_text.clear();
                    st.streamed_reasoning.clear();
                    st.last_checkpoint_at = None;
                    let seq = st.next_seq;
                    st.next_seq += 1;
                    RunAttemptResetPayload {
                        run_id: self.run_id.clone(),
                        conversation_id: self.conversation_id.clone(),
                        message_id: self.message_id.clone(),
                        turn: st.turn,
                        attempt,
                        seq: Some(seq),
                    }
                };
                let _rst =
                    self.store
                        .update_message_content_and_usage(&self.message_id, "", None, None);
                self.record_trace(
                    "attempt_reset",
                    Some(&reason_code),
                    &format!("Resetting stream before retry attempt {attempt} ({reason_code})"),
                );
                self.sink.emit(RunEvent::AttemptReset(payload));
            }
            PiProxyEvent::TerminalError {
                code,
                detail,
                upstream_accepted,
            } => {
                let mut st = self.lock_state();
                if st.closed {
                    return;
                }
                st.terminal_proxy_error = Some((code, detail, upstream_accepted));
            }
            PiProxyEvent::Usage(usage) => {
                let is_root = self.parent_run_id.is_none() && self.role.is_none();
                let usage_ev = {
                    let mut st = self.lock_state();
                    if st.closed {
                        return;
                    }
                    st.terminal_proxy_error = None;
                    st.reported_usage.push(usage.clone());
                    self.usage_tracker.as_ref().map(|tracker| {
                        let seq = st.next_seq;
                        st.next_seq += 1;
                        RunEvent::UsageUpdate(tracker.record_turn_usage(
                            &self.run_id,
                            &self.conversation_id,
                            &self.message_id,
                            st.turn,
                            &usage,
                            is_root,
                            st.context_window,
                            st.compaction_threshold,
                            Some(seq),
                        ))
                    })
                };
                if is_root {
                    if let Ok(epoch) = self.store.context_epoch(&self.conversation_id) {
                        if let Err(err) = self.store.record_request_usage(
                            &self.conversation_id,
                            &self.run_id,
                            &self.message_id,
                            epoch,
                            &usage,
                            kernel::PromptCacheKey::Sent,
                        ) {
                            tracing::debug!(error = %err, "Failed to record per-request usage");
                        }
                    }
                }
                if let Some(ev) = usage_ev {
                    self.sink.emit(ev);
                }
            }
        }
    }

    pub fn finish_completed(
        &self,
        usage: Option<TokenUsage>,
        budget: TokenBudget,
        reasoning_duration_ms: Option<u64>,
    ) {
        let (phase_ev, done_ev) = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            st.closed = true;
            st.phase = RunPhase::Completed;
            let seq_phase = st.next_seq;
            st.next_seq += 1;
            let seq_done = st.next_seq;
            st.next_seq += 1;
            (
                RunEvent::Phase(RunPhasePayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    phase: RunPhase::Completed,
                    detail: None,
                    seq: Some(seq_phase),
                    terminal: true,
                }),
                RunEvent::Done(RunDonePayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    usage: usage.clone(),
                    budget,
                    reasoning_duration_ms,
                    grounding_warnings: Vec::new(),
                    seq: Some(seq_done),
                    terminal: true,
                }),
            )
        };
        let dur_ms = u32::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u32::MAX);
        let tok_u32 = usage.as_ref().and_then(|u| u.total_tokens).unwrap_or(0);
        let _metric = self.store.record_telemetry_metric(
            "stream_turn_ok",
            None,
            None,
            None,
            None,
            dur_ms,
            tok_u32,
        );
        self.record_trace("run_completed", None, "Run completed");
        self.sink.emit(phase_ev);
        self.sink.emit(done_ev);
    }

    pub fn finish_cancelled(&self, detail: Option<String>) {
        let phase_ev = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            st.closed = true;
            st.phase = RunPhase::Cancelled;
            let seq = st.next_seq;
            st.next_seq += 1;
            RunEvent::Phase(RunPhasePayload {
                run_id: self.run_id.clone(),
                conversation_id: self.conversation_id.clone(),
                message_id: self.message_id.clone(),
                phase: RunPhase::Cancelled,
                detail: detail.clone(),
                seq: Some(seq),
                terminal: true,
            })
        };
        self.record_trace(
            "run_cancelled",
            None,
            detail.as_deref().unwrap_or("Run cancelled"),
        );
        self.sink.emit(phase_ev);
    }

    pub fn finish_failed(
        &self,
        code: &str,
        class: ErrorClass,
        message: String,
        src_file: Option<String>,
        src_line: Option<u32>,
    ) {
        let normalized_file = src_file
            .unwrap_or_else(|| file!().to_string())
            .replace('\\', "/");
        let normalized_line = src_line.unwrap_or_else(|| line!());
        let (err_ev, phase_ev) = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            st.closed = true;
            st.phase = RunPhase::Failed;
            let seq_err = st.next_seq;
            st.next_seq += 1;
            let seq_phase = st.next_seq;
            st.next_seq += 1;
            (
                RunEvent::Error(RunErrorPayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    message: message.clone(),
                    retry_attempt: None,
                    terminal: true,
                    error_code: Some(code.to_string()),
                    source_file: Some(normalized_file.clone()),
                    source_line: Some(normalized_line),
                    module_path: Some(module_path!().to_string()),
                    seq: Some(seq_err),
                    error_class: Some(class),
                }),
                RunEvent::Phase(RunPhasePayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    phase: RunPhase::Failed,
                    detail: Some(message.clone()),
                    seq: Some(seq_phase),
                    terminal: true,
                }),
            )
        };
        let dur_ms = u32::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u32::MAX);
        let _metric = self.store.record_telemetry_metric(
            "attempt_failed",
            Some(code),
            Some(&normalized_file),
            Some(normalized_line),
            Some(module_path!()),
            dur_ms,
            0,
        );
        self.record_trace("run_failed", Some(code), &message);
        self.sink.emit(err_ev);
        self.sink.emit(phase_ev);
    }

    pub fn record_trace(&self, event: &str, error_code: Option<&str>, summary: &str) {
        let (phase_str, turn, attempt, step, seq) = {
            let st = self.lock_state();
            let p = match st.phase {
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
            };
            (p, st.turn, st.attempt, st.step, st.next_seq)
        };
        let trace = RunTraceEvent {
            run_id: self.run_id.clone(),
            parent_run_id: self.parent_run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            seq,
            ts: Utc::now().to_rfc3339(),
            phase: phase_str.to_string(),
            turn,
            attempt,
            step,
            role: self.role.clone(),
            event: event.to_string(),
            error_code: error_code.map(str::to_string),
            summary: summary.chars().take(500).collect(),
        };
        if let Err(err) = self.store.append_run_trace(&trace) {
            tracing::warn!(
                code = "TRC-002",
                run_id = %self.run_id,
                error = %err,
                "Failed to persist run_trace event"
            );
        }
    }
}
