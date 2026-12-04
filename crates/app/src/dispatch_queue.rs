//! Card 6.4 (R6) Message Queue & Mid-Run `inject` command dispatch (`crates/app/src/dispatch_queue.rs`).

use std::sync::Arc;

use serde_json::Value;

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
        self.pi.emit_queue_snapshot(conversation_id, sink.as_ref());
        Ok(item)
    }

    pub fn update_queued_message(
        &self,
        message_id: &str,
        content: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<QueuedMessage> {
        let updated = self.store.update_queued_message(message_id, content)?;
        self.pi
            .emit_queue_snapshot(&updated.conversation_id, sink.as_ref());
        Ok(updated)
    }

    pub fn delete_queued_message(
        &self,
        message_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<bool> {
        match self.store.delete_queued_message(message_id)? {
            Some(conv_id) => {
                self.pi.emit_queue_snapshot(&conv_id, sink.as_ref());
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
        self.pi.resume_message_queue(conversation_id, sink)
    }

    pub async fn inject_run_message(
        &self,
        conversation_id: &str,
        run_id: Option<&str>,
        content: String,
        queued_message_id: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        self.pi
            .inject_run_message(conversation_id, run_id, content, queued_message_id, sink)
            .await
    }
}
