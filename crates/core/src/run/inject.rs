//! Unified run message injection (`crates/core/src/run/inject.rs`, Layer 2 — R11 / R6).
//!
//! Single canonical entry point `inject` shared by background command wake-ups (R11)
//! and mid-run queued user messages (Card 6 R6):
//! - When the target run (or conversation's active root run) is in progress, the message
//!   is queued and inserted into the active run loop before the next model turn (between
//!   tool batches, or before finalizing an active turn).
//! - When the conversation is idle, a new run is spawned automatically with the injected
//!   message.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, EventSink, QueuedMessageStatus, SendMessageRequest};

use crate::run::events::TerminalTrackingSink;
use crate::run::runner::RunEngine;

/// Message injected into an active run or used to wake an idle conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectedMessage {
    /// Logical origin label (e.g. `"system:background_cmd"` or `"user"`).
    pub source: String,
    /// Full message text delivered to the model.
    pub content: String,
    pub(crate) queued_message_id: Option<String>,
}

impl InjectedMessage {
    pub fn system(source: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            content: content.into(),
            queued_message_id: None,
        }
    }

    pub fn format_for_turn(&self) -> String {
        if self.source.starts_with("system:") {
            format!("[System Event ({})]\n{}", self.source, self.content)
        } else {
            self.content.clone()
        }
    }
}

/// Outcome returned by the unified `inject` entrypoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectOutcome {
    /// Conversation had an active run; message was queued for delivery before the next model turn.
    QueuedIntoActiveRun { run_id: String },
    /// Conversation was idle; a new run was started with the injected message.
    StartedNewRun {
        run_id: String,
        assistant_message_id: String,
    },
}

struct ActiveRootRun {
    run_id: String,
    conversation_id: String,
    sink: Arc<TerminalTrackingSink>,
    pending: VecDeque<InjectedMessage>,
}

/// Root runs in registration order, including concurrently streaming branches of one conversation.
#[derive(Default)]
pub struct InjectRegistry {
    runs: Mutex<Vec<ActiveRootRun>>,
}

pub(crate) struct ActiveConversationRunGuard {
    registry: Arc<InjectRegistry>,
    run_id: String,
}

impl Drop for ActiveConversationRunGuard {
    fn drop(&mut self) {
        self.registry.lock().retain(|run| run.run_id != self.run_id);
    }
}

impl InjectRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<ActiveRootRun>> {
        match self.runs.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn live_sinks(&self, conversation_id: &str) -> Vec<Arc<TerminalTrackingSink>> {
        self.lock()
            .iter()
            .filter(|run| run.conversation_id == conversation_id)
            .map(|run| Arc::clone(&run.sink))
            .collect()
    }

    pub(crate) fn register_active_run(
        self: &Arc<Self>,
        conversation_id: &str,
        run_id: &str,
        sink: Arc<TerminalTrackingSink>,
    ) -> ActiveConversationRunGuard {
        self.lock().push(ActiveRootRun {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            sink,
            pending: VecDeque::new(),
        });
        ActiveConversationRunGuard {
            registry: Arc::clone(self),
            run_id: run_id.to_string(),
        }
    }

    /// Every root run of `conversation_id` in progress, oldest first.
    pub(crate) fn active_runs_for_conversation(&self, conversation_id: &str) -> Vec<String> {
        self.lock()
            .iter()
            .filter(|run| run.conversation_id == conversation_id)
            .map(|run| run.run_id.clone())
            .collect()
    }

    pub fn active_run_for_conversation(&self, conversation_id: &str) -> Option<String> {
        self.lock()
            .iter()
            .rev()
            .find(|run| run.conversation_id == conversation_id)
            .map(|run| run.run_id.clone())
    }

    pub(crate) fn drain_for_run(&self, run_id: &str) -> Vec<InjectedMessage> {
        match self.lock().iter_mut().find(|run| run.run_id == run_id) {
            Some(run) => run.pending.drain(..).collect(),
            None => Vec::new(),
        }
    }
}

/// Unified `inject` entrypoint (M18 R11 / R6):
/// - If `run_id` (or the conversation's active root run) is active, queues `message` into
///   the active run loop so it is delivered before the next model turn (between tool batches).
/// - If the conversation is idle, triggers a new run with `message`.
pub fn inject(
    engine: &RunEngine,
    conversation_id: &str,
    run_id: Option<&str>,
    mut message: InjectedMessage,
    sink: Arc<dyn EventSink>,
) -> AppResult<InjectOutcome> {
    let clean_conv = conversation_id.trim();
    if clean_conv.is_empty() {
        return Err(AppError::InvalidInput(
            "inject requires a non-empty conversation_id".to_string(),
        ));
    }
    if let Some(id) = message.queued_message_id.as_deref() {
        let queue = engine.store.list_message_queue(clean_conv)?;
        if !queue
            .items
            .iter()
            .any(|item| item.id == id && item.status == QueuedMessageStatus::Pending)
        {
            return Err(AppError::NotFound(
                "The queued message is no longer pending in this conversation.".into(),
            ));
        }
    } else if message.content.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "inject requires non-empty message content".to_string(),
        ));
    }

    let explicit = run_id.map(str::trim).filter(|id| !id.is_empty());
    {
        let mut runs = engine.injections.lock();
        if let Some(id) = message.queued_message_id.as_deref() {
            if runs.iter().any(|run| {
                run.pending
                    .iter()
                    .any(|pending| pending.queued_message_id.as_deref() == Some(id))
            }) {
                return Err(AppError::InvalidInput(
                    "This queued message is already scheduled for delivery.".into(),
                ));
            }
        }
        let target = runs.iter_mut().rev().find(|run| {
            run.conversation_id == clean_conv && explicit.is_none_or(|id| id == run.run_id)
        });
        if let Some(run) = target {
            if message.source == "user" && message.queued_message_id.is_none() {
                let saved = engine
                    .store
                    .enqueue_message(clean_conv, &message.content, &[])?;
                message.queued_message_id = Some(saved.id);
            }
            let run_id = run.run_id.clone();
            tracing::info!(
                module = "RUN", code = "RUN-073", conversation_id = %clean_conv,
                run_id = %run_id, source = %message.source, "Queued injected message into active run"
            );
            run.pending.push_back(message);
            return Ok(InjectOutcome::QueuedIntoActiveRun { run_id });
        }
    }
    if explicit.is_some() || message.queued_message_id.is_some() {
        return Err(AppError::InvalidInput(
            "The selected reply is no longer running in this conversation.".into(),
        ));
    }

    let conv = engine.store.get_conversation(clean_conv)?;
    let formatted_content = message.format_for_turn();
    let req = SendMessageRequest {
        conversation_id: clean_conv.to_string(),
        parent_id: None,
        content: formatted_content,
        model: Some(conv.active_model),
        skill_id: conv.skill_id,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: Some(conv.reasoning_effort),
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (started, start_gate) = engine.spawn_send_message_gated(req, sink)?;
    start_gate.release();
    tracing::info!(
        module = "RUN",
        code = "RUN-074",
        conversation_id = %clean_conv,
        run_id = %started.run_id,
        source = %message.source,
        "Started new run via unified inject on idle conversation"
    );
    Ok(InjectOutcome::StartedNewRun {
        run_id: started.run_id,
        assistant_message_id: started.assistant_message_id,
    })
}
