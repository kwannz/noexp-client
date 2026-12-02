//! Card 6.4 (R6) Message Queue & Mid-Run `inject` command dispatch (`crates/app/src/dispatch_queue.rs`).

use std::sync::Arc;

use serde_json::{json, Value};

use core::run::inject::InjectOutcome;
use core::run::queue_dispatcher::{emit_queue_snapshot, inject_run_message, resume_message_queue};
use kernel::{
    AppError, AppResult, Attachment, EventSink, MessageQueueSnapshot, QueuedMessage, Store as _,
};

use crate::wiring::AppContext;

impl AppContext {
    pub fn list_queued_messages(&self, conversation_id: &str) -> AppResult<MessageQueueSnapshot> {
        self.store.list_message_queue(conversation_id)
    }

    pub fn enqueue_message(
        &self,
        conversation_id: &str,
        content: &str,
        attachments: &[Attachment],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<QueuedMessage> {
        // GC-02: queued messages start single-assistant runs, which would race a group's members.
        if !self.store.list_group_bots(conversation_id)?.is_empty() {
            return Err(AppError::InvalidInput(
                "Group conversations do not queue messages; send to the group instead".into(),
            ));
        }
        let item = self
            .store
            .enqueue_message(conversation_id, content, attachments)?;
        emit_queue_snapshot(&self.runner, conversation_id, sink.as_ref());
        Ok(item)
    }

    pub fn update_queued_message(
        &self,
        message_id: &str,
        content: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<QueuedMessage> {
        let updated = self.store.update_queued_message(message_id, content)?;
        emit_queue_snapshot(&self.runner, &updated.conversation_id, sink.as_ref());
        Ok(updated)
    }

    pub fn delete_queued_message(
        &self,
        message_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<bool> {
        match self.store.delete_queued_message(message_id)? {
            Some(conv_id) => {
                emit_queue_snapshot(&self.runner, &conv_id, sink.as_ref());
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub fn resume_message_queue(
        &self,
        conversation_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<MessageQueueSnapshot> {
        resume_message_queue(&self.runner, conversation_id, sink)
    }

    pub fn inject_run_message(
        &self,
        conversation_id: &str,
        run_id: Option<&str>,
        content: String,
        queued_message_id: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        let outcome = inject_run_message(
            &self.runner,
            conversation_id,
            run_id,
            content,
            queued_message_id,
            sink,
        )?;
        Ok(match outcome {
            InjectOutcome::QueuedIntoActiveRun { run_id } => json!({
                "mode": "queued_into_active_run",
                "runId": run_id,
            }),
            InjectOutcome::StartedNewRun {
                run_id,
                assistant_message_id,
            } => json!({
                "mode": "started_new_run",
                "runId": run_id,
                "assistantMessageId": assistant_message_id,
            }),
        })
    }
}
