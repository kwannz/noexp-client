//! Compaction lifecycle (CTX-UX-01): every compaction, by hand or automatic, is bracketed by
//! `compaction:start` and `compaction:end` (pi `compaction_start` / `compaction_end`), and a
//! compaction that runs outside a request (by hand, or after the run) holds the conversation's
//! in-flight slot, through which the user can cancel it.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`AgentSession.compact` / `_runAutoCompaction` in `packages/coding-agent/src/core/agent-session.ts`.)

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::{watch, Notify};

use kernel::{
    AppError, CompactionEndPayload, CompactionOutcome, CompactionReason, CompactionStartPayload,
    EventSink, RunEvent, Store,
};

use crate::context::{CompactionReport, NOTHING_TO_COMPACT_CODE};

/// A compaction running outside a request: `notify` wakes waiters when it ends, `cancel` stops it.
pub(crate) struct InFlightCompaction {
    /// Wakes `wait_for_compaction_end` (and tests waiting for a background compaction).
    pub(crate) notify: Arc<Notify>,
    cancel: watch::Sender<bool>,
    /// Compacting by hand: no reply of the conversation may start meanwhile.
    by_hand: bool,
}

/// One compaction per conversation outside a request (by hand or after the run).
pub(crate) type CompactionInFlightRegistry = Arc<Mutex<HashMap<String, InFlightCompaction>>>;

fn lock(
    registry: &CompactionInFlightRegistry,
) -> MutexGuard<'_, HashMap<String, InFlightCompaction>> {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Holds the conversation's slot until dropped; dropping frees it and wakes waiters.
pub(crate) struct CompactionClaim {
    registry: CompactionInFlightRegistry,
    conversation_id: String,
    notify: Arc<Notify>,
}

impl Drop for CompactionClaim {
    fn drop(&mut self) {
        lock(&self.registry).remove(&self.conversation_id);
        self.notify.notify_waiters();
    }
}

/// Takes the conversation's slot with a fresh cancel signal; `None` while another compaction
/// of the conversation holds it. `by_hand` marks a compaction by hand, during which
/// `refuse_reply_while_compacting_by_hand` refuses the conversation's replies.
pub(crate) fn claim_compaction(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
    by_hand: bool,
) -> Option<(CompactionClaim, watch::Receiver<bool>)> {
    let mut guard = lock(registry);
    if guard.contains_key(conversation_id) {
        return None;
    }
    let notify = Arc::new(Notify::new());
    let (cancel, cancel_rx) = watch::channel(false);
    guard.insert(
        conversation_id.to_string(),
        InFlightCompaction {
            notify: Arc::clone(&notify),
            cancel,
            by_hand,
        },
    );
    Some((
        CompactionClaim {
            registry: Arc::clone(registry),
            conversation_id: conversation_id.to_string(),
            notify,
        },
        cancel_rx,
    ))
}

/// Whether `conversation_id` is being compacted by hand.
pub(crate) fn is_compacting_by_hand(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
) -> bool {
    lock(registry)
        .get(conversation_id)
        .is_some_and(|in_flight| in_flight.by_hand)
}

/// Refuses a reply of `conversation_id` with `CTX-029` while it is compacted by hand, so the
/// reply's own compaction cannot summarise the same history at the same time. The Composer
/// and the message queue never get here: input during a compaction by hand waits in the queue
/// and is sent when it ends (pi `queueCompactionMessage` / `flushCompactionQueue`). Checked
/// before a reply writes its messages, and again once its run is registered as active: the
/// compaction by hand claims its slot before it stops the active replies, so of a reply and a
/// compaction starting together the reply sees the claim or is stopped.
pub(crate) fn refuse_reply_while_compacting_by_hand(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
) -> Result<(), AppError> {
    if !is_compacting_by_hand(registry, conversation_id) {
        return Ok(());
    }
    tracing::info!(code = "CTX-029", conversation_id = %conversation_id, "Reply refused while compacting by hand");
    Err(AppError::coded(
        "CTX-029",
        kernel::ErrorClass::UserFixable,
        "This conversation is being compacted. Wait for the compaction to finish, or stop it, then send again.",
    ))
}

/// Resolves once the compaction holding the conversation's slot now has ended (at once when
/// none does).
pub(crate) async fn wait_for_compaction_end(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
) {
    let Some(notify) = lock(registry)
        .get(conversation_id)
        .map(|in_flight| Arc::clone(&in_flight.notify))
    else {
        return;
    };
    let notified = notify.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    // The slot is freed before its waiters are woken: still held by the same compaction after
    // `enable` means its wake-up is still to come.
    let still_held = lock(registry)
        .get(conversation_id)
        .is_some_and(|in_flight| Arc::ptr_eq(&in_flight.notify, &notify));
    if still_held {
        notified.await;
    }
}

/// Signals the conversation's in-flight compaction to stop (pi `abortCompaction`); `false` when
/// none is running.
pub(crate) fn cancel_compaction(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
) -> bool {
    let guard = lock(registry);
    let Some(in_flight) = guard.get(conversation_id) else {
        return false;
    };
    if in_flight.cancel.send(true).is_err() {
        tracing::debug!(
            code = "CTX-027",
            conversation_id = %conversation_id,
            "Compaction cancel receiver was already dropped"
        );
    }
    true
}

/// Announces one compaction: `start` emits `compaction:start` and reads the stored context
/// before it, `end` emits `compaction:end` with how far that context fell.
pub(crate) struct CompactionNotice<'a> {
    store: &'a dyn Store,
    sink: &'a dyn EventSink,
    conversation_id: &'a str,
    run_id: Option<&'a str>,
    reason: CompactionReason,
    retries_if_compacted: bool,
    before: Option<u32>,
}

impl<'a> CompactionNotice<'a> {
    pub(crate) fn start(
        store: &'a dyn Store,
        sink: &'a dyn EventSink,
        conversation_id: &'a str,
        run_id: Option<&'a str>,
        reason: CompactionReason,
        retries_if_compacted: bool,
    ) -> Self {
        let notice = Self {
            store,
            sink,
            conversation_id,
            run_id,
            reason,
            retries_if_compacted,
            before: None,
        };
        let before = notice.stored_context();
        sink.emit(RunEvent::CompactionStart(CompactionStartPayload {
            conversation_id: conversation_id.to_string(),
            run_id: run_id.map(str::to_string),
            reason,
            will_retry: retries_if_compacted,
        }));
        Self { before, ..notice }
    }

    /// The conversation's stored context total; a failed read is logged and leaves the saved
    /// amount unknown rather than guessed.
    fn stored_context(&self) -> Option<u32> {
        match self.store.get_token_budget(self.conversation_id) {
            Ok(budget) => Some(budget.total_context_tokens),
            Err(err) => {
                tracing::warn!(
                    code = "CTX-028",
                    conversation_id = %self.conversation_id,
                    error = %err,
                    "Could not read the context budget around a compaction; the saved amount is unknown"
                );
                None
            }
        }
    }

    pub(crate) fn end(
        self,
        outcome: CompactionOutcome,
        will_retry: bool,
        error_code: Option<String>,
        message: Option<String>,
    ) {
        let saved_tokens = match (outcome, self.before) {
            (CompactionOutcome::Compacted, Some(before)) => self
                .stored_context()
                .map(|after| before.saturating_sub(after)),
            _ => None,
        };
        self.sink
            .emit(RunEvent::CompactionEnd(CompactionEndPayload {
                conversation_id: self.conversation_id.to_string(),
                run_id: self.run_id.map(str::to_string),
                reason: self.reason,
                outcome,
                saved_tokens,
                will_retry,
                error_code,
                message,
            }));
    }

    /// Ends after an error: cancelled, nothing to compact (`CTX-026`), or failed.
    pub(crate) fn end_with_error(self, err: &AppError) {
        let outcome = match err {
            AppError::Cancelled(_) => CompactionOutcome::Cancelled,
            _ if err.code() == NOTHING_TO_COMPACT_CODE => CompactionOutcome::NothingToCompact,
            _ => CompactionOutcome::Failed,
        };
        let (code, message) = match outcome {
            CompactionOutcome::Cancelled => (None, None),
            _ => (Some(err.code().to_string()), Some(err.to_string())),
        };
        self.end(outcome, false, code, message);
    }

    /// Ends after an automatic compaction; a compacted end resends when the start said so.
    pub(crate) fn end_with_report(self, result: Result<&CompactionReport, &AppError>) {
        let report = match result {
            Ok(report) => report,
            Err(err) => return self.end_with_error(err),
        };
        if !report.segments_created.is_empty() {
            let will_retry = self.retries_if_compacted;
            self.end(CompactionOutcome::Compacted, will_retry, None, None);
        } else if report.cancelled {
            self.end(CompactionOutcome::Cancelled, false, None, None);
        } else if report.nothing_to_compact {
            self.end(
                CompactionOutcome::NothingToCompact,
                false,
                None,
                report.warning.clone(),
            );
        } else {
            self.end(
                CompactionOutcome::Failed,
                false,
                None,
                report.warning.clone(),
            );
        }
    }
}
