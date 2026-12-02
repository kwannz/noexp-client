//! Root runs of each conversation that have not yet finished their terminal handling
//! (CTX-UX-01). A run leaves the active-run registries before `on_root_run_terminal` decides
//! what its queue does next; compacting by hand waits here instead, so the run it stopped has
//! settled (pi `await this.abort()` → `waitForIdle`) before the compaction starts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::Notify;

#[derive(Default)]
pub(crate) struct SettlingRootRuns {
    counts: Mutex<HashMap<String, usize>>,
    settled: Notify,
}

/// Counts one root run of a conversation until dropped, after its terminal handling.
pub(crate) struct SettlingGuard {
    registry: Arc<SettlingRootRuns>,
    conversation_id: String,
}

impl Drop for SettlingGuard {
    fn drop(&mut self) {
        {
            let mut counts = self.registry.lock();
            if let Some(count) = counts.get_mut(&self.conversation_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    counts.remove(&self.conversation_id);
                }
            }
        }
        self.registry.settled.notify_waiters();
    }
}

impl SettlingRootRuns {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, usize>> {
        self.counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn enter(self: &Arc<Self>, conversation_id: &str) -> SettlingGuard {
        *self.lock().entry(conversation_id.to_string()).or_insert(0) += 1;
        SettlingGuard {
            registry: Arc::clone(self),
            conversation_id: conversation_id.to_string(),
        }
    }

    /// Resolves once no root run of `conversation_id` is running or settling.
    pub(crate) async fn wait_settled(&self, conversation_id: &str) {
        loop {
            let notified = self.settled.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.lock().contains_key(conversation_id) {
                return;
            }
            notified.await;
        }
    }
}
