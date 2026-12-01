//! R6 Run-Lifecycle Message Queue Dispatcher (`crates/core/src/run/queue_dispatcher.rs`, Layer 2).
//!
//! Coordinates backend-persisted per-conversation queued messages with root `RunEngine`
//! lifecycle transitions and Card 4's unified `inject` entrypoint:
//! - Terminal `Completed`: marks any dispatched queue item completed, then atomically
//!   dequeues the oldest `pending` item (marking `dispatched` with its new `run_id`)
//!   and starts the next run.
//! - Terminal `Failed` or `Cancelled`: pauses the queue (never auto-dispatches) and emits
//!   `RunEvent::QueueUpdated` so desktop & web/mobile show the resume/clear banner.
//! - Immediate interrupt ("立即插话"): removes any linked queued item and delegates
//!   directly to `crate::run::inject::inject`.

use std::sync::Arc;

use uuid::Uuid;

use kernel::{
    AppError, AppResult, EventSink, MessageQueueSnapshot, QueuedMessageStatus, ReasoningEffort,
    RunEvent, RunStartedResponse, SendMessageRequest,
};

use crate::run::events::RunIdentity;
use crate::run::inject::{inject, InjectOutcome, InjectedMessage};
use crate::run::runner::{RunEngine, RunOutcome};

pub fn emit_queue_snapshot(engine: &RunEngine, conversation_id: &str, sink: &dyn EventSink) {
    match engine.store.list_message_queue(conversation_id) {
        Ok(snapshot) => {
            sink.emit(RunEvent::QueueUpdated(snapshot));
        }
        Err(err) => {
            tracing::warn!(
                module = "RUN",
                code = %err.code(),
                conversation_id = %conversation_id,
                error = %err,
                "Failed to load message queue snapshot for queue:updated event"
            );
        }
    }
}

/// Atomically dequeues the oldest `pending` queued message (when the queue is not paused)
/// and spawns its run using the exact `dispatched_run_id` written to SQLite.
pub fn dispatch_next_queued_if_ready(
    engine: &RunEngine,
    conversation_id: &str,
    sink: Arc<dyn EventSink>,
) -> AppResult<Option<RunStartedResponse>> {
    if engine.is_conversation_active(conversation_id) {
        return Ok(None);
    }

    let candidate_run_id = Uuid::new_v4().to_string();
    let Some(queued) = engine
        .store
        .dequeue_next_queued_message(conversation_id, &candidate_run_id)?
    else {
        return Ok(None);
    };

    let conv = match engine.store.get_conversation(conversation_id) {
        Ok(c) => c,
        Err(err) => {
            pause_after_dispatch_error(engine, conversation_id, &queued.id, &err, sink.as_ref());
            return Err(err);
        }
    };
    let parent_id = match engine.store.get_active_path(conversation_id) {
        Ok(path) => path.last().map(|node| node.id.clone()),
        Err(err) => {
            tracing::warn!(
                module = "RUN",
                code = %err.code(),
                conversation_id = %conversation_id,
                error = %err,
                "Failed to resolve active path tail before queued run dispatch"
            );
            None
        }
    };

    let req = SendMessageRequest {
        conversation_id: conversation_id.to_string(),
        parent_id,
        content: queued.content.clone(),
        model: Some(conv.active_model),
        skill_id: conv.skill_id,
        attachments: queued.attachments.clone(),
        enable_thinking: conv.reasoning_effort != ReasoningEffort::Default,
        enable_browser: false,
        reasoning_effort: Some(conv.reasoning_effort),
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };

    let (started, start_gate) =
        match engine.spawn_send_message_with_run_id_gated(req, Some(candidate_run_id), Arc::clone(&sink)) {
            Ok(pair) => pair,
            Err(err) => {
                pause_after_dispatch_error(engine, conversation_id, &queued.id, &err, sink.as_ref());
                return Err(err);
            }
        };

    tracing::info!(
        module = "RUN",
        code = "RUN-063",
        conversation_id = %conversation_id,
        queued_message_id = %queued.id,
        run_id = %started.run_id,
        "Dispatched next queued message after terminal completion"
    );
    emit_queue_snapshot(engine, conversation_id, sink.as_ref());
    start_gate.release();
    Ok(Some(started))
}

fn pause_after_dispatch_error(
    engine: &RunEngine,
    conversation_id: &str,
    queued_id: &str,
    err: &AppError,
    sink: &dyn EventSink,
) {
    tracing::error!(
        module = "RUN",
        code = "RUN-064",
        conversation_id = %conversation_id,
        queued_message_id = %queued_id,
        error = %err,
        "Failed to start run for dequeued message; reverting orphaned dispatched item and pausing queue safely"
    );
    if let Err(rec_err) = engine.store.recover_orphaned_dispatched_messages() {
        tracing::warn!(
            module = "RUN",
            code = %rec_err.code(),
            conversation_id = %conversation_id,
            queued_message_id = %queued_id,
            error = %rec_err,
            "Failed to revert orphaned dispatched queued message after dispatch error"
        );
    }
    if let Err(pause_err) = engine.store.set_message_queue_paused(
        conversation_id,
        true,
        Some(&format!("Failed to start queued run: {err}")),
    ) {
        tracing::warn!(
            module = "RUN",
            code = %pause_err.code(),
            conversation_id = %conversation_id,
            error = %pause_err,
            "Failed to pause message queue after dispatch error"
        );
    }
    emit_queue_snapshot(engine, conversation_id, sink);
}

/// Unpauses a conversation's message queue, emits `queue:updated`, and immediately
/// dispatches the next pending item if no root run is active.
pub fn resume_message_queue(
    engine: &RunEngine,
    conversation_id: &str,
    sink: Arc<dyn EventSink>,
) -> AppResult<MessageQueueSnapshot> {
    let snap = engine
        .store
        .set_message_queue_paused(conversation_id, false, None)?;
    sink.emit(RunEvent::QueueUpdated(snap));
    let _started = dispatch_next_queued_if_ready(engine, conversation_id, Arc::clone(&sink))?;
    let latest = engine.store.list_message_queue(conversation_id)?;
    sink.emit(RunEvent::QueueUpdated(latest.clone()));
    Ok(latest)
}

/// Immediate mid-run interrupt ("立即插话"): optionally removes the linked queued message,
/// then delivers the user's message through Card 4's unified `inject` entrypoint.
pub fn inject_run_message(
    engine: &RunEngine,
    conversation_id: &str,
    run_id: Option<&str>,
    content: String,
    queued_message_id: Option<&str>,
    sink: Arc<dyn EventSink>,
) -> AppResult<InjectOutcome> {
    if let Some(qid) = queued_message_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(removed_conv) = engine.store.delete_queued_message(qid)? {
            emit_queue_snapshot(engine, &removed_conv, sink.as_ref());
        }
    }
    inject(
        engine,
        conversation_id,
        run_id,
        InjectedMessage {
            source: "user".to_string(),
            content,
        },
        sink,
    )
}

impl RunEngine {
    /// Invoked immediately after a root run emits its terminal event (`Completed`, `Cancelled`,
    /// or `Failed`) and releases its active-run guards.
    pub(crate) fn on_root_run_terminal(
        &self,
        identity: &RunIdentity,
        result: &AppResult<RunOutcome>,
        sink: &Arc<dyn EventSink>,
    ) {
        let completed_queued = match self.store.complete_dispatched_queued_message(&identity.run_id) {
            Ok(conv) => conv.is_some(),
            Err(err) => {
                tracing::warn!(
                    module = "RUN",
                    code = %err.code(),
                    run_id = %identity.run_id,
                    error = %err,
                    "Failed to mark dispatched queued message completed"
                );
                false
            }
        };

        let is_completed = match result {
            Ok(outcome) => !outcome.cancelled,
            Err(_) => false,
        };

        if is_completed {
            match dispatch_next_queued_if_ready(self, &identity.conversation_id, Arc::clone(sink)) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    if completed_queued {
                        emit_queue_snapshot(self, &identity.conversation_id, sink.as_ref());
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        module = "RUN",
                        code = %err.code(),
                        conversation_id = %identity.conversation_id,
                        error = %err,
                        "Auto-dispatch of next queued message failed"
                    );
                }
            }
            return;
        }

        // Previous run ended in Failed or Cancelled -> PAUSE queue if pending items exist.
        let pause_reason = match result {
            Ok(outcome) if outcome.cancelled => "Previous run was cancelled",
            Ok(_) => "Previous run did not complete",
            Err(_) => "Previous run failed",
        };
        let has_pending = match self.store.list_message_queue(&identity.conversation_id) {
            Ok(snap) => snap
                .items
                .iter()
                .any(|item| item.status == QueuedMessageStatus::Pending),
            Err(err) => {
                tracing::warn!(
                    module = "RUN",
                    code = %err.code(),
                    conversation_id = %identity.conversation_id,
                    error = %err,
                    "Failed to inspect queued messages on failed/cancelled run"
                );
                false
            }
        };

        if has_pending {
            match self.store.set_message_queue_paused(
                &identity.conversation_id,
                true,
                Some(pause_reason),
            ) {
                Ok(snap) => {
                    tracing::info!(
                        module = "RUN",
                        code = "RUN-065",
                        conversation_id = %identity.conversation_id,
                        run_id = %identity.run_id,
                        reason = pause_reason,
                        pending_count = snap.items.len(),
                        "Paused message queue after failed or cancelled run"
                    );
                    sink.emit(RunEvent::QueueUpdated(snap));
                }
                Err(err) => {
                    tracing::warn!(
                        module = "RUN",
                        code = %err.code(),
                        conversation_id = %identity.conversation_id,
                        error = %err,
                        "Failed to persist paused state for message queue"
                    );
                }
            }
        } else if completed_queued {
            emit_queue_snapshot(self, &identity.conversation_id, sink.as_ref());
        }
    }
}
