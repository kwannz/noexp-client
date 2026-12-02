//! Compacting by hand (`T-07`; CTX-UX-01): `/compact [instructions]` in the Composer and the
//! compact button go through this one command. It follows pi `AgentSession.compact`: first
//! `await this.abort()` — the conversation's compaction in flight and its running replies are
//! stopped and awaited — then `compaction_start`, the summary, `compaction_end`, and finally
//! what was queued meanwhile is sent (pi `flushCompactionQueue` on `compaction_end`, whatever
//! the outcome).
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`AgentSession.compact` / `abort` in `packages/coding-agent/src/core/agent-session.ts`,
//! `flushCompactionQueue` in `packages/coding-agent/src/modes/interactive/interactive-mode.ts`.)

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use kernel::{AppError, AppResult, ConversationTreeView, EventSink};

use crate::context::compact_conversation_with_model as run_model_compaction;
use crate::run::compaction_notice::{
    cancel_compaction, claim_compaction, wait_for_compaction_end, CompactionClaim, CompactionNotice,
};
use crate::run::queue_dispatcher::dispatch_next_queued_if_ready;
use crate::run::runner::RunEngine;

/// How long compacting by hand waits for what it stopped to end before it gives up.
const STOP_WAIT: Duration = Duration::from_secs(30);

impl RunEngine {
    /// Compacts `conversation_id` by hand and returns the refreshed `ConversationTreeView`.
    /// `compaction:start` and `compaction:end` go to `sink`, as do the runs of queued messages
    /// it sends when it ends. While it runs, no other reply of the conversation starts
    /// (`CTX-029`); queued messages wait.
    pub async fn compact_conversation_with_model(
        &self,
        conversation_id: &str,
        instructions: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ConversationTreeView> {
        let (claim, mut cancel_rx) = self.stop_and_claim_for_compaction(conversation_id).await?;
        let notice = CompactionNotice::start(
            self.store.as_ref(),
            sink.as_ref(),
            conversation_id,
            None,
            kernel::CompactionReason::Manual,
            false,
        );
        let result = run_model_compaction(
            self.store.as_ref(),
            self.model_client.as_ref(),
            &crate::tools::registry::SUMMARY_FILE_TOOLS,
            conversation_id,
            instructions,
            &mut cancel_rx,
        )
        .await;
        match &result {
            Ok(_) => notice.end(kernel::CompactionOutcome::Compacted, false, None, None),
            Err(err) => notice.end_with_error(err),
        }
        drop(claim);
        self.send_queued_after_compaction(conversation_id, sink);
        result?;
        self.store.get_tree_view(conversation_id)
    }

    /// Stops the conversation's compaction by hand or after a run (pi `abortCompaction`); `false`
    /// when none is in flight.
    pub fn cancel_compaction(&self, conversation_id: &str) -> bool {
        cancel_compaction(&self.compacting_conversations, conversation_id)
    }

    /// pi `abort()` before compacting: stops the compaction in flight (`abortCompaction`) and
    /// waits for its slot, takes the slot by hand, then stops every running reply
    /// (`agent.abort()`) and waits until each has settled (`waitForIdle`). The slot is taken
    /// before the replies are stopped, so a reply starting meanwhile is refused (`CTX-029`) and
    /// a stopped reply leaves its queue to this compaction instead of pausing it.
    async fn stop_and_claim_for_compaction(
        &self,
        conversation_id: &str,
    ) -> AppResult<(CompactionClaim, watch::Receiver<bool>)> {
        let deadline = tokio::time::Instant::now() + STOP_WAIT;
        let claimed = loop {
            if let Some(claimed) =
                claim_compaction(&self.compacting_conversations, conversation_id, true)
            {
                break claimed;
            }
            if cancel_compaction(&self.compacting_conversations, conversation_id) {
                tracing::info!(code = "CTX-025", conversation_id = %conversation_id, "Stopping the running compaction to compact by hand");
            }
            tokio::time::timeout_at(
                deadline,
                wait_for_compaction_end(&self.compacting_conversations, conversation_id),
            )
            .await
            .map_err(|_| did_not_stop(conversation_id, "its running compaction"))?;
        };
        for run_id in self
            .injections
            .active_runs_for_conversation(conversation_id)
        {
            let stopped = self.cancel_run(&run_id);
            tracing::info!(code = "CTX-025", conversation_id = %conversation_id, run_id = %run_id, stopped, "Stopping the running reply to compact by hand");
        }
        // On timeout the claim is dropped with the error, freeing the slot.
        tokio::time::timeout_at(deadline, self.settling_runs.wait_settled(conversation_id))
            .await
            .map_err(|_| did_not_stop(conversation_id, "its running reply"))?;
        Ok(claimed)
    }

    /// Sends the next queued message once the compaction by hand ended (pi
    /// `flushCompactionQueue`); later ones follow as each run completes. A start that fails
    /// pauses the queue with its reason, which the queue banner shows.
    fn send_queued_after_compaction(&self, conversation_id: &str, sink: Arc<dyn EventSink>) {
        if let Err(err) = dispatch_next_queued_if_ready(self, conversation_id, sink) {
            tracing::warn!(
                code = %err.code(),
                conversation_id = %conversation_id,
                error = %err,
                "Queued message could not be sent after compacting by hand; the queue is paused"
            );
        }
    }
}

fn did_not_stop(conversation_id: &str, what: &str) -> AppError {
    tracing::warn!(code = "CTX-025", conversation_id = %conversation_id, what, "Compacting by hand gave up waiting for what it stopped");
    AppError::coded(
        "CTX-025",
        kernel::ErrorClass::UserFixable,
        format!(
            "This conversation was not compacted: {what} did not stop within {} seconds.",
            STOP_WAIT.as_secs()
        ),
    )
}
