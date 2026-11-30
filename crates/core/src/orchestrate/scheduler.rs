//! Layer 3 concurrent tool batch scheduler & resource serialization facade (Section 6.3).

use std::future::Future;
use std::sync::Arc;

pub use crate::run::concurrency::{
    extract_resource_lock_key, is_rate_limit_error, run_indexed_batch, AdaptiveConcurrency,
    KeyedResourceLocks, DEFAULT_TOOL_CONCURRENCY, MIN_TOOL_CONCURRENCY,
};
use kernel::ToolCallRequest;

/// High-level Layer 3 scheduler coordinating adaptive concurrency (default cap 3, auto-decrement
/// on 429 down to 1), keyed resource locking (same BrowserSpace / same SSH host serialized),
/// and deterministic emission-order result assembly.
#[derive(Clone)]
pub struct BatchToolScheduler {
    concurrency: Arc<AdaptiveConcurrency>,
    locks: Arc<KeyedResourceLocks>,
}

impl Default for BatchToolScheduler {
    fn default() -> Self {
        Self::new(DEFAULT_TOOL_CONCURRENCY)
    }
}

impl BatchToolScheduler {
    pub fn new(initial_cap: usize) -> Self {
        Self {
            concurrency: Arc::new(AdaptiveConcurrency::new(initial_cap)),
            locks: Arc::new(KeyedResourceLocks::new()),
        }
    }

    pub fn from_shared(
        concurrency: Arc<AdaptiveConcurrency>,
        locks: Arc<KeyedResourceLocks>,
    ) -> Self {
        Self { concurrency, locks }
    }

    pub fn current_cap(&self) -> usize {
        self.concurrency.current_cap()
    }

    pub fn on_rate_limit(&self) -> (usize, usize) {
        self.concurrency.on_rate_limit()
    }

    /// Executes a turn's tool calls concurrently (up to current cap) while serializing calls
    /// that share a BrowserSpace or SSH host, always returning results in exact input order.
    pub async fn execute_turn_calls<R, F, Fut>(
        &self,
        conversation_id: &str,
        calls: Vec<ToolCallRequest>,
        worker: F,
    ) -> Vec<R>
    where
        R: Send + 'static,
        F: Fn(usize, ToolCallRequest) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
    {
        let items = calls
            .into_iter()
            .map(|tc| (extract_resource_lock_key(&tc, conversation_id), tc))
            .collect();
        run_indexed_batch(items, self.current_cap(), Arc::clone(&self.locks), worker).await
    }
}
