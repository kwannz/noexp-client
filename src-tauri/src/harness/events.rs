use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::harness::runner::PreparedRun;
use crate::harness::think_tags::{ParsedChunk, ReasoningTimer};
use crate::models::{
    ApprovalRequest, BrowserSpaceState, HarnessPhase, TokenBudget, TokenUsage,
};

pub const EVENT_HARNESS_PHASE: &str = "harness:phase";
pub const EVENT_HARNESS_REASONING: &str = "harness:reasoning";
pub const EVENT_HARNESS_DELTA: &str = "harness:delta";
pub const EVENT_HARNESS_DONE: &str = "harness:done";
pub const EVENT_HARNESS_ERROR: &str = "harness:error";
pub const EVENT_HITL_APPROVAL_REQUIRED: &str = "hitl:approval_required";
pub const EVENT_HITL_APPROVAL_RESOLVED: &str = "hitl:approval_resolved";
pub const EVENT_BROWSER_SPACE_UPDATED: &str = "browser:space_updated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPhasePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub phase: HarnessPhase,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessDeltaPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub delta: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessDonePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub usage: TokenUsage,
    pub balance_usd: f64,
    pub budget: TokenBudget,
    pub reasoning_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessErrorPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub message: String,
    pub retry_attempt: Option<u32>,
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitlApprovalResolvedPayload {
    pub request_id: String,
    pub approved: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HarnessEvent {
    Phase(HarnessPhasePayload),
    Reasoning(HarnessDeltaPayload),
    Delta(HarnessDeltaPayload),
    Done(HarnessDonePayload),
    Error(HarnessErrorPayload),
    ApprovalRequired(ApprovalRequest),
    ApprovalResolved(HitlApprovalResolvedPayload),
    BrowserSpaceUpdated(BrowserSpaceState),
}

impl HarnessEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Phase(_) => EVENT_HARNESS_PHASE,
            Self::Reasoning(_) => EVENT_HARNESS_REASONING,
            Self::Delta(_) => EVENT_HARNESS_DELTA,
            Self::Done(_) => EVENT_HARNESS_DONE,
            Self::Error(_) => EVENT_HARNESS_ERROR,
            Self::ApprovalRequired(_) => EVENT_HITL_APPROVAL_REQUIRED,
            Self::ApprovalResolved(_) => EVENT_HITL_APPROVAL_RESOLVED,
            Self::BrowserSpaceUpdated(_) => EVENT_BROWSER_SPACE_UPDATED,
        }
    }

    pub fn payload_json(&self) -> AppResult<Value> {
        let value = match self {
            Self::Phase(p) => serde_json::to_value(p)?,
            Self::Reasoning(p) => serde_json::to_value(p)?,
            Self::Delta(p) => serde_json::to_value(p)?,
            Self::Done(p) => serde_json::to_value(p)?,
            Self::Error(p) => serde_json::to_value(p)?,
            Self::ApprovalRequired(p) => serde_json::to_value(p)?,
            Self::ApprovalResolved(p) => serde_json::to_value(p)?,
            Self::BrowserSpaceUpdated(p) => serde_json::to_value(p)?,
        };
        Ok(value)
    }
}

/// Sink abstraction decoupling `HarnessRunner` from Tauri's `AppHandle` so unit and
/// integration tests run headless while Tauri plugs in `app.emit(...)` in a few lines.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: HarnessEvent);
}

impl<F> EventSink for F
where
    F: Fn(HarnessEvent) + Send + Sync,
{
    fn emit(&self, event: HarnessEvent) {
        (self)(event);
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

pub(crate) fn emit_parsed_chunk(
    parsed: ParsedChunk,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) {
    if !parsed.reasoning.is_empty() {
        reasoning_timer.on_reasoning_delta();
        reasoning_buf.push_str(&parsed.reasoning);
        sink.emit(HarnessEvent::Reasoning(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: parsed.reasoning,
        }));
    }
    if !parsed.content.is_empty() {
        reasoning_timer.on_content_or_tool_after_reasoning();
        content_buf.push_str(&parsed.content);
        sink.emit(HarnessEvent::Delta(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: parsed.content,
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
