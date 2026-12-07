//! 职责：维护单次 `pi` 运行的严格单调连续事件序号（`seq = 1..=N`）、唯一终态 `RunPhase` 不变量与 `run_trace` 审计落盘。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `store::SqliteStore` 与 `kernel` 事件契约，不接触子进程或网络套接字。
//! 核心不变量/约束：终态事件至多发出一次，且终态关闭后绝对零后续事件；根回合每条网关 `Usage` 同步写入按请求计费台账。

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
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

use super::runtime::lock_std;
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
    reasoning_started_at: Option<Instant>,
    reasoning_duration_ms: Option<u64>,
    context_window: Option<u64>,
    compaction_threshold: Option<u64>,
    reported_usage: Vec<GatewayReportedUsage>,
    terminal_proxy_error: Option<(String, String, bool)>,
    journal_path: Option<PathBuf>,
    journal_file: Option<File>,
}

fn cleanup_journal(st: &mut SequencerState) {
    st.journal_file = None;
    if let Some(ref path) = st.journal_path {
        let _removed = std::fs::remove_file(path);
        if let Some(parent) = path.parent() {
            let _removed_dir = std::fs::remove_dir(parent);
        }
    }
}

impl Drop for SequencerState {
    fn drop(&mut self) {
        if self.closed {
            cleanup_journal(self);
        }
    }
}

fn add_opt(acc: &mut Option<u64>, val: Option<u32>) {
    if let Some(v) = val {
        *acc = Some(acc.unwrap_or(0).saturating_add(u64::from(v)));
    }
}

fn clamp_u32(val: u64) -> u32 {
    u32::try_from(val).unwrap_or(u32::MAX)
}

fn sum_reported_usage(items: &[GatewayReportedUsage]) -> GatewayReportedUsage {
    let (mut p, mut c, mut t, mut ca, mut r) = (None, None, None, None, None);
    for u in items {
        add_opt(&mut p, u.prompt_tokens);
        add_opt(&mut c, u.completion_tokens);
        add_opt(&mut t, u.total_tokens);
        add_opt(&mut ca, u.cached_tokens);
        add_opt(&mut r, u.reasoning_tokens);
    }
    GatewayReportedUsage {
        prompt_tokens: p.map(clamp_u32),
        completion_tokens: c.map(clamp_u32),
        total_tokens: t.map(clamp_u32),
        cached_tokens: ca.map(clamp_u32),
        reasoning_tokens: r.map(clamp_u32),
    }
}

fn phase_slug(phase: RunPhase) -> &'static str {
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
                reasoning_started_at: None,
                reasoning_duration_ms: None,
                context_window: None,
                compaction_threshold: None,
                reported_usage: Vec::new(),
                terminal_proxy_error: None,
                journal_path: None,
                journal_file: None,
            })),
        }
    }

    pub fn with_crash_journal_dir(self, dir: PathBuf) -> Self {
        if !self.message_id.is_empty() {
            self.lock_state().journal_path = Some(dir.join(format!("{}.stream", self.message_id)));
        }
        self
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, SequencerState> {
        lock_std(&self.state)
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn conversation_id(&self) -> &str {
        &self.conversation_id
    }

    pub fn message_id(&self) -> &str {
        &self.message_id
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
        sum_reported_usage(&self.lock_state().reported_usage)
    }

    pub fn terminal_proxy_error(&self) -> Option<(String, String, bool)> {
        self.lock_state().terminal_proxy_error.clone()
    }

    pub fn clear_terminal_proxy_error(&self) {
        self.lock_state().terminal_proxy_error = None;
    }

    pub fn aggregated_token_usage(&self) -> Option<TokenUsage> {
        let sum = self.aggregated_reported_usage();
        if sum.prompt_tokens.is_none()
            && sum.completion_tokens.is_none()
            && sum.total_tokens.is_none()
        {
            return None;
        }
        let inp = sum.prompt_tokens.unwrap_or(0);
        let out = sum.completion_tokens.unwrap_or(0);
        let eff_total = sum
            .total_tokens
            .filter(|&t| t > 0)
            .unwrap_or_else(|| inp.saturating_add(out));
        Some(TokenUsage {
            prompt_tokens: Some(inp),
            completion_tokens: Some(out),
            total_tokens: Some(eff_total),
            cost_usd: None,
            cached_tokens: sum.cached_tokens.filter(|&c| c > 0),
            reasoning_tokens: sum.reasoning_tokens.filter(|&r| r > 0),
        })
    }

    pub fn emit_unsequenced(&self, event: RunEvent) {
        if !self.lock_state().closed {
            self.sink.emit(event);
        }
    }

    fn mk_phase_payload(
        &self,
        phase: RunPhase,
        detail: Option<String>,
        seq: u64,
        terminal: bool,
    ) -> RunPhasePayload {
        RunPhasePayload {
            run_id: self.run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            message_id: self.message_id.clone(),
            phase,
            detail,
            seq: Some(seq),
            terminal,
        }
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
            self.mk_phase_payload(phase, detail, seq, false)
        };
        self.sink.emit(RunEvent::Phase(payload));
    }

    #[allow(clippy::too_many_arguments)]
    fn mk_error_payload(
        &self,
        message: String,
        code: &str,
        class: ErrorClass,
        retry_attempt: Option<u32>,
        terminal: bool,
        src_file: Option<String>,
        src_line: Option<u32>,
        seq: u64,
    ) -> RunErrorPayload {
        RunErrorPayload {
            run_id: self.run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            message_id: self.message_id.clone(),
            message,
            retry_attempt,
            terminal,
            error_code: Some(code.to_string()),
            source_file: Some(src_file.unwrap_or_else(|| file!().replace('\\', "/"))),
            source_line: Some(src_line.unwrap_or_else(|| line!())),
            module_path: Some(module_path!().to_string()),
            seq: Some(seq),
            error_class: Some(class),
        }
    }

    pub fn emit_non_terminal_error(&self, code: &str, message: String) {
        let payload = {
            let mut st = self.lock_state();
            if st.closed {
                return;
            }
            let seq = st.next_seq;
            st.next_seq += 1;
            self.mk_error_payload(
                message,
                code,
                ErrorClass::UserFixable,
                None,
                false,
                None,
                None,
                seq,
            )
        };
        self.sink.emit(RunEvent::Error(payload));
    }

    pub fn emit_delta(&self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let payload = {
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
            if st.journal_file.is_none() {
                if let Some(ref path) = st.journal_path {
                    if let Some(parent) = path.parent() {
                        let _mk = std::fs::create_dir_all(parent);
                    }
                    let mut opts = OpenOptions::new();
                    opts.create(true).write(true).truncate(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        opts.mode(0o600);
                    }
                    st.journal_file = opts.open(path).ok();
                }
            }
            if let Some(ref mut file) = st.journal_file {
                let _wrote = file.write_all(delta.as_bytes());
            }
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

    pub fn handle_proxy_event(&self, event: PiProxyEvent) {
        match event {
            PiProxyEvent::Notice { code, detail } => {
                self.record_trace("gateway_notice", Some(&code), &detail);
                self.emit_non_terminal_error(&code, detail);
            }
            PiProxyEvent::TransientError { code, retry_after } => {
                let msg = match retry_after {
                    Some(wait) => format!(
                        "Transient gateway error ({code}), retrying after {}ms",
                        wait.as_millis()
                    ),
                    None => format!("Transient gateway error ({code}), retrying"),
                };
                let payload = {
                    let mut st = self.lock_state();
                    if st.closed {
                        return;
                    }
                    let seq = st.next_seq;
                    st.next_seq += 1;
                    self.mk_error_payload(
                        msg.clone(),
                        &code,
                        ErrorClass::Transient,
                        Some(st.attempt),
                        false,
                        None,
                        None,
                        seq,
                    )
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
                    if let Some(ref mut file) = st.journal_file {
                        let _trunc = file.set_len(0);
                        let _rewound = file.seek(SeekFrom::Start(0));
                    } else if let Some(ref path) = st.journal_path {
                        let _rm = std::fs::remove_file(path);
                    }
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
                if !st.closed {
                    st.terminal_proxy_error = Some((code, detail, upstream_accepted));
                }
            }
            PiProxyEvent::Usage(usage) => {
                let is_root = self.parent_run_id.is_none() && self.role.is_none();
                let usage_ev = {
                    let mut st = self.lock_state();
                    if st.closed {
                        return;
                    }
                    st.terminal_proxy_error = None;
                    st.reported_usage.push(usage);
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
            cleanup_journal(&mut st);
            let seq_phase = st.next_seq;
            st.next_seq += 2;
            (
                RunEvent::Phase(self.mk_phase_payload(RunPhase::Completed, None, seq_phase, true)),
                RunEvent::Done(RunDonePayload {
                    run_id: self.run_id.clone(),
                    conversation_id: self.conversation_id.clone(),
                    message_id: self.message_id.clone(),
                    usage: usage.clone(),
                    budget,
                    reasoning_duration_ms,
                    grounding_warnings: Vec::new(),
                    seq: Some(seq_phase + 1),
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
            cleanup_journal(&mut st);
            let seq = st.next_seq;
            st.next_seq += 1;
            RunEvent::Phase(self.mk_phase_payload(RunPhase::Cancelled, detail.clone(), seq, true))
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
            cleanup_journal(&mut st);
            let seq_err = st.next_seq;
            st.next_seq += 2;
            (
                RunEvent::Error(self.mk_error_payload(
                    message.clone(),
                    code,
                    class,
                    None,
                    true,
                    Some(normalized_file.clone()),
                    Some(normalized_line),
                    seq_err,
                )),
                RunEvent::Phase(self.mk_phase_payload(
                    RunPhase::Failed,
                    Some(message.clone()),
                    seq_err + 1,
                    true,
                )),
            )
        };
        let dur_ms = u32::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u32::MAX);
        tracing::warn!(code, run_id = %self.run_id, conversation_id = %self.conversation_id,
            transport = "pi", elapsed_ms = dur_ms,
            reason = %kernel::redact(&message), "Run failed");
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
            (
                phase_slug(st.phase),
                st.turn,
                st.attempt,
                st.step,
                st.next_seq,
            )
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
            tracing::warn!(code = "TRC-002", run_id = %self.run_id, error = %err, "Failed to persist run_trace event");
        }
    }
}
